//! Zero-knowledge X25519 pairing mailbox endpoints authenticated solely by opaque `roomToken`.
//!
//! Room capacity reservation is purely in-memory (`pair_rooms` mutex); disk misses return `404`
//! immediately without stalling a global lock. Per-room disk I/O runs inside
//! `tokio::task::spawn_blocking` under a per-room mutex, with 180s TTL and 3-attempt lockout.

use std::fs;
use std::sync::Arc;

use http::StatusCode;
use serde::Deserialize;
use uuid::Uuid;

use aether_core::sync::random_sync_root_key;

use crate::http_proto::{json_error, json_resp, HttpResponse, ParsedRequest};
use crate::storage::{
    ct_eq_bytes, hex_encode, write_json_atomic, PairingMessage, PairingRoomRecord,
};
use crate::{PairRoomLookup, SyncServerState};

const MAX_PAIR_ROOM_MESSAGES: usize = 16;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PairCreateBody {
    ttl_secs: Option<u64>,
    sender_role: Option<String>,
    role: Option<String>,
    payload_b64: Option<String>,
    message: Option<String>,
}

pub(super) async fn handle_pair_create(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
) -> HttpResponse {
    let body: PairCreateBody = if req.body.is_empty() {
        PairCreateBody::default()
    } else {
        match serde_json::from_slice(&req.body) {
            Ok(b) => b,
            Err(_) => return json_error(StatusCode::BAD_REQUEST, "invalid JSON body"),
        }
    };

    let now = state.now_ms();
    if let Err(retry_secs) = state.check_pair_create_ip_rate_limit(req.peer_ip, now) {
        let mut resp = json_error(
            StatusCode::TOO_MANY_REQUESTS,
            "pairing room creation rate limit exceeded",
        );
        resp.headers
            .push(("Retry-After".to_string(), retry_secs.to_string()));
        return resp;
    }

    let ttl_secs = body
        .ttl_secs
        .unwrap_or(state.config.pair_ttl_secs)
        .clamp(10, state.config.pair_ttl_secs);
    let expires_at_ms = now.saturating_add(ttl_secs.saturating_mul(1000));
    let room_id = Uuid::new_v4().simple().to_string();
    let room_token = hex_encode(&*random_sync_root_key());
    let token_hmac =
        state.hmac_hex(format!("aether-sync:v2:pair-token:{room_id}:{room_token}").as_bytes());

    let mut messages = Vec::new();
    if let Some(init_payload) = body.payload_b64.or(body.message) {
        if !init_payload.is_empty() {
            let role = body
                .sender_role
                .or(body.role)
                .unwrap_or_else(|| "initiator".to_string());
            messages.push(PairingMessage {
                seq: 1,
                sender_role: role.chars().take(32).collect(),
                payload_b64: init_payload,
                created_at_ms: now,
            });
        }
    }

    let record = PairingRoomRecord {
        room_id: room_id.clone(),
        token_hmac,
        failed_attempts: 0,
        max_attempts: state.config.pair_max_attempts,
        created_at_ms: now,
        expires_at_ms,
        locked: false,
        messages,
    };

    let st = Arc::clone(state);
    let max_active = state.config.max_active_pair_rooms;
    let max_attempts = state.config.pair_max_attempts;
    let expired_ids =
        match state.try_reserve_pair_room(room_id.clone(), expires_at_ms, max_active, now) {
            Ok(ids) => ids,
            Err(()) => {
                let mut resp = json_error(
                    StatusCode::TOO_MANY_REQUESTS,
                    "pairing room capacity reached",
                );
                resp.headers.push((
                    "Retry-After".to_string(),
                    st.config.pair_create_rate_window_secs.to_string(),
                ));
                return resp;
            }
        };
    let room_id_bg = room_id.clone();

    let disk_res = tokio::task::spawn_blocking(move || -> Result<(), HttpResponse> {
        for eid in expired_ids {
            let _ = fs::remove_file(st.pairing_path(&eid));
        }
        if let Err(err) = write_json_atomic(&st.pairing_path(&room_id_bg), &record) {
            st.track_pair_room_removed(&room_id_bg);
            return Err(json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("failed to persist pairing room: {err}"),
            ));
        }
        Ok(())
    })
    .await;

    match disk_res {
        Ok(Ok(())) => json_resp(
            StatusCode::CREATED,
            serde_json::json!({
                "roomId": room_id,
                "roomToken": room_token,
                "ttlSecs": ttl_secs,
                "expiresAtMs": expires_at_ms,
                "maxAttempts": max_attempts,
            }),
        ),
        Ok(Err(resp)) => resp,
        Err(_) => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "pairing storage task failed",
        ),
    }
}

fn verify_pair_room_and_token_blocking(
    state: &SyncServerState,
    room_id: &str,
    has_legacy_code_header: bool,
    supplied_token: Option<&str>,
    now: u64,
) -> Result<PairingRoomRecord, HttpResponse> {
    if has_legacy_code_header {
        return Err(json_error(
            StatusCode::BAD_REQUEST,
            "legacy X-Pairing-Code header is rejected; authenticate with X-Pairing-Token",
        ));
    }
    let token = match supplied_token.map(str::trim).filter(|s| !s.is_empty()) {
        Some(t) if t.len() <= 256 => t,
        _ => {
            return Err(json_error(
                StatusCode::UNAUTHORIZED,
                "missing X-Pairing-Token",
            ));
        }
    };

    let path = state.pairing_path(room_id);
    let raw = match fs::read(&path) {
        Ok(b) => b,
        Err(_) => return Err(json_error(StatusCode::NOT_FOUND, "pairing room not found")),
    };
    let mut room: PairingRoomRecord = serde_json::from_slice(&raw)
        .map_err(|_| json_error(StatusCode::INTERNAL_SERVER_ERROR, "corrupt room record"))?;

    if now > room.expires_at_ms {
        let _ = fs::remove_file(&path);
        state.track_pair_room_removed(room_id);
        return Err(json_error(StatusCode::GONE, "pairing room expired"));
    }
    if room.locked || room.failed_attempts >= room.max_attempts {
        return Err(json_resp(
            StatusCode::TOO_MANY_REQUESTS,
            serde_json::json!({
                "error": "pairing room locked after max failed attempts",
                "attemptsRemaining": 0,
            }),
        ));
    }

    let candidate_hmac =
        state.hmac_hex(format!("aether-sync:v2:pair-token:{room_id}:{token}").as_bytes());

    if !ct_eq_bytes(candidate_hmac.as_bytes(), room.token_hmac.as_bytes()) {
        room.failed_attempts = room.failed_attempts.saturating_add(1);
        if room.failed_attempts >= room.max_attempts {
            room.locked = true;
            room.messages.clear();
            let _ = write_json_atomic(&path, &room);
            return Err(json_resp(
                StatusCode::TOO_MANY_REQUESTS,
                serde_json::json!({
                    "error": "pairing room locked after max failed attempts",
                    "attemptsRemaining": 0,
                }),
            ));
        }
        let _ = write_json_atomic(&path, &room);
        let remaining = room.max_attempts.saturating_sub(room.failed_attempts);
        return Err(json_resp(
            StatusCode::FORBIDDEN,
            serde_json::json!({
                "error": "invalid pairing token",
                "attemptsRemaining": remaining,
            }),
        ));
    }

    Ok(room)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PairPostMsgBody {
    pairing_code: Option<serde_json::Value>,
    sender_role: Option<String>,
    role: Option<String>,
    payload_b64: Option<String>,
    message: Option<String>,
}

pub(super) async fn handle_pair_post_msg(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
    room_id: &str,
) -> HttpResponse {
    let has_legacy_hdr = req.headers.contains_key("x-pairing-code");
    let supplied_token = req
        .headers
        .get("x-pairing-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let body: PairPostMsgBody = match serde_json::from_slice(&req.body) {
        Ok(b) => b,
        Err(_) => return json_error(StatusCode::BAD_REQUEST, "invalid JSON body"),
    };
    if body.pairing_code.is_some() {
        return json_error(
            StatusCode::BAD_REQUEST,
            "legacy pairingCode field is rejected; authenticate with X-Pairing-Token",
        );
    }
    let payload = body.payload_b64.or(body.message).unwrap_or_default();
    if payload.is_empty() {
        return json_error(
            StatusCode::BAD_REQUEST,
            "missing opaque pairing payloadB64/message",
        );
    }
    let role = body
        .sender_role
        .or(body.role)
        .unwrap_or_else(|| "peer".to_string());

    let now = state.now_ms();
    match state.lookup_pair_room(room_id, now) {
        PairRoomLookup::Missing => {
            return json_error(StatusCode::NOT_FOUND, "pairing room not found");
        }
        PairRoomLookup::Expired => {
            let st_rm = Arc::clone(state);
            let id_rm = room_id.to_string();
            let _ = tokio::task::spawn_blocking(move || {
                let _ = fs::remove_file(st_rm.pairing_path(&id_rm));
            })
            .await;
            return json_error(StatusCode::GONE, "pairing room expired");
        }
        PairRoomLookup::Active => {}
    }

    let st = Arc::clone(state);
    let room_lock = state.pair_room_mutex(room_id).await;
    let guard = room_lock.lock_owned().await;
    let room_id_bg = room_id.to_string();

    let disk_res = tokio::task::spawn_blocking(move || -> Result<(u64, u64), HttpResponse> {
        let _hold = guard;
        let mut room = verify_pair_room_and_token_blocking(
            &st,
            &room_id_bg,
            has_legacy_hdr,
            supplied_token.as_deref(),
            now,
        )?;
        if room.messages.len() >= MAX_PAIR_ROOM_MESSAGES {
            return Err(json_error(
                StatusCode::TOO_MANY_REQUESTS,
                "pairing mailbox full",
            ));
        }
        let next_seq = room.messages.last().map_or(1, |m| m.seq + 1);
        room.messages.push(PairingMessage {
            seq: next_seq,
            sender_role: role.chars().take(32).collect(),
            payload_b64: payload,
            created_at_ms: now,
        });
        write_json_atomic(&st.pairing_path(&room_id_bg), &room).map_err(|err| {
            json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("failed to persist pairing message: {err}"),
            )
        })?;
        Ok((next_seq, room.expires_at_ms))
    })
    .await;

    match disk_res {
        Ok(Ok((next_seq, expires_at_ms))) => json_resp(
            StatusCode::CREATED,
            serde_json::json!({
                "roomId": room_id,
                "seq": next_seq,
                "expiresAtMs": expires_at_ms,
            }),
        ),
        Ok(Err(resp)) => resp,
        Err(_) => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "pairing storage task failed",
        ),
    }
}

pub(super) async fn handle_pair_get_msg(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
    room_id: &str,
) -> HttpResponse {
    let has_legacy_hdr = req.headers.contains_key("x-pairing-code");
    let supplied_token = req
        .headers
        .get("x-pairing-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let since_seq = req
        .query
        .get("since_seq")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);

    let now = state.now_ms();
    match state.lookup_pair_room(room_id, now) {
        PairRoomLookup::Missing => {
            return json_error(StatusCode::NOT_FOUND, "pairing room not found");
        }
        PairRoomLookup::Expired => {
            let st_rm = Arc::clone(state);
            let id_rm = room_id.to_string();
            let _ = tokio::task::spawn_blocking(move || {
                let _ = fs::remove_file(st_rm.pairing_path(&id_rm));
            })
            .await;
            return json_error(StatusCode::GONE, "pairing room expired");
        }
        PairRoomLookup::Active => {}
    }

    let st = Arc::clone(state);
    let room_lock = state.pair_room_mutex(room_id).await;
    let guard = room_lock.lock_owned().await;
    let room_id_bg = room_id.to_string();

    let disk_res = tokio::task::spawn_blocking(
        move || -> Result<(u64, Vec<PairingMessage>), HttpResponse> {
            let _hold = guard;
            let room = verify_pair_room_and_token_blocking(
                &st,
                &room_id_bg,
                has_legacy_hdr,
                supplied_token.as_deref(),
                now,
            )?;
            let filtered = room
                .messages
                .into_iter()
                .filter(|m| m.seq > since_seq)
                .collect();
            Ok((room.expires_at_ms, filtered))
        },
    )
    .await;

    match disk_res {
        Ok(Ok((expires_at_ms, messages))) => json_resp(
            StatusCode::OK,
            serde_json::json!({
                "roomId": room_id,
                "expiresAtMs": expires_at_ms,
                "messages": messages,
            }),
        ),
        Ok(Err(resp)) => resp,
        Err(_) => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "pairing storage task failed",
        ),
    }
}

pub(super) async fn handle_pair_delete(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
    room_id: &str,
) -> HttpResponse {
    let has_legacy_hdr = req.headers.contains_key("x-pairing-code");
    let supplied_token = req
        .headers
        .get("x-pairing-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let now = state.now_ms();
    match state.lookup_pair_room(room_id, now) {
        PairRoomLookup::Missing => {
            return json_error(StatusCode::NOT_FOUND, "pairing room not found");
        }
        PairRoomLookup::Expired => {
            let st_rm = Arc::clone(state);
            let id_rm = room_id.to_string();
            let _ = tokio::task::spawn_blocking(move || {
                let _ = fs::remove_file(st_rm.pairing_path(&id_rm));
            })
            .await;
            return json_error(StatusCode::GONE, "pairing room expired");
        }
        PairRoomLookup::Active => {}
    }

    let st = Arc::clone(state);
    let room_lock = state.pair_room_mutex(room_id).await;
    let guard = room_lock.lock_owned().await;
    let room_id_bg = room_id.to_string();

    let disk_res = tokio::task::spawn_blocking(move || -> Result<(), HttpResponse> {
        let _hold = guard;
        let _room = verify_pair_room_and_token_blocking(
            &st,
            &room_id_bg,
            has_legacy_hdr,
            supplied_token.as_deref(),
            now,
        )?;
        let _ = fs::remove_file(st.pairing_path(&room_id_bg));
        st.track_pair_room_removed(&room_id_bg);
        Ok(())
    })
    .await;

    match disk_res {
        Ok(Ok(())) => json_resp(
            StatusCode::OK,
            serde_json::json!({
                "deleted": true,
                "roomId": room_id,
            }),
        ),
        Ok(Err(resp)) => resp,
        Err(_) => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "pairing storage task failed",
        ),
    }
}
