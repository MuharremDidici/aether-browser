//! Namespace delta log, ETag CAS checkpoint compaction, and Send-Tab inbox handlers.

use std::fs;
use std::sync::Arc;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use http::{HeaderMap, StatusCode};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::http_proto::{extract_bearer_token, json_error, json_resp, HttpResponse, ParsedRequest};
use crate::storage::{ct_eq_bytes, hex_encode, write_bytes_atomic_sync, DeltaMeta, SendTabRecord};
use crate::SyncServerState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsonDeltaWrapper {
    payload_b64: String,
}

pub(super) async fn handle_push_delta(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
    ns: &str,
) -> HttpResponse {
    let Some(bearer) = extract_bearer_token(&req.headers) else {
        return json_error(StatusCode::UNAUTHORIZED, "missing Bearer authorization");
    };
    if req.body.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "empty delta payload");
    }

    let is_json = req
        .headers
        .get(http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("application/json"));

    let delta_bytes = if is_json {
        let Ok(wrapper) = serde_json::from_slice::<JsonDeltaWrapper>(&req.body) else {
            return json_error(StatusCode::BAD_REQUEST, "invalid JSON delta wrapper");
        };
        let Ok(decoded) = B64.decode(wrapper.payload_b64.trim()) else {
            return json_error(StatusCode::BAD_REQUEST, "invalid base64 payloadB64");
        };
        if decoded.len() > state.config.max_delta_bytes {
            return json_error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "decoded delta exceeds size cap",
            );
        }
        decoded
    } else {
        req.body
    };

    let ns_lock = state.ns_mutex(ns).await;
    let _guard = ns_lock.lock().await;

    let st = Arc::clone(state);
    let ns_owned = ns.to_string();
    let res = tokio::task::spawn_blocking(move || {
        let mut meta = st.authorize_ns(&ns_owned, &bearer, true)?;

        if meta.deltas.len() >= st.config.max_ns_deltas {
            return Err(json_error(
                StatusCode::TOO_MANY_REQUESTS,
                "namespace delta count quota exceeded",
            ));
        }
        let used_bytes = meta
            .deltas
            .values()
            .fold(meta.checkpoint_bytes, |acc, d| acc.saturating_add(d.bytes));
        if used_bytes.saturating_add(delta_bytes.len()) > st.config.max_ns_bytes {
            return Err(json_error(
                StatusCode::TOO_MANY_REQUESTS,
                "namespace storage byte quota exceeded",
            ));
        }

        let now = st.now_ms();
        meta.head_seq = meta.head_seq.saturating_add(1);
        meta.updated_at_ms = now;
        let seq = meta.head_seq;
        let sha256_hex = hex_encode(&Sha256::digest(&delta_bytes));

        if let Err(err) = write_bytes_atomic_sync(&st.ns_delta_path(&ns_owned, seq), &delta_bytes) {
            return Err(json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("failed to persist delta: {err}"),
            ));
        }

        meta.deltas.insert(
            seq,
            DeltaMeta {
                seq,
                sha256: sha256_hex.clone(),
                bytes: delta_bytes.len(),
                created_at_ms: now,
            },
        );
        st.save_ns_meta(&ns_owned, &meta)?;

        Ok(json_resp(
            StatusCode::CREATED,
            serde_json::json!({
                "namespaceId": ns_owned,
                "seq": seq,
                "bytes": delta_bytes.len(),
                "sha256": sha256_hex,
                "createdAtMs": now,
            }),
        ))
    })
    .await;

    match res {
        Ok(Ok(resp)) | Ok(Err(resp)) => resp,
        Err(_) => json_error(StatusCode::INTERNAL_SERVER_ERROR, "internal task error"),
    }
}

pub(super) async fn handle_pull_deltas(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
    ns: &str,
) -> HttpResponse {
    let Some(bearer) = extract_bearer_token(&req.headers) else {
        return json_error(StatusCode::UNAUTHORIZED, "missing Bearer authorization");
    };
    let since_seq = req
        .query
        .get("since_seq")
        .or_else(|| req.query.get("since"))
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let limit = req
        .query
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(100)
        .clamp(1, 500);

    let ns_lock = state.ns_mutex(ns).await;
    let _guard = ns_lock.lock().await;

    let st = Arc::clone(state);
    let ns_owned = ns.to_string();
    let res = tokio::task::spawn_blocking(move || {
        let meta = st.authorize_ns(&ns_owned, &bearer, false)?;

        let max_pull_raw = st.config.max_pull_raw_bytes.max(1);
        let mut deltas_out = Vec::new();
        let mut missing_seqs = Vec::new();
        let mut cumulative_bytes = 0usize;
        let mut has_more = false;
        let mut next_since_seq = since_seq;

        for (&seq, dmeta) in meta.deltas.range((since_seq.saturating_add(1))..) {
            if deltas_out.len() >= limit {
                has_more = true;
                break;
            }
            if !deltas_out.is_empty()
                && cumulative_bytes.saturating_add(dmeta.bytes) > max_pull_raw
            {
                has_more = true;
                break;
            }
            match fs::read(st.ns_delta_path(&ns_owned, seq)) {
                Ok(bytes) => {
                    if !deltas_out.is_empty()
                        && cumulative_bytes.saturating_add(bytes.len()) > max_pull_raw
                    {
                        has_more = true;
                        break;
                    }
                    cumulative_bytes = cumulative_bytes.saturating_add(bytes.len());
                    next_since_seq = next_since_seq.max(seq);
                    deltas_out.push(serde_json::json!({
                        "seq": dmeta.seq,
                        "bytes": dmeta.bytes,
                        "sha256": dmeta.sha256,
                        "createdAtMs": dmeta.created_at_ms,
                        "payloadB64": B64.encode(bytes),
                    }));
                }
                Err(_) => {
                    missing_seqs.push(seq);
                    next_since_seq = next_since_seq.max(seq);
                }
            }
        }

        Ok(json_resp(
            StatusCode::OK,
            serde_json::json!({
                "namespaceId": ns_owned,
                "sinceSeq": since_seq,
                "nextSinceSeq": next_since_seq,
                "hasMore": has_more,
                "missingSeqs": missing_seqs,
                "headSeq": meta.head_seq,
                "compactedBeforeSeq": meta.compacted_before_seq,
                "deltas": deltas_out,
            }),
        ))
    })
    .await;

    match res {
        Ok(Ok(resp)) | Ok(Err(resp)) => resp,
        Err(_) => json_error(StatusCode::INTERNAL_SERVER_ERROR, "internal task error"),
    }
}

pub(super) async fn handle_get_checkpoint(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
    ns: &str,
) -> HttpResponse {
    let Some(bearer) = extract_bearer_token(&req.headers) else {
        return json_error(StatusCode::UNAUTHORIZED, "missing Bearer authorization");
    };

    let ns_lock = state.ns_mutex(ns).await;
    let _guard = ns_lock.lock().await;

    let st = Arc::clone(state);
    let ns_owned = ns.to_string();
    let res = tokio::task::spawn_blocking(move || {
        let meta = st.authorize_ns(&ns_owned, &bearer, false)?;

        let Some(etag) = meta.checkpoint_etag else {
            return Err(json_error(StatusCode::NOT_FOUND, "checkpoint not found"));
        };
        let Ok(bytes) = fs::read(st.ns_checkpoint_path(&ns_owned)) else {
            return Err(json_error(StatusCode::NOT_FOUND, "checkpoint not found"));
        };

        Ok(HttpResponse {
            status: StatusCode::OK,
            headers: vec![
                (
                    "Content-Type".to_string(),
                    "application/octet-stream".to_string(),
                ),
                ("ETag".to_string(), etag),
                (
                    "X-Checkpoint-Seq".to_string(),
                    meta.compacted_before_seq.to_string(),
                ),
                ("Cache-Control".to_string(), "no-store".to_string()),
            ],
            body: bytes,
        })
    })
    .await;

    match res {
        Ok(Ok(resp)) | Ok(Err(resp)) => resp,
        Err(_) => json_error(StatusCode::INTERNAL_SERVER_ERROR, "internal task error"),
    }
}

pub(super) fn check_checkpoint_if_match(
    headers: &HeaderMap,
    current_etag: Option<&str>,
) -> Result<(), HttpResponse> {
    let if_match = headers
        .get(http::header::IF_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(str::trim);

    match current_etag {
        Some(current_etag) => {
            let matches =
                if_match.is_some_and(|hdr| ct_eq_bytes(hdr.as_bytes(), current_etag.as_bytes()));
            if !matches {
                let mut resp = json_resp(
                    StatusCode::PRECONDITION_FAILED,
                    serde_json::json!({
                        "error": "checkpoint ETag mismatch",
                        "currentEtag": current_etag,
                    }),
                );
                resp.headers
                    .push(("ETag".to_string(), current_etag.to_string()));
                return Err(resp);
            }
        }
        None => {
            if let Some(hdr) = if_match {
                if hdr != "*" {
                    return Err(json_error(
                        StatusCode::PRECONDITION_FAILED,
                        "checkpoint does not exist yet",
                    ));
                }
            }
        }
    }
    Ok(())
}

pub(super) async fn handle_put_checkpoint(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
    ns: &str,
) -> HttpResponse {
    let Some(bearer) = extract_bearer_token(&req.headers) else {
        return json_error(StatusCode::UNAUTHORIZED, "missing Bearer authorization");
    };
    if req.body.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "empty checkpoint payload");
    }

    let raw_through_opt = match req.headers.get("x-compacted-through-seq") {
        Some(hv) => match hv.to_str() {
            Ok(s) => Some(s.trim().to_string()),
            Err(_) => {
                return json_error(
                    StatusCode::BAD_REQUEST,
                    "invalid X-Compacted-Through-Seq header",
                );
            }
        },
        None => req.query.get("through_seq").map(|s| s.trim().to_string()),
    };
    let requested_through_seq = match raw_through_opt {
        Some(s) => {
            if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
                return json_error(
                    StatusCode::BAD_REQUEST,
                    "invalid X-Compacted-Through-Seq value",
                );
            }
            let Ok(v) = s.parse::<u64>() else {
                return json_error(
                    StatusCode::BAD_REQUEST,
                    "X-Compacted-Through-Seq overflow",
                );
            };
            Some(v)
        }
        None => None,
    };

    let ns_lock = state.ns_mutex(ns).await;
    let _guard = ns_lock.lock().await;

    let st = Arc::clone(state);
    let ns_owned = ns.to_string();
    let res = tokio::task::spawn_blocking(move || {
        let mut meta = st.authorize_ns(&ns_owned, &bearer, true)?;

        check_checkpoint_if_match(&req.headers, meta.checkpoint_etag.as_deref())?;

        // Default to compacted_before_seq (never head_seq) when header is omitted so unmerged deltas survive.
        let through_seq = requested_through_seq
            .unwrap_or(meta.compacted_before_seq)
            .min(meta.head_seq)
            .max(meta.compacted_before_seq);

        let remaining_delta_bytes = meta
            .deltas
            .range((through_seq.saturating_add(1))..)
            .fold(0usize, |acc, (_, d)| acc.saturating_add(d.bytes));
        if remaining_delta_bytes.saturating_add(req.body.len()) > st.config.max_ns_bytes {
            return Err(json_error(
                StatusCode::TOO_MANY_REQUESTS,
                "namespace storage byte quota exceeded",
            ));
        }

        let now = st.now_ms();
        let digest_hex = hex_encode(&Sha256::digest(&req.body));
        let next_etag = format!("\"ckpt-{through_seq}-{now}-{}\"", &digest_hex[..16]);

        if let Err(err) = write_bytes_atomic_sync(&st.ns_checkpoint_path(&ns_owned), &req.body) {
            return Err(json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("failed to persist checkpoint: {err}"),
            ));
        }

        let prune_seqs: Vec<u64> = meta.deltas.range(..=through_seq).map(|(&k, _)| k).collect();
        for seq in &prune_seqs {
            let _ = fs::remove_file(st.ns_delta_path(&ns_owned, *seq));
            meta.deltas.remove(seq);
        }

        meta.checkpoint_etag = Some(next_etag.clone());
        meta.checkpoint_bytes = req.body.len();
        meta.compacted_before_seq = meta.compacted_before_seq.max(through_seq);
        meta.updated_at_ms = now;

        st.save_ns_meta(&ns_owned, &meta)?;

        let mut resp = json_resp(
            StatusCode::OK,
            serde_json::json!({
                "namespaceId": ns_owned,
                "etag": next_etag,
                "compactedThroughSeq": through_seq,
                "prunedDeltas": prune_seqs.len(),
                "bytes": req.body.len(),
            }),
        );
        resp.headers.push(("ETag".to_string(), next_etag));
        Ok(resp)
    })
    .await;

    match res {
        Ok(Ok(resp)) | Ok(Err(resp)) => resp,
        Err(_) => json_error(StatusCode::INTERNAL_SERVER_ERROR, "internal task error"),
    }
}

const BROADCAST_SEND_TAB_TTL_MS: u64 = 7 * 24 * 60 * 60 * 1000;

fn load_send_tab_inbox(state: &SyncServerState, ns: &str, legacy: &[SendTabRecord]) -> Vec<SendTabRecord> {
    let path = state.ns_send_tab_path(ns);
    if let Ok(raw) = fs::read(&path) {
        if let Ok(items) = serde_json::from_slice::<Vec<SendTabRecord>>(&raw) {
            return items;
        }
    }
    legacy.to_vec()
}

fn save_send_tab_inbox(
    state: &SyncServerState,
    ns: &str,
    items: &[SendTabRecord],
) -> Result<(), HttpResponse> {
    crate::storage::write_json_atomic(&state.ns_send_tab_path(ns), &items)
        .map_err(|e| json_error(StatusCode::INTERNAL_SERVER_ERROR, &format!("io error: {e}")))
}

pub(super) async fn handle_post_send_tab(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
    ns: &str,
) -> HttpResponse {
    let Some(bearer) = extract_bearer_token(&req.headers) else {
        return json_error(StatusCode::UNAUTHORIZED, "missing Bearer authorization");
    };
    let Ok(payload) = serde_json::from_slice::<serde_json::Value>(&req.body) else {
        return json_error(StatusCode::BAD_REQUEST, "invalid JSON send-tab payload");
    };

    let item_id = payload
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(128).collect::<String>())
        .unwrap_or_else(|| Uuid::new_v4().simple().to_string());
    let target_device_id = payload
        .get("targetDeviceId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(128).collect::<String>());

    let ns_lock = state.ns_mutex(ns).await;
    let _guard = ns_lock.lock().await;

    let st = Arc::clone(state);
    let ns_owned = ns.to_string();
    let res = tokio::task::spawn_blocking(move || {
        let mut meta = st.authorize_ns(&ns_owned, &bearer, true)?;

        let now = st.now_ms();
        let mut inbox = load_send_tab_inbox(&st, &ns_owned, &meta.send_tab_inbox);
        // Expire old broadcast entries by TTL while preserving recent broadcasts.
        inbox.retain(|item| {
            item.target_device_id.is_some()
                || now.saturating_sub(item.created_at_ms) <= BROADCAST_SEND_TAB_TTL_MS
        });

        meta.send_tab_head_seq = meta.send_tab_head_seq.saturating_add(1);
        let seq = meta.send_tab_head_seq;

        inbox.push(SendTabRecord {
            seq,
            id: item_id.clone(),
            target_device_id,
            payload,
            created_at_ms: now,
        });
        if inbox.len() > st.config.max_send_tab_inbox {
            let excess = inbox.len() - st.config.max_send_tab_inbox;
            inbox.drain(0..excess);
        }

        save_send_tab_inbox(&st, &ns_owned, &inbox)?;
        meta.send_tab_inbox.clear();
        meta.updated_at_ms = now;
        st.save_ns_meta(&ns_owned, &meta)?;

        Ok(json_resp(
            StatusCode::CREATED,
            serde_json::json!({
                "namespaceId": ns_owned,
                "id": item_id,
                "seq": seq,
                "createdAtMs": now,
            }),
        ))
    })
    .await;

    match res {
        Ok(Ok(resp)) | Ok(Err(resp)) => resp,
        Err(_) => json_error(StatusCode::INTERNAL_SERVER_ERROR, "internal task error"),
    }
}

pub(super) async fn handle_get_send_tab(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
    ns: &str,
) -> HttpResponse {
    let Some(bearer) = extract_bearer_token(&req.headers) else {
        return json_error(StatusCode::UNAUTHORIZED, "missing Bearer authorization");
    };
    let since_seq = req
        .query
        .get("since_seq")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let target_device = req
        .query
        .get("target_device_id")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let consume = req.query.get("consume").is_some_and(|v| v == "true");

    let ns_lock = state.ns_mutex(ns).await;
    let _guard = ns_lock.lock().await;

    let st = Arc::clone(state);
    let ns_owned = ns.to_string();
    let res = tokio::task::spawn_blocking(move || {
        let mut meta = st.authorize_ns(&ns_owned, &bearer, false)?;

        let now = st.now_ms();
        let mut inbox = load_send_tab_inbox(&st, &ns_owned, &meta.send_tab_inbox);
        let before_len = inbox.len();
        inbox.retain(|item| {
            item.target_device_id.is_some()
                || now.saturating_sub(item.created_at_ms) <= BROADCAST_SEND_TAB_TTL_MS
        });
        let ttl_pruned = inbox.len() != before_len;

        let matched: Vec<SendTabRecord> = inbox
            .iter()
            .filter(|item| {
                item.seq > since_seq
                    && match (&target_device, &item.target_device_id) {
                        (Some(want), Some(actual)) => want == actual,
                        _ => true,
                    }
            })
            .cloned()
            .collect();

        let mut modified = ttl_pruned || !meta.send_tab_inbox.is_empty();
        if consume && !matched.is_empty() {
            let max_seq = matched.last().map_or(0, |m| m.seq);
            let prev_len = inbox.len();
            inbox.retain(|item| {
                // Never delete broadcast items (target_device_id IS NULL) on per-device consume=true;
                // rely on since_seq + TTL + max_send_tab_inbox cap.
                let Some(ref actual_target) = item.target_device_id else {
                    return true;
                };
                let matches_target = match &target_device {
                    Some(want) => want == actual_target,
                    None => true,
                };
                !(item.seq > since_seq && item.seq <= max_seq && matches_target)
            });
            if inbox.len() != prev_len {
                modified = true;
            }
        }
        if modified {
            save_send_tab_inbox(&st, &ns_owned, &inbox)?;
            if !meta.send_tab_inbox.is_empty() {
                meta.send_tab_inbox.clear();
                st.save_ns_meta(&ns_owned, &meta)?;
            }
        }

        Ok(json_resp(
            StatusCode::OK,
            serde_json::json!({
                "namespaceId": ns_owned,
                "headSeq": meta.send_tab_head_seq,
                "items": matched,
            }),
        ))
    })
    .await;

    match res {
        Ok(Ok(resp)) | Ok(Err(resp)) => resp,
        Err(_) => json_error(StatusCode::INTERNAL_SERVER_ERROR, "internal task error"),
    }
}
