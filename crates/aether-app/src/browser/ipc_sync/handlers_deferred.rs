//! Deferred `sync:*` IPC handlers executed on background threads (setup, bundles, BYOS, BYOC).

use super::super::{arg_str, BrowserEngine, IpcMessage, IpcReply};
use super::byoc::{
    emit_sync_status_event_enriched, enrich_sync_status_json, load_sync_tier_config,
    pick_sync_bundle_path, resolve_byoc_provider_hint, resolve_tier1_relay_url,
    run_byoc_sync_core_with_ctx, run_relay_v2_sync_core_with_ctx, save_sync_tier_config,
};
use super::byos::{
    canceled_operation_result, derive_deterministic_pairing_material,
    emit_applied_collection_events, error_operation_result, queue_synced_open_tabs,
    reload_vault_after_sync, spawn_byos_sync_task, sync_err, ByosSyncJob, SyncOperationResult,
    SyncSetupResult, SyncTaskErr,
};
use super::scheduler::{
    update_auto_sync_cache_from_state, SyncInFlightGuard, AUTO_SYNC_SCHEDULER, SYNC_ENGINE_DIRTY,
    SYNC_IN_FLIGHT, SYNC_STATE_IO_LOCK,
};
use crate::events::UserEvent;
use aether_core::models::SavedTab;
use aether_core::sync::{
    build_joiner_hello, complete_initiator_bundle, count_active_records,
    decode_pairing_bundle_root_key, derive_deterministic_sync_salt, derive_relay_bearer_token,
    derive_sync_root_key, derive_sync_subkeys, filter_snapshot_by_collections,
    generate_pairing_secret, generate_recovery_secret, is_safe_synced_url, load_sync_state,
    merge_snapshots, normalize_sync_secret, open_envelope_with_passphrase,
    open_envelope_with_root_key, open_initiator_bundle, open_send_tab_payload,
    parse_and_normalize_recovery_secret, prune_expired_tombstones, random_sync_root_key,
    random_sync_salt, read_sync_bundle_file, reconcile_local_storage, save_sync_state,
    seal_bearer_token_dpapi, seal_root_key_dpapi, seal_send_tab_payload,
    seal_snapshot_with_passphrase, seal_snapshot_with_root_key, sync_now_millis,
    unseal_bearer_token_dpapi, unseal_root_key_dpapi, validate_pairing_secret,
    validate_relay_url_syntax, validate_sync_kdf_meta, write_sync_bundle_atomic,
    zeroize_sync_string, PairingKeyBundle, SendTabPayload, SyncCounts, SyncKdfMeta,
    SyncRelayV2Client, X25519KeypairBytes,
};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Instant;
use uuid::Uuid;

fn parse_setup_key_args(args: &[Value]) -> (String, bool) {
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        let secret = obj
            .get("passphraseOrSecret")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let is_rec = obj
            .get("isRecoverySecret")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        (secret, is_rec)
    } else {
        let secret = arg_str(args, 0);
        let is_rec = args.get(1).and_then(|v| v.as_bool()).unwrap_or(false);
        (secret, is_rec)
    }
}

fn parse_bundle_args(args: &[Value]) -> (String, Option<String>) {
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        let path = obj
            .get("filePath")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let pass = obj
            .get("passphrase")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .filter(|s| !s.is_empty());
        (path, pass)
    } else {
        let path = arg_str(args, 0).trim().to_string();
        let pass = args
            .get(1)
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .filter(|s| !s.is_empty());
        (path, pass)
    }
}

fn looks_like_recovery_secret(raw: &str) -> bool {
    raw.trim().to_ascii_uppercase().starts_with("AETHER-")
        || parse_and_normalize_recovery_secret(raw).is_ok()
}

/// Creates a pairing session:
/// - With a Relay v2 URL: creates an opaque-token room on the relay (`roomId`, `roomToken`),
///   generates a client-only 80-bit `pairing_secret` (NEVER sent to the relay!) and an ephemeral
///   X25519 keypair `(skA, pkA)`, persisting DPAPI-sealed pending initiator state in `sync_tier.json`.
/// - Offline (no relay URL): rejects overwriting an existing key and generates a full 256-bit
///   recovery secret (never a 6-char 30-bit root key!).
pub(crate) fn create_pairing_core(
    data_dir: &std::path::Path,
    relay_url_override: Option<&str>,
    allow_loopback_override: Option<bool>,
    ttl_secs: Option<u64>,
    proxy_url: Option<&str>,
) -> Result<Value, String> {
    let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = load_sync_state(data_dir);
    let mut tier_cfg = load_sync_tier_config(data_dir);

    let effective_relay_url = resolve_tier1_relay_url(&tier_cfg, &state, relay_url_override);
    let allow_loopback = allow_loopback_override
        .or(tier_cfg.relay_allow_loopback_http)
        .unwrap_or(false);

    if let Some(raw_relay) = effective_relay_url {
        let (_, normalized_relay, _) = validate_relay_url_syntax(&raw_relay, allow_loopback)?;
        let client = SyncRelayV2Client::new(&normalized_relay, allow_loopback, proxy_url)?;

        // Ensure the initiator has a valid scrypt KDF + DPAPI-sealed random root key.
        let (_kdf, _root_key, namespace_id) = match (
            state.encrypted_root_key.as_deref(),
            state.kdf.as_ref(),
            state.namespace_id.as_deref(),
        ) {
            (Some(enc), Some(existing_kdf), Some(existing_ns)) => {
                validate_sync_kdf_meta(existing_kdf)?;
                let rk = unseal_root_key_dpapi(enc)?;
                (existing_kdf.clone(), rk, existing_ns.to_string())
            }
            _ => {
                let salt = random_sync_salt();
                let new_kdf = SyncKdfMeta::new_scrypt(&salt);
                let rk = random_sync_root_key();
                let subkeys = derive_sync_subkeys(&rk, &salt)?;
                let sealed_root = seal_root_key_dpapi(&rk)?;
                state.kdf = Some(new_kdf.clone());
                state.namespace_id = Some(subkeys.namespace_id.clone());
                state.encrypted_root_key = Some(sealed_root);
                state.last_error = None;
                save_sync_state(data_dir, &state)?;
                (new_kdf, rk, subkeys.namespace_id)
            }
        };

        let room = client.pair_create(ttl_secs)?;
        let pairing_secret = generate_pairing_secret();
        let kp_a = X25519KeypairBytes::generate();

        let sealed_room_token = seal_bearer_token_dpapi(&room.room_token)?;
        let sealed_secret = seal_bearer_token_dpapi(&pairing_secret)?;
        let sealed_sk_a = seal_root_key_dpapi(&kp_a.secret)?;

        tier_cfg.tier = "tier1-spake2".to_string();
        tier_cfg.relay_url = Some(normalized_relay.clone());
        tier_cfg.relay_allow_loopback_http = Some(allow_loopback);
        tier_cfg.pairing_room_id = Some(room.room_id.clone());
        tier_cfg.pairing_mode = Some("relay-x25519-e2ee".to_string());
        tier_cfg.encrypted_pairing_room_token = Some(sealed_room_token);
        tier_cfg.encrypted_pairing_secret = Some(sealed_secret);
        tier_cfg.encrypted_pairing_sk_a = Some(sealed_sk_a);
        tier_cfg.pairing_expires_at_ms = Some(room.expires_at_ms);
        save_sync_tier_config(data_dir, &tier_cfg)?;
        update_auto_sync_cache_from_state(data_dir, &state);

        let status = state.to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
        let enriched = enrich_sync_status_json(data_dir, &status);
        return Ok(json!({
            "ok": true,
            "code": pairing_secret.as_str(),
            "pairingCode": pairing_secret.as_str(),
            "pairingSecret": pairing_secret.as_str(),
            "roomId": room.room_id,
            "roomToken": room.room_token,
            "relayUrl": normalized_relay,
            "expiresAt": room.expires_at_ms,
            "expiresAtMs": room.expires_at_ms,
            "ttlSecs": room.ttl_secs,
            "maxAttempts": room.max_attempts,
            "mode": "relay-x25519-e2ee",
            "saltFingerprint": &namespace_id[..namespace_id.len().min(16)],
            "status": enriched,
        }));
    }

    // Offline pairing: NEVER derive a root key from a 6-char 30-bit code, and NEVER return a
    // fresh random secret alongside an unrelated existing namespace_id.
    if state.has_key_configured() {
        return Err(
            "A sync key is already configured. Configure a Sync v2 Relay URL to pair a device, or use your existing 256-bit recovery secret."
                .to_string(),
        );
    }

    let recovery = generate_recovery_secret();
    let salt = derive_deterministic_sync_salt(&recovery);
    let kdf = SyncKdfMeta::new_scrypt(&salt);
    let root_key = derive_sync_root_key(&recovery, &salt, kdf.log_n, kdf.r, kdf.p)?;
    let subkeys = derive_sync_subkeys(&root_key, &salt)?;
    let sealed_root = seal_root_key_dpapi(&root_key)?;
    state.kdf = Some(kdf);
    state.namespace_id = Some(subkeys.namespace_id.clone());
    state.encrypted_root_key = Some(sealed_root);
    state.last_error = None;
    save_sync_state(data_dir, &state)?;

    tier_cfg.tier = "tier1-spake2".to_string();
    tier_cfg.pairing_room_id = None;
    tier_cfg.pairing_mode = Some("offline-recovery-secret".to_string());
    tier_cfg.clear_pending_pairing_secrets();
    let _ = save_sync_tier_config(data_dir, &tier_cfg);
    update_auto_sync_cache_from_state(data_dir, &state);

    let ns = state
        .namespace_id
        .as_deref()
        .unwrap_or(&subkeys.namespace_id);
    let status = state.to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
    let enriched = enrich_sync_status_json(data_dir, &status);
    Ok(json!({
        "ok": true,
        "code": recovery.as_str(),
        "recoverySecret": recovery.as_str(),
        "roomId": Value::Null,
        "roomToken": Value::Null,
        "relayUrl": Value::Null,
        "expiresAt": Value::Null,
        "mode": "offline-recovery-secret",
        "saltFingerprint": &ns[..ns.len().min(16)],
        "status": enriched,
    }))
}

/// Device A step 2: polls the active pairing room for `joiner_hello`, verifies `macB` in constant
/// time, performs X25519 DH, seals `PairingKeyBundle` with AES-256-GCM + AAD, posts
/// `initiator_bundle`, and clears pending initiator secrets.
/// Returns `Ok(true)` once completed, `Ok(false)` if Device B has not posted `joiner_hello` yet.
pub(crate) fn complete_pairing_initiator_core(
    data_dir: &std::path::Path,
    expected_room_id: Option<&str>,
    proxy_url: Option<&str>,
) -> Result<bool, String> {
    // Snapshot state under lock, then release SYNC_STATE_IO_LOCK before network/scrypt I/O.
    let (room_id, relay_url, allow_loopback, room_token, pairing_secret, sk_a, bundle) = {
        let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let state = load_sync_state(data_dir);
        let tier_cfg = load_sync_tier_config(data_dir);

        let Some(room_id) = tier_cfg.pairing_room_id.clone() else {
            return Ok(false);
        };
        if expected_room_id.is_some_and(|want| want != room_id) {
            return Ok(false);
        }
        let (Some(enc_tok), Some(enc_sec), Some(enc_sk_a)) = (
            tier_cfg.encrypted_pairing_room_token.as_deref(),
            tier_cfg.encrypted_pairing_secret.as_deref(),
            tier_cfg.encrypted_pairing_sk_a.as_deref(),
        ) else {
            return Ok(false);
        };
        let Some(relay_url) = resolve_tier1_relay_url(&tier_cfg, &state, None) else {
            return Err("No Sync v2 Relay Server URL configured.".to_string());
        };
        let allow_loopback = tier_cfg.relay_allow_loopback_http.unwrap_or(false);
        let room_token = unseal_bearer_token_dpapi(enc_tok)?;
        let pairing_secret = unseal_bearer_token_dpapi(enc_sec)?;
        let sk_a = unseal_root_key_dpapi(enc_sk_a)?;

        let (Some(enc_root), Some(kdf), Some(namespace_id)) = (
            state.encrypted_root_key.as_deref(),
            state.kdf.clone(),
            state.namespace_id.clone(),
        ) else {
            return Err("Initiator sync key is not configured.".to_string());
        };
        let root_key = unseal_root_key_dpapi(enc_root)?;
        let bundle = PairingKeyBundle {
            version: 1,
            namespace_id,
            kdf,
            root_key_b64: B64.encode(*root_key),
            sender_device_id: state.device_id.clone(),
            relay_url: Some(relay_url.clone()),
            created_at_ms: sync_now_millis(),
        };
        (
            room_id,
            relay_url,
            allow_loopback,
            room_token,
            pairing_secret,
            sk_a,
            bundle,
        )
    };

    let client = SyncRelayV2Client::new(&relay_url, allow_loopback, proxy_url)?;
    let fetched = client.pair_get_msg(&room_id, &room_token, 0)?;
    if fetched
        .messages
        .iter()
        .any(|m| m.sender_role == "initiator_bundle")
    {
        let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut tier_cfg = load_sync_tier_config(data_dir);
        if tier_cfg.pairing_room_id.as_deref() == Some(room_id.as_str()) {
            tier_cfg.clear_pending_pairing_secrets();
            let _ = save_sync_tier_config(data_dir, &tier_cfg);
        }
        return Ok(true);
    }
    let mut matched_bundle_b64: Option<String> = None;
    for hello_msg in fetched
        .messages
        .iter()
        .filter(|m| m.sender_role == "joiner_hello")
    {
        if let Ok(bundle_b64) = complete_initiator_bundle(
            &bundle,
            &sk_a,
            &hello_msg.payload_b64,
            &pairing_secret,
            &room_id,
        ) {
            matched_bundle_b64 = Some(bundle_b64);
            break;
        }
    }
    let Some(init_bundle_b64) = matched_bundle_b64 else {
        return Ok(false);
    };
    client.pair_post_msg(&room_id, &room_token, "initiator_bundle", &init_bundle_b64)?;

    let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut tier_cfg = load_sync_tier_config(data_dir);
    if tier_cfg.pairing_room_id.as_deref() == Some(room_id.as_str()) {
        tier_cfg.clear_pending_pairing_secrets();
        let _ = save_sync_tier_config(data_dir, &tier_cfg);
    }
    Ok(true)
}

/// Joins a pairing session:
/// - With Relay URL + `room_id` + `room_token`: runs zero-knowledge X25519 ephemeral DH bound to
///   the client-only 80-bit `pairing_secret`, unseals `PairingKeyBundle`, zeroizes secrets, and
///   deletes/consumes the pairing room via `DELETE /v2/pair/{room_id}`.
/// - Offline (no relay URL): rejects 6-char codes and requires a full 256-bit recovery secret or
///   `>= 12`-char passphrase (`MIN_SYNC_PASSPHRASE_LEN`).
pub(crate) fn join_pairing_core(
    data_dir: &std::path::Path,
    raw_secret: &str,
    room_id_override: Option<&str>,
    room_token_override: Option<&str>,
    relay_url_override: Option<&str>,
    allow_loopback_override: Option<bool>,
    proxy_url: Option<&str>,
) -> Result<Value, String> {
    join_pairing_core_with_wait(
        data_dir,
        raw_secret,
        room_id_override,
        room_token_override,
        relay_url_override,
        allow_loopback_override,
        proxy_url,
        std::time::Duration::from_secs(20),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn join_pairing_core_with_wait(
    data_dir: &std::path::Path,
    raw_secret: &str,
    room_id_override: Option<&str>,
    room_token_override: Option<&str>,
    relay_url_override: Option<&str>,
    allow_loopback_override: Option<bool>,
    proxy_url: Option<&str>,
    max_wait: std::time::Duration,
) -> Result<Value, String> {
    // Snapshot relay parameters under lock, then drop SYNC_STATE_IO_LOCK before network/poll loop!
    let (effective_relay_url, effective_room_id, allow_loopback) = {
        let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let state = load_sync_state(data_dir);
        let tier_cfg = load_sync_tier_config(data_dir);
        let relay = resolve_tier1_relay_url(&tier_cfg, &state, relay_url_override);
        let room = room_id_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| {
                tier_cfg
                    .pairing_room_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
            });
        let loopback = allow_loopback_override
            .or(tier_cfg.relay_allow_loopback_http)
            .unwrap_or(false);
        (relay, room, loopback)
    };
    let effective_room_token = room_token_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    if let (Some(raw_relay), Some(room_id)) = (effective_relay_url, effective_room_id) {
        let Some(room_token) = effective_room_token else {
            return Err(
                "Pairing roomToken is required for relay X25519 pairing (never send pairing secret to relay)."
                    .to_string(),
            );
        };
        let pairing_secret = validate_pairing_secret(raw_secret)?;
        let (_, normalized_relay, _) = validate_relay_url_syntax(&raw_relay, allow_loopback)?;
        let client = SyncRelayV2Client::new(&normalized_relay, allow_loopback, proxy_url)?;

        let (kp_b, hello_b64) = build_joiner_hello(&pairing_secret, &room_id)?;
        client.pair_post_msg(&room_id, &room_token, "joiner_hello", &hello_b64)?;

        let deadline = Instant::now() + max_wait;
        let bundle_b64 = loop {
            let fetched = client.pair_get_msg(&room_id, &room_token, 0)?;
            if let Some(msg) = fetched
                .messages
                .iter()
                .find(|m| m.sender_role == "initiator_bundle")
            {
                break msg.payload_b64.clone();
            }
            if Instant::now() >= deadline {
                return Err(
                    "Timed out waiting for initiator device to complete X25519 key exchange."
                        .to_string(),
                );
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        };

        let bundle =
            open_initiator_bundle(&bundle_b64, &kp_b.secret, &pairing_secret, &room_id)?;
        let rk = decode_pairing_bundle_root_key(&bundle)?;
        let sealed_root = seal_root_key_dpapi(&rk)?;

        // Consume/delete room immediately after successful unsealing.
        let _ = client.pair_delete_room(&room_id, &room_token);

        let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut state = load_sync_state(data_dir);
        let mut tier_cfg = load_sync_tier_config(data_dir);
        state.kdf = Some(bundle.kdf);
        state.namespace_id = Some(bundle.namespace_id.clone());
        state.encrypted_root_key = Some(sealed_root);
        state.remote_etag = None;
        state.last_remote_revision = 0;
        state.last_error = None;
        save_sync_state(data_dir, &state)?;

        tier_cfg.tier = "tier1-spake2".to_string();
        tier_cfg.relay_url = Some(normalized_relay.clone());
        tier_cfg.relay_allow_loopback_http = Some(allow_loopback);
        tier_cfg.pairing_room_id = Some(room_id.clone());
        tier_cfg.pairing_mode = Some("relay-x25519-e2ee".to_string());
        tier_cfg.clear_pending_pairing_secrets();
        tier_cfg.relay_last_delta_seq = None;
        tier_cfg.relay_checkpoint_etag = None;
        save_sync_tier_config(data_dir, &tier_cfg)?;
        update_auto_sync_cache_from_state(data_dir, &state);

        let status = state.to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
        let enriched = enrich_sync_status_json(data_dir, &status);
        return Ok(json!({
            "ok": true,
            "roomId": room_id,
            "relayUrl": normalized_relay,
            "mode": "relay-x25519-e2ee",
            "saltFingerprint": &bundle.namespace_id[..bundle.namespace_id.len().min(16)],
            "revision": state.revision,
            "mergedCounts": SyncCounts::default(),
            "status": enriched,
        }));
    }

    // Offline pairing fallback: strictly reject short 6-char codes! Require a full 256-bit
    // recovery secret OR >= 12-char passphrase (`MIN_SYNC_PASSPHRASE_LEN`).
    let is_rec = looks_like_recovery_secret(raw_secret);
    let normalized = normalize_sync_secret(raw_secret, is_rec)?;
    let salt = derive_deterministic_sync_salt(&normalized);
    let kdf = SyncKdfMeta::new_scrypt(&salt);
    let root_key = derive_sync_root_key(&normalized, &salt, kdf.log_n, kdf.r, kdf.p)?;
    let subkeys = derive_sync_subkeys(&root_key, &salt)?;
    let sealed_root = seal_root_key_dpapi(&root_key)?;

    let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = load_sync_state(data_dir);
    let mut tier_cfg = load_sync_tier_config(data_dir);
    state.kdf = Some(kdf);
    state.namespace_id = Some(subkeys.namespace_id.clone());
    state.encrypted_root_key = Some(sealed_root);
    state.remote_etag = None;
    state.last_remote_revision = 0;
    state.last_error = None;
    save_sync_state(data_dir, &state)?;

    tier_cfg.tier = "tier1-spake2".to_string();
    tier_cfg.pairing_room_id = None;
    tier_cfg.pairing_mode = Some(
        if is_rec {
            "offline-recovery-secret"
        } else {
            "offline-passphrase"
        }
        .to_string(),
    );
    tier_cfg.clear_pending_pairing_secrets();
    let _ = save_sync_tier_config(data_dir, &tier_cfg);
    update_auto_sync_cache_from_state(data_dir, &state);

    let status = state.to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
    let enriched = enrich_sync_status_json(data_dir, &status);
    Ok(json!({
        "ok": true,
        "mode": tier_cfg.pairing_mode.as_deref().unwrap_or("offline-passphrase"),
        "saltFingerprint": &subkeys.namespace_id[..subkeys.namespace_id.len().min(16)],
        "revision": state.revision,
        "mergedCounts": SyncCounts::default(),
        "status": enriched,
    }))
}

pub(crate) fn send_tab_relay_core(
    data_dir: &std::path::Path,
    url: &str,
    title: &str,
    target_device_id: Option<&str>,
    target_workspace_id: Option<&str>,
    proxy_url: Option<&str>,
) -> Result<Value, String> {
    let trimmed_url = url.trim();
    if !is_safe_synced_url(trimmed_url, true) {
        return Err("Only safe http(s) URLs can be sent to another device".to_string());
    }
    let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let state = load_sync_state(data_dir);
    let tier_cfg = load_sync_tier_config(data_dir);
    let relay_url = resolve_tier1_relay_url(&tier_cfg, &state, None)
        .ok_or_else(|| "Configure a Sync v2 Relay Server URL first".to_string())?;
    let allow_loopback = tier_cfg.relay_allow_loopback_http.unwrap_or(false);
    let enc_root = state
        .encrypted_root_key
        .as_deref()
        .ok_or_else(|| "Pair a device or configure a sync key first".to_string())?;
    let kdf = state
        .kdf
        .as_ref()
        .ok_or_else(|| "Sync KDF metadata is not configured".to_string())?;
    let salt = validate_sync_kdf_meta(kdf)?;
    let root_key = unseal_root_key_dpapi(enc_root)?;
    let subkeys = derive_sync_subkeys(&root_key, &salt)?;
    let ns = state
        .namespace_id
        .as_deref()
        .unwrap_or(&subkeys.namespace_id);
    let bearer = match state.encrypted_bearer_token.as_deref() {
        Some(enc) if !enc.is_empty() => unseal_bearer_token_dpapi(enc)?,
        _ => derive_relay_bearer_token(&root_key, &salt)?,
    };

    let payload = SendTabPayload {
        id: Uuid::new_v4().to_string(),
        url: trimmed_url.to_string(),
        title: if title.trim().is_empty() {
            trimmed_url.to_string()
        } else {
            title.trim().to_string()
        },
        sender_device_id: state.device_id.clone(),
        target_device_id: target_device_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        target_workspace_id: target_workspace_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        sent_at_ms: sync_now_millis(),
    };
    let upload = seal_send_tab_payload(&payload, &subkeys.enc_key)?;
    let client = SyncRelayV2Client::new(&relay_url, allow_loopback, proxy_url)?;
    let resp = client.send_tab(ns, &bearer, &upload)?;
    Ok(json!({
        "ok": true,
        "id": resp.id,
        "seq": resp.seq,
        "namespaceId": resp.namespace_id,
        "createdAtMs": resp.created_at_ms,
    }))
}

pub(crate) fn poll_sent_tabs_relay_core(
    data_dir: &std::path::Path,
    since_seq_override: Option<u64>,
    consume: bool,
    open_in_tabs: bool,
    proxy_url: Option<&str>,
) -> Result<Value, String> {
    let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let state = load_sync_state(data_dir);
    let mut tier_cfg = load_sync_tier_config(data_dir);
    let relay_url = resolve_tier1_relay_url(&tier_cfg, &state, None)
        .ok_or_else(|| "Configure a Sync v2 Relay Server URL first".to_string())?;
    let allow_loopback = tier_cfg.relay_allow_loopback_http.unwrap_or(false);
    let enc_root = state
        .encrypted_root_key
        .as_deref()
        .ok_or_else(|| "Pair a device or configure a sync key first".to_string())?;
    let kdf = state
        .kdf
        .as_ref()
        .ok_or_else(|| "Sync KDF metadata is not configured".to_string())?;
    let salt = validate_sync_kdf_meta(kdf)?;
    let root_key = unseal_root_key_dpapi(enc_root)?;
    let subkeys = derive_sync_subkeys(&root_key, &salt)?;
    let ns = state
        .namespace_id
        .as_deref()
        .unwrap_or(&subkeys.namespace_id);
    let bearer = match state.encrypted_bearer_token.as_deref() {
        Some(enc) if !enc.is_empty() => unseal_bearer_token_dpapi(enc)?,
        _ => derive_relay_bearer_token(&root_key, &salt)?,
    };

    let since_seq = since_seq_override
        .or(tier_cfg.relay_last_send_tab_seq)
        .unwrap_or(0);
    let client = SyncRelayV2Client::new(&relay_url, allow_loopback, proxy_url)?;
    let polled =
        match client.poll_sent_tabs(ns, &bearer, since_seq, Some(&state.device_id), consume) {
            Ok(p) => p,
            Err(err) if err.contains("HTTP 404") => {
                return Ok(json!({
                    "ok": true,
                    "headSeq": since_seq,
                    "items": [],
                }));
            }
            Err(err) => return Err(err),
        };

    let mut decrypted = Vec::new();
    let mut queued_tabs = Vec::new();
    let mut max_seq = since_seq;
    for item in &polled.items {
        max_seq = max_seq.max(item.seq);
        if let Ok(tab) = open_send_tab_payload(item, &subkeys.enc_key) {
            if open_in_tabs && tab.sender_device_id != state.device_id {
                queued_tabs.push(SavedTab {
                    id: tab.id.clone(),
                    url: tab.url.clone(),
                    title: tab.title.clone(),
                    favicon: String::new(),
                    is_pinned: false,
                    is_muted: false,
                    group_id: None,
                    workspace_id: tab
                        .target_workspace_id
                        .clone()
                        .unwrap_or_else(|| "ws-default".to_string()),
                    zoom_factor: 1.0,
                    scroll_y: None,
                    island_id: None,
                    pin_tier: "none".into(),
                    essential_container_id: None,
                    folder_id: None,
                    last_touched_at: 0,
                });
            }
            decrypted.push(tab);
        }
    }
    if !queued_tabs.is_empty() {
        queue_synced_open_tabs(queued_tabs);
        SYNC_ENGINE_DIRTY.store(true, Ordering::Release);
    }
    if max_seq > since_seq {
        tier_cfg.relay_last_send_tab_seq = Some(max_seq);
        let _ = save_sync_tier_config(data_dir, &tier_cfg);
    }

    Ok(json!({
        "ok": true,
        "headSeq": polled.head_seq,
        "lastSeq": max_seq,
        "items": decrypted,
    }))
}

impl BrowserEngine {
    pub(in crate::browser) fn handle_ipc_sync_deferred(
        &mut self,
        msg: &IpcMessage,
    ) -> Option<IpcReply> {
        match msg.channel.as_str() {
            "sync:setup-key" => {
                let (mut secret_input, is_recovery_flag) = parse_setup_key_args(&msg.args);
                let data_dir = self.runtime.data_dir.clone();
                let proxy = self.proxy.clone();
                let window_id = self.window_id;
                let ipc_id = msg.id.clone();

                std::thread::spawn(move || {
                    let res = (|| -> Result<SyncSetupResult, SyncTaskErr> {
                        let _io_guard =
                            SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                        let mut state = load_sync_state(&data_dir);

                        let (normalized_secret, generated_recovery) = if is_recovery_flag
                            && secret_input.trim().is_empty()
                        {
                            zeroize_sync_string(&mut secret_input);
                            let gen = generate_recovery_secret();
                            let s = gen.to_string();
                            (gen, Some(s))
                        } else {
                            let norm_res = normalize_sync_secret(&secret_input, is_recovery_flag);
                            zeroize_sync_string(&mut secret_input);
                            let norm = norm_res.map_err(|e| sync_err(state.to_status(false), e))?;
                            (norm, None)
                        };

                        let (kdf, root_key, namespace_id) =
                            derive_deterministic_pairing_material(&normalized_secret)
                                .map_err(|e| sync_err(state.to_status(false), e))?;
                        let sealed_root = seal_root_key_dpapi(&root_key)
                            .map_err(|e| sync_err(state.to_status(false), e))?;

                        state.kdf = Some(kdf);
                        state.namespace_id = Some(namespace_id);
                        state.encrypted_root_key = Some(sealed_root);
                        state.remote_etag = None;
                        state.last_remote_revision = 0;
                        state.last_error = None;
                        save_sync_state(&data_dir, &state)
                            .map_err(|e| sync_err(state.to_status(false), e))?;
                        update_auto_sync_cache_from_state(&data_dir, &state);

                        let status = state.to_status(false);
                        emit_sync_status_event_enriched(&proxy, window_id, &data_dir, &status);
                        Ok(SyncSetupResult {
                            ok: true,
                            status,
                            recovery_secret: generated_recovery,
                            error: None,
                        })
                    })();

                    let payload = match res {
                        Ok(ok_res) => {
                            let mut val = json!(ok_res);
                            if let Some(obj) = val.as_object_mut() {
                                obj.insert(
                                    "status".to_string(),
                                    enrich_sync_status_json(&data_dir, &ok_res.status),
                                );
                            }
                            val
                        }
                        Err(boxed) => {
                            let (status, err) = *boxed;
                            let mut val = json!(SyncSetupResult {
                                ok: false,
                                status: status.clone(),
                                recovery_secret: None,
                                error: Some(err),
                            });
                            if let Some(obj) = val.as_object_mut() {
                                obj.insert(
                                    "status".to_string(),
                                    enrich_sync_status_json(&data_dir, &status),
                                );
                            }
                            val
                        }
                    };
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload,
                    });
                });
                Some(IpcReply::Deferred)
            }
            "sync:export-bundle" => {
                if !self.is_private_window_context() {
                    self.persist_session_now();
                }
                let (raw_path, mut passphrase) = parse_bundle_args(&msg.args);
                let data_dir = self.runtime.data_dir.clone();
                let storage_arc = self.runtime.storage.clone();
                let proxy = self.proxy.clone();
                let window_id = self.window_id;
                let ipc_id = msg.id.clone();

                std::thread::spawn(move || {
                    let chosen_path = if raw_path.is_empty() {
                        pick_sync_bundle_path(true, dirs::document_dir().as_deref())
                    } else {
                        Some(PathBuf::from(&raw_path))
                    };

                    let Some(target_path) = chosen_path else {
                        let status = {
                            let _g = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                            load_sync_state(&data_dir).to_status(false)
                        };
                        if let Some(ref mut p) = passphrase {
                            zeroize_sync_string(p);
                        }
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: true,
                            payload: json!(canceled_operation_result(status)),
                        });
                        return;
                    };

                    let res = (|| -> Result<SyncOperationResult, SyncTaskErr> {
                        let _io_guard =
                            SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                        let mut state = load_sync_state(&data_dir);
                        let now_ms = sync_now_millis();
                        {
                            let storage = storage_arc.lock().unwrap_or_else(|e| e.into_inner());
                            reconcile_local_storage(&mut state, &storage, now_ms);
                        }
                        let filtered =
                            filter_snapshot_by_collections(&state.records, &state.collections);
                        let counts = count_active_records(&filtered);
                        let next_rev = state.revision + 1;

                        let env = if let Some(ref pass) = passphrase {
                            let is_rec = looks_like_recovery_secret(pass);
                            seal_snapshot_with_passphrase(
                                &filtered,
                                pass,
                                is_rec,
                                &state.device_id,
                                next_rev,
                                now_ms,
                            )
                            .map_err(|e| sync_err(state.to_status(false), e))?
                        } else {
                            let (Some(enc_root), Some(kdf)) =
                                (&state.encrypted_root_key, &state.kdf)
                            else {
                                return Err(sync_err(
                                    state.to_status(false),
                                    "Sync key is not configured. Set a Sync Passphrase or provide an export passphrase.".to_string(),
                                ));
                            };
                            let root_key = unseal_root_key_dpapi(enc_root)
                                .map_err(|e| sync_err(state.to_status(false), e))?;
                            seal_snapshot_with_root_key(
                                &filtered,
                                &root_key,
                                kdf.clone(),
                                &state.device_id,
                                next_rev,
                                now_ms,
                            )
                            .map_err(|e| sync_err(state.to_status(false), e))?
                        };

                        write_sync_bundle_atomic(&target_path, &env)
                            .map_err(|e| sync_err(state.to_status(false), e))?;

                        state.revision = next_rev;
                        state.last_sync_at = Some(now_ms);
                        state.last_error = None;
                        save_sync_state(&data_dir, &state)
                            .map_err(|e| sync_err(state.to_status(false), e))?;

                        let status = state.to_status(false);
                        emit_sync_status_event_enriched(&proxy, window_id, &data_dir, &status);
                        Ok(SyncOperationResult {
                            ok: true,
                            canceled: false,
                            revision: next_rev,
                            merged_counts: counts,
                            file_path: Some(target_path.to_string_lossy().into_owned()),
                            error: None,
                            status,
                        })
                    })();

                    if let Some(ref mut p) = passphrase {
                        zeroize_sync_string(p);
                    }
                    let payload = match res {
                        Ok(ok_res) => {
                            let mut val = json!(ok_res);
                            if let Some(obj) = val.as_object_mut() {
                                obj.insert(
                                    "status".to_string(),
                                    enrich_sync_status_json(&data_dir, &ok_res.status),
                                );
                            }
                            val
                        }
                        Err(boxed) => {
                            let (status, err) = *boxed;
                            let mut val = json!(error_operation_result(status.clone(), err));
                            if let Some(obj) = val.as_object_mut() {
                                obj.insert(
                                    "status".to_string(),
                                    enrich_sync_status_json(&data_dir, &status),
                                );
                            }
                            val
                        }
                    };
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload,
                    });
                });
                Some(IpcReply::Deferred)
            }
            "sync:import-bundle" => {
                let (raw_path, mut passphrase) = parse_bundle_args(&msg.args);
                let data_dir = self.runtime.data_dir.clone();
                let storage_arc = self.runtime.storage.clone();
                let vault_arc = self.runtime.vault.clone();
                let vault_write_gen = self.runtime.vault_write_gen.clone();
                let active_ws_id = self.tab_state.active_workspace_id.clone();
                let proxy = self.proxy.clone();
                let window_id = self.window_id;
                let ipc_id = msg.id.clone();

                std::thread::spawn(move || {
                    let chosen_path = if raw_path.is_empty() {
                        pick_sync_bundle_path(false, dirs::document_dir().as_deref())
                    } else {
                        Some(PathBuf::from(&raw_path))
                    };

                    let Some(target_path) = chosen_path else {
                        let status = {
                            let _g = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                            load_sync_state(&data_dir).to_status(false)
                        };
                        if let Some(ref mut p) = passphrase {
                            zeroize_sync_string(p);
                        }
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: true,
                            payload: json!(canceled_operation_result(status)),
                        });
                        return;
                    };

                    let res = (|| -> Result<SyncOperationResult, SyncTaskErr> {
                        let _io_guard =
                            SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                        let mut state = load_sync_state(&data_dir);
                        let env = read_sync_bundle_file(&target_path)
                            .map_err(|e| sync_err(state.to_status(false), e))?;

                        let remote_snap = if let Some(ref pass) = passphrase {
                            let is_rec = looks_like_recovery_secret(pass);
                            open_envelope_with_passphrase(&env, pass, is_rec)
                                .map_err(|e| sync_err(state.to_status(false), e))?
                        } else if let (Some(ref enc_root), Some(ref local_ns)) =
                            (&state.encrypted_root_key, &state.namespace_id)
                        {
                            if local_ns != &env.namespace_id {
                                return Err(sync_err(
                                    state.to_status(false),
                                    "Bundle uses a different sync salt/key; provide its passphrase or recovery secret.".to_string(),
                                ));
                            }
                            let root_key = unseal_root_key_dpapi(enc_root)
                                .map_err(|e| sync_err(state.to_status(false), e))?;
                            let opened = open_envelope_with_root_key(&env, &root_key)
                                .map_err(|e| sync_err(state.to_status(false), e))?;
                            if state.kdf.as_ref() != Some(&env.kdf) {
                                state.kdf = Some(env.kdf.clone());
                            }
                            opened
                        } else {
                            return Err(sync_err(
                                state.to_status(false),
                                "Sync key is not configured; provide the bundle's passphrase or recovery secret.".to_string(),
                            ));
                        };

                        let now_ms = sync_now_millis();
                        let collections = state.collections.clone();
                        let counts = {
                            let mut storage = storage_arc.lock().unwrap_or_else(|e| e.into_inner());
                            reconcile_local_storage(&mut state, &storage, now_ms);
                            state.records = merge_snapshots(&state.records, &remote_snap);
                            prune_expired_tombstones(&mut state.records, now_ms);
                            let counts =
                                storage.apply_synced_snapshot(&state.records, &collections);
                            SYNC_ENGINE_DIRTY.store(true, Ordering::Release);
                            emit_applied_collection_events(
                                &proxy,
                                window_id,
                                &storage,
                                &collections,
                                &active_ws_id,
                            );
                            counts
                        };
                        if collections.open_tabs {
                            if let Some(ref synced_tabs) = state.records.open_tabs {
                                queue_synced_open_tabs(synced_tabs.clone());
                            }
                        }
                        if collections.vault && counts.vault > 0 {
                            let vault_status =
                                reload_vault_after_sync(&data_dir, &vault_arc, &vault_write_gen);
                            let _ = proxy.send_event(UserEvent::VaultStatusUpdated(vault_status));
                        }

                        state.revision = state.revision.max(env.revision) + 1;
                        state.last_sync_at = Some(now_ms);
                        state.last_error = None;
                        save_sync_state(&data_dir, &state)
                            .map_err(|e| sync_err(state.to_status(false), e))?;

                        let status = state.to_status(false);
                        emit_sync_status_event_enriched(&proxy, window_id, &data_dir, &status);
                        Ok(SyncOperationResult {
                            ok: true,
                            canceled: false,
                            revision: state.revision,
                            merged_counts: counts,
                            file_path: Some(target_path.to_string_lossy().into_owned()),
                            error: None,
                            status,
                        })
                    })();

                    if let Some(ref mut p) = passphrase {
                        zeroize_sync_string(p);
                    }
                    let payload = match res {
                        Ok(ok_res) => {
                            let mut val = json!(ok_res);
                            if let Some(obj) = val.as_object_mut() {
                                obj.insert(
                                    "status".to_string(),
                                    enrich_sync_status_json(&data_dir, &ok_res.status),
                                );
                            }
                            val
                        }
                        Err(boxed) => {
                            let (status, err) = *boxed;
                            let mut val = json!(error_operation_result(status.clone(), err));
                            if let Some(obj) = val.as_object_mut() {
                                obj.insert(
                                    "status".to_string(),
                                    enrich_sync_status_json(&data_dir, &status),
                                );
                            }
                            val
                        }
                    };
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload,
                    });
                });
                Some(IpcReply::Deferred)
            }
            "sync:create-pairing" => {
                let obj = msg.args.first().and_then(|v| v.as_object());
                let relay_url_override = obj
                    .and_then(|o| o.get("relayUrl").and_then(|v| v.as_str()))
                    .map(String::from);
                let allow_loopback_override = obj
                    .and_then(|o| {
                        o.get("allowLoopbackHttp")
                            .or_else(|| o.get("relayAllowLoopbackHttp"))
                    })
                    .and_then(|v| v.as_bool());
                let ttl_secs = obj.and_then(|o| o.get("ttlSecs").and_then(|v| v.as_u64()));
                let data_dir = self.runtime.data_dir.clone();
                let proxy_url = self.runtime.active_http_proxy_url();
                let proxy = self.proxy.clone();
                let window_id = self.window_id;
                let ipc_id = msg.id.clone();

                std::thread::spawn(move || {
                    let watcher_room: Option<(String, u64)>;
                    let payload = match create_pairing_core(
                        &data_dir,
                        relay_url_override.as_deref(),
                        allow_loopback_override,
                        ttl_secs,
                        proxy_url.as_deref(),
                    ) {
                        Ok(val) => {
                            watcher_room = match (
                                val.get("mode").and_then(|v| v.as_str()),
                                val.get("roomId").and_then(|v| v.as_str()),
                                val.get("expiresAtMs").and_then(|v| v.as_u64()),
                            ) {
                                (Some("relay-x25519-e2ee"), Some(rid), Some(exp)) => {
                                    Some((rid.to_string(), exp))
                                }
                                _ => None,
                            };
                            if let Some(status_val) = val.get("status") {
                                if let Some(wid) = window_id {
                                    let _ = proxy.send_event(UserEvent::EmitEvent {
                                        window_id: wid,
                                        channel: "event:sync-status-updated".to_string(),
                                        payload: status_val.clone(),
                                    });
                                }
                            }
                            val
                        }
                        Err(err) => {
                            watcher_room = None;
                            let status = load_sync_state(&data_dir)
                                .to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
                            json!({
                                "ok": false,
                                "error": err,
                                "status": enrich_sync_status_json(&data_dir, &status),
                            })
                        }
                    };
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload,
                    });

                    // Background initiator watcher automatically completes X25519 DH once Device B
                    // posts `joiner_hello`, bounded by room TTL and exiting if room changes.
                    if let Some((room_id, expires_at_ms)) = watcher_room {
                        while sync_now_millis() <= expires_at_ms {
                            std::thread::sleep(std::time::Duration::from_secs(1));
                            match complete_pairing_initiator_core(
                                &data_dir,
                                Some(&room_id),
                                proxy_url.as_deref(),
                            ) {
                                Ok(true) => break,
                                Ok(false) => {
                                    let cur = load_sync_tier_config(&data_dir);
                                    if cur.pairing_room_id.as_deref() != Some(room_id.as_str())
                                        || cur.encrypted_pairing_sk_a.is_none()
                                    {
                                        break;
                                    }
                                }
                                Err(err)
                                    if err.contains("HTTP 404")
                                        || err.contains("HTTP 410")
                                        || err.contains("HTTP 429") =>
                                {
                                    break;
                                }
                                Err(_) => {}
                            }
                        }
                    }
                });
                Some(IpcReply::Deferred)
            }
            "sync:join-pairing" => {
                let raw_code = aether_vault::Zeroizing::new(
                    msg.args
                        .first()
                        .and_then(|v| {
                            v.as_str().or_else(|| {
                                v.get("pairingSecret")
                                    .or_else(|| v.get("code"))
                                    .and_then(|c| c.as_str())
                            })
                        })
                        .unwrap_or("")
                        .to_string(),
                );
                let obj = msg.args.first().and_then(|v| v.as_object());
                let room_id_override = obj
                    .and_then(|o| o.get("roomId").and_then(|v| v.as_str()))
                    .map(String::from);
                let room_token_override = obj
                    .and_then(|o| o.get("roomToken").and_then(|v| v.as_str()))
                    .map(String::from);
                let relay_url_override = obj
                    .and_then(|o| o.get("relayUrl").and_then(|v| v.as_str()))
                    .map(String::from);
                let allow_loopback_override = obj
                    .and_then(|o| {
                        o.get("allowLoopbackHttp")
                            .or_else(|| o.get("relayAllowLoopbackHttp"))
                    })
                    .and_then(|v| v.as_bool());
                let data_dir = self.runtime.data_dir.clone();
                let proxy_url = self.runtime.active_http_proxy_url();
                let proxy = self.proxy.clone();
                let window_id = self.window_id;
                let ipc_id = msg.id.clone();

                std::thread::spawn(move || {
                    let payload = match join_pairing_core(
                        &data_dir,
                        &raw_code,
                        room_id_override.as_deref(),
                        room_token_override.as_deref(),
                        relay_url_override.as_deref(),
                        allow_loopback_override,
                        proxy_url.as_deref(),
                    ) {
                        Ok(val) => {
                            if let Some(status_val) = val.get("status") {
                                if let Some(wid) = window_id {
                                    let _ = proxy.send_event(UserEvent::EmitEvent {
                                        window_id: wid,
                                        channel: "event:sync-status-updated".to_string(),
                                        payload: status_val.clone(),
                                    });
                                }
                            }
                            val
                        }
                        Err(err) => {
                            let status = load_sync_state(&data_dir)
                                .to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
                            let mut err_val = json!(error_operation_result(status.clone(), err));
                            if let Some(obj) = err_val.as_object_mut() {
                                obj.insert(
                                    "status".to_string(),
                                    enrich_sync_status_json(&data_dir, &status),
                                );
                            }
                            err_val
                        }
                    };
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload,
                    });
                });
                Some(IpcReply::Deferred)
            }
            "sync:send-tab" => {
                let obj = msg.args.first().and_then(|v| v.as_object());
                let url = obj
                    .and_then(|o| o.get("url").and_then(|v| v.as_str()))
                    .map(String::from)
                    .unwrap_or_else(|| arg_str(&msg.args, 0));
                let title = obj
                    .and_then(|o| o.get("title").and_then(|v| v.as_str()))
                    .map(String::from)
                    .unwrap_or_else(|| arg_str(&msg.args, 1));
                let target_device_id = obj
                    .and_then(|o| o.get("targetDeviceId").and_then(|v| v.as_str()))
                    .map(String::from);
                let target_workspace_id = obj
                    .and_then(|o| o.get("targetWorkspaceId").and_then(|v| v.as_str()))
                    .map(String::from);
                let data_dir = self.runtime.data_dir.clone();
                let proxy_url = self.runtime.active_http_proxy_url();
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();

                std::thread::spawn(move || {
                    let payload = match send_tab_relay_core(
                        &data_dir,
                        &url,
                        &title,
                        target_device_id.as_deref(),
                        target_workspace_id.as_deref(),
                        proxy_url.as_deref(),
                    ) {
                        Ok(val) => val,
                        Err(err) => json!({ "ok": false, "error": err }),
                    };
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload,
                    });
                });
                Some(IpcReply::Deferred)
            }
            "sync:poll-sent-tabs" => {
                let obj = msg.args.first().and_then(|v| v.as_object());
                let since_seq = obj.and_then(|o| o.get("sinceSeq").and_then(|v| v.as_u64()));
                let consume = obj
                    .and_then(|o| o.get("consume").and_then(|v| v.as_bool()))
                    .unwrap_or(false);
                let open_in_tabs = obj
                    .and_then(|o| o.get("openInTabs").and_then(|v| v.as_bool()))
                    .unwrap_or(false);
                let data_dir = self.runtime.data_dir.clone();
                let proxy_url = self.runtime.active_http_proxy_url();
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();

                std::thread::spawn(move || {
                    let payload = match poll_sent_tabs_relay_core(
                        &data_dir,
                        since_seq,
                        consume,
                        open_in_tabs,
                        proxy_url.as_deref(),
                    ) {
                        Ok(val) => val,
                        Err(err) => json!({ "ok": false, "error": err, "items": [] }),
                    };
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload,
                    });
                });
                Some(IpcReply::Deferred)
            }
            "sync:run-now" => {
                if !self.is_private_window_context() {
                    self.persist_session_now();
                }
                if SYNC_IN_FLIGHT
                    .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                    .is_err()
                {
                    let status = {
                        let _g = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                        load_sync_state(&self.runtime.data_dir).to_status(true)
                    };
                    return Some(IpcReply::Immediate(
                        msg.id.clone(),
                        true,
                        json!(error_operation_result(
                            status,
                            "Sync is already in progress".to_string()
                        )),
                    ));
                }

                if let Ok(mut sched) = AUTO_SYNC_SCHEDULER.lock() {
                    sched.note_manual_sync(Instant::now());
                }

                let tier_cfg = load_sync_tier_config(&self.runtime.data_dir);
                let state_snapshot = load_sync_state(&self.runtime.data_dir);
                let use_relay = tier_cfg.tier == "tier1-spake2"
                    && resolve_tier1_relay_url(&tier_cfg, &state_snapshot, None).is_some();
                let use_byoc = tier_cfg.tier == "tier2-byoc";

                if use_relay || use_byoc {
                    let data_dir = self.runtime.data_dir.clone();
                    let storage_arc = self.runtime.storage.clone();
                    let vault_arc = self.runtime.vault.clone();
                    let vault_write_gen = self.runtime.vault_write_gen.clone();
                    let active_ws_id = self.tab_state.active_workspace_id.clone();
                    let proxy_url = self.runtime.active_http_proxy_url();
                    let proxy = self.proxy.clone();
                    let window_id = self.window_id;
                    let ipc_id = msg.id.clone();

                    std::thread::spawn(move || {
                        let _in_flight = SyncInFlightGuard;
                        let start_status = load_sync_state(&data_dir).to_status(true);
                        emit_sync_status_event_enriched(
                            &proxy,
                            window_id,
                            &data_dir,
                            &start_status,
                        );

                        let result = if use_relay {
                            run_relay_v2_sync_core_with_ctx(
                                &data_dir,
                                &storage_arc,
                                Some(&vault_arc),
                                Some(&vault_write_gen),
                                Some(&active_ws_id),
                                Some(&proxy),
                                window_id,
                                proxy_url.as_deref(),
                            )
                        } else {
                            run_byoc_sync_core_with_ctx(
                                &data_dir,
                                &storage_arc,
                                Some(&vault_arc),
                                Some(&vault_write_gen),
                                Some(&active_ws_id),
                                Some(&proxy),
                                window_id,
                                None,
                                proxy_url.as_deref(),
                            )
                        };
                        let payload = match result {
                            Ok(outcome) => {
                                emit_sync_status_event_enriched(
                                    &proxy,
                                    window_id,
                                    &data_dir,
                                    &outcome.status,
                                );
                                json!({
                                    "ok": true,
                                    "canceled": false,
                                    "revision": outcome.revision,
                                    "mergedCounts": outcome.merged_counts,
                                    "filePath": outcome.folder_path,
                                    "deltasPulled": outcome.report.deltas_pulled,
                                    "deltaPushed": outcome.report.delta_pushed,
                                    "checkpointApplied": outcome.report.checkpoint_applied,
                                    "error": Value::Null,
                                    "status": outcome.enriched_status,
                                })
                            }
                            Err(boxed) => {
                                let (status, err) = *boxed;
                                emit_sync_status_event_enriched(
                                    &proxy, window_id, &data_dir, &status,
                                );
                                let mut err_val = json!(error_operation_result(status, err));
                                if let Some(obj) = err_val.as_object_mut() {
                                    let enriched = enrich_sync_status_json(
                                        &data_dir,
                                        &load_sync_state(&data_dir).to_status(false),
                                    );
                                    obj.insert("status".to_string(), enriched);
                                }
                                err_val
                            }
                        };
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: true,
                            payload,
                        });
                    });
                    return Some(IpcReply::Deferred);
                }

                spawn_byos_sync_task(ByosSyncJob {
                    data_dir: self.runtime.data_dir.clone(),
                    storage_arc: self.runtime.storage.clone(),
                    vault_arc: self.runtime.vault.clone(),
                    vault_write_gen: self.runtime.vault_write_gen.clone(),
                    active_ws_id: self.tab_state.active_workspace_id.clone(),
                    proxy_url: self.runtime.active_http_proxy_url(),
                    proxy: self.proxy.clone(),
                    window_id: self.window_id,
                    ipc_id: Some(msg.id.clone()),
                    require_auto_sync_ready: false,
                });
                Some(IpcReply::Deferred)
            }
            "sync:byoc-pick-folder" => {
                let initial_dir = msg
                    .args
                    .first()
                    .and_then(|v| {
                        v.get("initialDir")
                            .and_then(|d| d.as_str())
                            .or_else(|| v.as_str())
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .or_else(|| {
                        let cfg = load_sync_tier_config(&self.runtime.data_dir);
                        cfg.byoc_path.or_else(|| {
                            resolve_byoc_provider_hint(cfg.byoc_provider.as_deref())
                                .map(|p| p.to_string_lossy().into_owned())
                        })
                    });
                let data_dir = self.runtime.data_dir.clone();
                let proxy = self.proxy.clone();
                let window_id = self.window_id;
                let ipc_id = msg.id.clone();

                std::thread::spawn(move || {
                    let picked = crate::webview2_hooks::pick_folder_dialog_with_owner(
                        initial_dir.as_deref(),
                        None,
                    );
                    let payload = match picked {
                        Some(path) if !path.trim().is_empty() => {
                            let clean = path.trim().to_string();
                            {
                                let _io_guard =
                                    SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                                let mut cfg = load_sync_tier_config(&data_dir);
                                if cfg.tier.is_empty() {
                                    cfg.tier = "tier2-byoc".to_string();
                                }
                                cfg.byoc_path = Some(clean.clone());
                                let _ = save_sync_tier_config(&data_dir, &cfg);
                                let status = load_sync_state(&data_dir)
                                    .to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
                                emit_sync_status_event_enriched(
                                    &proxy, window_id, &data_dir, &status,
                                );
                            }
                            json!({ "canceled": false, "path": clean })
                        }
                        _ => json!({ "canceled": true }),
                    };
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload,
                    });
                });
                Some(IpcReply::Deferred)
            }
            "sync:byoc-sync-now" => {
                let folder_override = msg
                    .args
                    .first()
                    .and_then(|v| {
                        v.get("folderPath")
                            .and_then(|s| s.as_str())
                            .or_else(|| v.get("byocPath").and_then(|s| s.as_str()))
                            .or_else(|| v.get("path").and_then(|s| s.as_str()))
                            .or_else(|| v.as_str())
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);

                if SYNC_IN_FLIGHT
                    .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                    .is_err()
                {
                    let status = {
                        let _g = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                        load_sync_state(&self.runtime.data_dir).to_status(true)
                    };
                    return Some(IpcReply::Immediate(
                        msg.id.clone(),
                        true,
                        json!(error_operation_result(
                            status,
                            "Sync is already in progress".to_string()
                        )),
                    ));
                }

                let data_dir = self.runtime.data_dir.clone();
                let storage_arc = self.runtime.storage.clone();
                let vault_arc = self.runtime.vault.clone();
                let vault_write_gen = self.runtime.vault_write_gen.clone();
                let active_ws_id = self.tab_state.active_workspace_id.clone();
                let proxy_url = self.runtime.active_http_proxy_url();
                let proxy = self.proxy.clone();
                let window_id = self.window_id;
                let ipc_id = msg.id.clone();

                std::thread::spawn(move || {
                    let _in_flight = SyncInFlightGuard;
                    let start_status = load_sync_state(&data_dir).to_status(true);
                    emit_sync_status_event_enriched(&proxy, window_id, &data_dir, &start_status);

                    let payload = match run_byoc_sync_core_with_ctx(
                        &data_dir,
                        &storage_arc,
                        Some(&vault_arc),
                        Some(&vault_write_gen),
                        Some(&active_ws_id),
                        Some(&proxy),
                        window_id,
                        folder_override.as_deref(),
                        proxy_url.as_deref(),
                    ) {
                        Ok(outcome) => {
                            emit_sync_status_event_enriched(
                                &proxy,
                                window_id,
                                &data_dir,
                                &outcome.status,
                            );
                            json!({
                                "ok": true,
                                "canceled": false,
                                "revision": outcome.revision,
                                "mergedCounts": outcome.merged_counts,
                                "filePath": outcome.folder_path,
                                "deltasPulled": outcome.report.deltas_pulled,
                                "deltaPushed": outcome.report.delta_pushed,
                                "checkpointApplied": outcome.report.checkpoint_applied,
                                "error": Value::Null,
                                "status": outcome.enriched_status,
                            })
                        }
                        Err(boxed) => {
                            let (status, err) = *boxed;
                            emit_sync_status_event_enriched(&proxy, window_id, &data_dir, &status);
                            let mut err_val = json!(error_operation_result(status, err));
                            if let Some(obj) = err_val.as_object_mut() {
                                let enriched = enrich_sync_status_json(
                                    &data_dir,
                                    &load_sync_state(&data_dir).to_status(false),
                                );
                                obj.insert("status".to_string(), enriched);
                            }
                            err_val
                        }
                    };
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload,
                    });
                });
                Some(IpcReply::Deferred)
            }
            _ => None,
        }
    }
}
