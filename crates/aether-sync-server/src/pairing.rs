//! scrypt + AES-256-GCM pairing code-room relay creation, code verification, and mailbox endpoints.

use std::fs;
use std::sync::Arc;

use http::StatusCode;
use serde::Deserialize;
use uuid::Uuid;

use aether_core::sync::{generate_pairing_code, validate_pairing_code};

use crate::http_proto::{json_error, json_resp, HttpResponse, ParsedRequest};
use crate::storage::{ct_eq_bytes, write_json_atomic, PairingMessage, PairingRoomRecord};
use crate::SyncServerState;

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

    let ttl_secs = body
        .ttl_secs
        .unwrap_or(state.config.pair_ttl_secs)
        .clamp(10, state.config.pair_ttl_secs);
    let now = state.now_ms();
    let expires_at_ms = now.saturating_add(ttl_secs.saturating_mul(1000));
    let room_id = Uuid::new_v4().simple().to_string();
    let pairing_code = generate_pairing_code();
    let code_hmac =
        state.hmac_hex(format!("aether-sync:v2:pair:{room_id}:{pairing_code}").as_bytes());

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
        code_hmac,
        failed_attempts: 0,
        max_attempts: state.config.pair_max_attempts,
        created_at_ms: now,
        expires_at_ms,
        locked: false,
        messages,
    };

    let _guard = state.pair_lock.lock().await;
    // Opportunistic expiry sweep
    if let Ok(entries) = fs::read_dir(state.config.data_dir.join("pairing")) {
        for entry in entries.flatten() {
            if let Ok(raw) = fs::read(entry.path()) {
                if let Ok(room) = serde_json::from_slice::<PairingRoomRecord>(&raw) {
                    if now > room.expires_at_ms {
                        let _ = fs::remove_file(entry.path());
                    }
                }
            }
        }
    }

    if let Err(err) = write_json_atomic(&state.pairing_path(&room_id), &record) {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("failed to persist pairing room: {err}"),
        );
    }

    json_resp(
        StatusCode::CREATED,
        serde_json::json!({
            "roomId": room_id,
            "pairingCode": pairing_code,
            "ttlSecs": ttl_secs,
            "expiresAtMs": expires_at_ms,
            "maxAttempts": state.config.pair_max_attempts,
        }),
    )
}

fn verify_pair_room_and_code(
    state: &SyncServerState,
    room_id: &str,
    supplied_code: Option<&str>,
    now: u64,
) -> Result<PairingRoomRecord, HttpResponse> {
    let code_raw = match supplied_code.map(str::trim).filter(|s| !s.is_empty()) {
        Some(c) => c,
        None => {
            return Err(json_error(
                StatusCode::UNAUTHORIZED,
                "missing pairing code",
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

    let candidate_hmac = validate_pairing_code(code_raw)
        .ok()
        .map(|norm| state.hmac_hex(format!("aether-sync:v2:pair:{room_id}:{norm}").as_bytes()))
        .unwrap_or_default();

    if !ct_eq_bytes(candidate_hmac.as_bytes(), room.code_hmac.as_bytes()) {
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
                "error": "invalid pairing code",
                "attemptsRemaining": remaining,
            }),
        ));
    }

    Ok(room)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PairPostMsgBody {
    pairing_code: Option<String>,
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
    let body: PairPostMsgBody = match serde_json::from_slice(&req.body) {
        Ok(b) => b,
        Err(_) => return json_error(StatusCode::BAD_REQUEST, "invalid JSON body"),
    };
    let header_code = req
        .headers
        .get("x-pairing-code")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let body_code = body
        .pairing_code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let supplied_code = header_code.or(body_code);
    if supplied_code.is_none() {
        return json_error(StatusCode::UNAUTHORIZED, "missing pairing code");
    }
    let payload = body.payload_b64.or(body.message).unwrap_or_default();
    if payload.is_empty() {
        return json_error(
            StatusCode::BAD_REQUEST,
            "missing opaque pairing payloadB64/message",
        );
    }

    let _guard = state.pair_lock.lock().await;
    let now = state.now_ms();
    let mut room = match verify_pair_room_and_code(state, room_id, supplied_code.as_deref(), now) {
        Ok(r) => r,
        Err(resp) => return resp,
    };

    if room.messages.len() >= MAX_PAIR_ROOM_MESSAGES {
        return json_error(StatusCode::TOO_MANY_REQUESTS, "pairing mailbox full");
    }
    let next_seq = room.messages.last().map_or(1, |m| m.seq + 1);
    let role = body
        .sender_role
        .or(body.role)
        .unwrap_or_else(|| "peer".to_string());
    room.messages.push(PairingMessage {
        seq: next_seq,
        sender_role: role.chars().take(32).collect(),
        payload_b64: payload,
        created_at_ms: now,
    });
    if let Err(err) = write_json_atomic(&state.pairing_path(room_id), &room) {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("failed to persist pairing message: {err}"),
        );
    }

    json_resp(
        StatusCode::CREATED,
        serde_json::json!({
            "roomId": room_id,
            "seq": next_seq,
            "expiresAtMs": room.expires_at_ms,
        }),
    )
}

pub(super) async fn handle_pair_get_msg(
    req: ParsedRequest,
    state: &Arc<SyncServerState>,
    room_id: &str,
) -> HttpResponse {
    let supplied_code = req
        .headers
        .get("x-pairing-code")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let since_seq = req
        .query
        .get("since_seq")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);

    let _guard = state.pair_lock.lock().await;
    let now = state.now_ms();
    let room = match verify_pair_room_and_code(state, room_id, supplied_code.as_deref(), now) {
        Ok(r) => r,
        Err(resp) => return resp,
    };

    let filtered: Vec<&PairingMessage> =
        room.messages.iter().filter(|m| m.seq > since_seq).collect();
    json_resp(
        StatusCode::OK,
        serde_json::json!({
            "roomId": room_id,
            "expiresAtMs": room.expires_at_ms,
            "messages": filtered,
        }),
    )
}
