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

    let mut meta = match state.authorize_ns(ns, &bearer, true) {
        Ok(m) => m,
        Err(resp) => return resp,
    };

    let now = state.now_ms();
    meta.head_seq = meta.head_seq.saturating_add(1);
    let seq = meta.head_seq;
    let sha256_hex = hex_encode(&Sha256::digest(&delta_bytes));

    if let Err(err) = write_bytes_atomic_sync(&state.ns_delta_path(ns, seq), &delta_bytes) {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("failed to persist delta: {err}"),
        );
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
    if let Err(resp) = state.save_ns_meta(ns, &meta) {
        return resp;
    }

    json_resp(
        StatusCode::CREATED,
        serde_json::json!({
            "namespaceId": ns,
            "seq": seq,
            "bytes": delta_bytes.len(),
            "sha256": sha256_hex,
            "createdAtMs": now,
        }),
    )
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

    let meta = match state.authorize_ns(ns, &bearer, false) {
        Ok(m) => m,
        Err(resp) => return resp,
    };

    let mut deltas_out = Vec::new();
    for (&seq, dmeta) in meta.deltas.range((since_seq.saturating_add(1))..) {
        if deltas_out.len() >= limit {
            break;
        }
        if let Ok(bytes) = fs::read(state.ns_delta_path(ns, seq)) {
            deltas_out.push(serde_json::json!({
                "seq": dmeta.seq,
                "bytes": dmeta.bytes,
                "sha256": dmeta.sha256,
                "createdAtMs": dmeta.created_at_ms,
                "payloadB64": B64.encode(bytes),
            }));
        }
    }

    json_resp(
        StatusCode::OK,
        serde_json::json!({
            "namespaceId": ns,
            "sinceSeq": since_seq,
            "headSeq": meta.head_seq,
            "compactedBeforeSeq": meta.compacted_before_seq,
            "deltas": deltas_out,
        }),
    )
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

    let meta = match state.authorize_ns(ns, &bearer, false) {
        Ok(m) => m,
        Err(resp) => return resp,
    };

    let Some(etag) = meta.checkpoint_etag else {
        return json_error(StatusCode::NOT_FOUND, "checkpoint not found");
    };
    let Ok(bytes) = fs::read(state.ns_checkpoint_path(ns)) else {
        return json_error(StatusCode::NOT_FOUND, "checkpoint not found");
    };

    HttpResponse {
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

    let ns_lock = state.ns_mutex(ns).await;
    let _guard = ns_lock.lock().await;

    let mut meta = match state.authorize_ns(ns, &bearer, true) {
        Ok(m) => m,
        Err(resp) => return resp,
    };

    if let Err(resp) = check_checkpoint_if_match(&req.headers, meta.checkpoint_etag.as_deref()) {
        return resp;
    }

    let through_seq = req
        .headers
        .get("x-compacted-through-seq")
        .and_then(|v| v.to_str().ok())
        .or_else(|| req.query.get("through_seq").map(String::as_str))
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(meta.head_seq)
        .min(meta.head_seq)
        .max(meta.compacted_before_seq);

    let now = state.now_ms();
    let digest_hex = hex_encode(&Sha256::digest(&req.body));
    let next_etag = format!("\"ckpt-{through_seq}-{now}-{}\"", &digest_hex[..16]);

    if let Err(err) = write_bytes_atomic_sync(&state.ns_checkpoint_path(ns), &req.body) {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("failed to persist checkpoint: {err}"),
        );
    }

    let prune_seqs: Vec<u64> = meta.deltas.range(..=through_seq).map(|(&k, _)| k).collect();
    for seq in &prune_seqs {
        let _ = fs::remove_file(state.ns_delta_path(ns, *seq));
        meta.deltas.remove(seq);
    }

    meta.checkpoint_etag = Some(next_etag.clone());
    meta.checkpoint_bytes = req.body.len();
    meta.compacted_before_seq = meta.compacted_before_seq.max(through_seq);

    if let Err(resp) = state.save_ns_meta(ns, &meta) {
        return resp;
    }

    let mut resp = json_resp(
        StatusCode::OK,
        serde_json::json!({
            "namespaceId": ns,
            "etag": next_etag,
            "compactedThroughSeq": through_seq,
            "prunedDeltas": prune_seqs.len(),
            "bytes": req.body.len(),
        }),
    );
    resp.headers.push(("ETag".to_string(), next_etag));
    resp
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

    let mut meta = match state.authorize_ns(ns, &bearer, true) {
        Ok(m) => m,
        Err(resp) => return resp,
    };

    let now = state.now_ms();
    let mut inbox = load_send_tab_inbox(state, ns, &meta.send_tab_inbox);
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
    if inbox.len() > state.config.max_send_tab_inbox {
        let excess = inbox.len() - state.config.max_send_tab_inbox;
        inbox.drain(0..excess);
    }

    if let Err(resp) = save_send_tab_inbox(state, ns, &inbox) {
        return resp;
    }
    meta.send_tab_inbox.clear();
    if let Err(resp) = state.save_ns_meta(ns, &meta) {
        return resp;
    }

    json_resp(
        StatusCode::CREATED,
        serde_json::json!({
            "namespaceId": ns,
            "id": item_id,
            "seq": seq,
            "createdAtMs": now,
        }),
    )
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

    let mut meta = match state.authorize_ns(ns, &bearer, false) {
        Ok(m) => m,
        Err(resp) => return resp,
    };

    let now = state.now_ms();
    let mut inbox = load_send_tab_inbox(state, ns, &meta.send_tab_inbox);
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
        if let Err(resp) = save_send_tab_inbox(state, ns, &inbox) {
            return resp;
        }
        if !meta.send_tab_inbox.is_empty() {
            meta.send_tab_inbox.clear();
            if let Err(resp) = state.save_ns_meta(ns, &meta) {
                return resp;
            }
        }
    }

    json_resp(
        StatusCode::OK,
        serde_json::json!({
            "namespaceId": ns,
            "headSeq": meta.send_tab_head_seq,
            "items": matched,
        }),
    )
}
