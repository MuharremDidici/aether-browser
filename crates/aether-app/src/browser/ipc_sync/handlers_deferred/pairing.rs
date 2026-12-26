//! Zero-knowledge X25519 pairing creation, joining, completion, and bounded watcher thread lifecycle.

use super::super::super::{BrowserEngine, IpcMessage, IpcReply};
use super::super::byoc::{
    enrich_sync_status_json, load_sync_tier_config, resolve_tier1_relay_url, save_sync_tier_config,
};
use super::super::byos::error_operation_result;
use super::super::scheduler::{
    current_burn_generation, update_auto_sync_cache_from_state, SYNC_IN_FLIGHT, SYNC_STATE_IO_LOCK,
};
use super::bundle::looks_like_recovery_secret;
use crate::events::UserEvent;
use aether_core::sync::{
    build_joiner_hello, complete_initiator_bundle, decode_pairing_bundle_root_key,
    derive_deterministic_sync_salt, derive_sync_root_key, derive_sync_subkeys,
    generate_pairing_secret, generate_recovery_secret, load_sync_state, normalize_sync_secret,
    open_initiator_bundle, random_sync_root_key, random_sync_salt, save_sync_state,
    seal_bearer_token_dpapi, seal_root_key_dpapi, sync_now_millis, unseal_bearer_token_dpapi,
    unseal_root_key_dpapi, validate_pairing_secret, validate_relay_url_syntax,
    validate_sync_kdf_meta, PairingKeyBundle, SyncCounts, SyncKdfMeta, SyncRelayV2Client,
    X25519KeypairBytes,
};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Client-side upper bound on pairing room watcher lifetime (10 minutes).
pub(crate) const MAX_PAIRING_WATCHER_TTL_MS: u64 = 600_000;

static ACTIVE_PAIRING_WATCHER: LazyLock<Mutex<Option<Arc<AtomicBool>>>> =
    LazyLock::new(|| Mutex::new(None));

/// Signals any active pairing watcher thread to terminate promptly.
pub(in crate::browser::ipc_sync) fn cancel_active_pairing_watcher() {
    if let Ok(mut guard) = ACTIVE_PAIRING_WATCHER.lock() {
        if let Some(flag) = guard.take() {
            flag.store(true, Ordering::Release);
        }
    }
}

struct WatcherSlotGuard(Arc<AtomicBool>);

impl Drop for WatcherSlotGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = ACTIVE_PAIRING_WATCHER.lock() {
            if guard.as_ref().is_some_and(|cur| Arc::ptr_eq(cur, &self.0)) {
                *guard = None;
            }
        }
    }
}

fn spawn_pairing_watcher(
    data_dir: PathBuf,
    room_id: String,
    raw_expires_at_ms: u64,
    proxy_url: Option<String>,
    burn_gen: u64,
) {
    let now = sync_now_millis();
    let max_deadline = now.saturating_add(MAX_PAIRING_WATCHER_TTL_MS);
    let expires_at_ms = raw_expires_at_ms.min(max_deadline);
    if expires_at_ms <= now {
        return;
    }

    let cancel_flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut guard) = ACTIVE_PAIRING_WATCHER.lock() {
        if let Some(prev) = guard.replace(Arc::clone(&cancel_flag)) {
            prev.store(true, Ordering::Release);
        }
    }

    let spawn_res = std::thread::Builder::new()
        .name("aether-pair-watcher".to_string())
        .spawn(move || {
            let _slot_guard = WatcherSlotGuard(Arc::clone(&cancel_flag));
            while sync_now_millis() <= expires_at_ms {
                for _ in 0..4 {
                    if cancel_flag.load(Ordering::Acquire)
                        || current_burn_generation(&data_dir) != burn_gen
                    {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
                if cancel_flag.load(Ordering::Acquire)
                    || current_burn_generation(&data_dir) != burn_gen
                {
                    break;
                }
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
        });
    if let Err(err) = spawn_res {
        eprintln!("[aether-sync] failed to spawn pairing watcher thread: {err}");
        cancel_active_pairing_watcher();
    }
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
    let start_burn_gen = current_burn_generation(data_dir);
    let (effective_relay_url, allow_loopback, existing_key_meta, has_key_configured) = {
        let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let state = load_sync_state(data_dir);
        let tier_cfg = load_sync_tier_config(data_dir);
        let relay = resolve_tier1_relay_url(&tier_cfg, &state, relay_url_override);
        let loopback = allow_loopback_override
            .or(tier_cfg.relay_allow_loopback_http)
            .unwrap_or(false);
        let existing_meta = match (
            state.encrypted_root_key.as_deref(),
            state.kdf.as_ref(),
            state.namespace_id.as_deref(),
        ) {
            (Some(enc), Some(kdf), Some(ns)) => {
                Some((enc.to_string(), kdf.clone(), ns.to_string()))
            }
            _ => None,
        };
        (relay, loopback, existing_meta, state.has_key_configured())
    };

    if let Some(raw_relay) = effective_relay_url {
        let (_, normalized_relay, _) = validate_relay_url_syntax(&raw_relay, allow_loopback)?;
        let client = SyncRelayV2Client::new(&normalized_relay, allow_loopback, proxy_url)?;

        // Prepare key material and perform outbound relay HTTP call WITHOUT holding SYNC_STATE_IO_LOCK.
        let (pending_new_key, namespace_id) = match existing_key_meta {
            Some((enc, existing_kdf, existing_ns)) => {
                validate_sync_kdf_meta(&existing_kdf)?;
                let _ = unseal_root_key_dpapi(&enc)?;
                (None, existing_ns)
            }
            None => {
                let salt = random_sync_salt();
                let new_kdf = SyncKdfMeta::new_scrypt(&salt);
                let rk = random_sync_root_key();
                let subkeys = derive_sync_subkeys(&rk, &salt)?;
                let sealed_root = seal_root_key_dpapi(&rk)?;
                (
                    Some((new_kdf, subkeys.namespace_id.clone(), sealed_root)),
                    subkeys.namespace_id,
                )
            }
        };

        let room = client.pair_create(ttl_secs)?;
        // Clamp relay-supplied expiry client-side to prevent immortal background watchers.
        let clamped_expires_at_ms = room
            .expires_at_ms
            .min(sync_now_millis().saturating_add(MAX_PAIRING_WATCHER_TTL_MS));
        let pairing_secret = generate_pairing_secret();
        let kp_a = X25519KeypairBytes::generate();

        let sealed_room_token = seal_bearer_token_dpapi(&room.room_token)?;
        let sealed_secret = seal_bearer_token_dpapi(&pairing_secret)?;
        let sealed_sk_a = seal_root_key_dpapi(&kp_a.secret)?;

        let (enriched, final_ns) = {
            let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            if current_burn_generation(data_dir) != start_burn_gen {
                return Err("Pairing canceled because sync state was wiped.".to_string());
            }
            let mut state = load_sync_state(data_dir);
            let mut tier_cfg = load_sync_tier_config(data_dir);

            let final_ns = if let Some((new_kdf, new_ns, sealed_root)) = pending_new_key {
                if !state.has_key_configured() {
                    state.kdf = Some(new_kdf);
                    state.namespace_id = Some(new_ns.clone());
                    state.encrypted_root_key = Some(sealed_root);
                    state.last_error = None;
                    save_sync_state(data_dir, &state)?;
                    new_ns
                } else {
                    state.namespace_id.clone().unwrap_or(namespace_id)
                }
            } else {
                state.namespace_id.clone().unwrap_or(namespace_id)
            };

            tier_cfg.tier = "tier1-spake2".to_string();
            tier_cfg.relay_url = Some(normalized_relay.clone());
            tier_cfg.relay_allow_loopback_http = Some(allow_loopback);
            tier_cfg.pairing_room_id = Some(room.room_id.clone());
            tier_cfg.pairing_mode = Some("relay-x25519-e2ee".to_string());
            tier_cfg.encrypted_pairing_room_token = Some(sealed_room_token);
            tier_cfg.encrypted_pairing_secret = Some(sealed_secret);
            tier_cfg.encrypted_pairing_sk_a = Some(sealed_sk_a);
            tier_cfg.pairing_expires_at_ms = Some(clamped_expires_at_ms);
            save_sync_tier_config(data_dir, &tier_cfg)?;
            update_auto_sync_cache_from_state(data_dir, &state);

            let status = state.to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
            (enrich_sync_status_json(data_dir, &status), final_ns)
        };
        return Ok(json!({
            "ok": true,
            "code": pairing_secret.as_str(),
            "pairingCode": pairing_secret.as_str(),
            "pairingSecret": pairing_secret.as_str(),
            "roomId": room.room_id,
            "roomToken": room.room_token,
            "relayUrl": normalized_relay,
            "expiresAt": clamped_expires_at_ms,
            "expiresAtMs": clamped_expires_at_ms,
            "ttlSecs": room.ttl_secs,
            "maxAttempts": room.max_attempts,
            "mode": "relay-x25519-e2ee",
            "saltFingerprint": &final_ns[..final_ns.len().min(16)],
            "status": enriched,
        }));
    }

    // Offline pairing: NEVER derive a root key from a 6-char 30-bit code, and NEVER return a
    // fresh random secret alongside an unrelated existing namespace_id.
    if has_key_configured {
        return Err(
            "A sync key is already configured. Configure a Sync v2 Relay URL to pair a device, or use your existing 256-bit recovery secret."
                .to_string(),
        );
    }

    let recovery = generate_recovery_secret();
    // 256-bit CSPRNG recovery secret carries full entropy (no passphrase equality leakage).
    let salt = derive_deterministic_sync_salt(&recovery);
    let kdf = SyncKdfMeta::new_scrypt(&salt);
    let salt_b64 = kdf.salt.clone();
    let root_key = derive_sync_root_key(&recovery, &salt, kdf.log_n, kdf.r, kdf.p)?;
    let subkeys = derive_sync_subkeys(&root_key, &salt)?;
    let sealed_root = seal_root_key_dpapi(&root_key)?;

    let (enriched, ns) = {
        let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if current_burn_generation(data_dir) != start_burn_gen {
            return Err("Pairing canceled because sync state was wiped.".to_string());
        }
        let mut state = load_sync_state(data_dir);
        if state.has_key_configured() {
            return Err(
                "A sync key is already configured. Configure a Sync v2 Relay URL to pair a device, or use your existing 256-bit recovery secret."
                    .to_string(),
            );
        }
        let mut tier_cfg = load_sync_tier_config(data_dir);
        state.kdf = Some(kdf);
        state.namespace_id = Some(subkeys.namespace_id.clone());
        state.encrypted_root_key = Some(sealed_root);
        state.last_error = None;
        save_sync_state(data_dir, &state)?;

        tier_cfg.tier = "tier1-spake2".to_string();
        tier_cfg.pairing_room_id = None;
        tier_cfg.pairing_mode = Some("offline-recovery-secret".to_string());
        tier_cfg.clear_pending_pairing_secrets();
        if let Err(err) = save_sync_tier_config(data_dir, &tier_cfg) {
            eprintln!("[aether-sync] warning: failed to save offline pairing tier config: {err}");
        }
        update_auto_sync_cache_from_state(data_dir, &state);

        let ns = state
            .namespace_id
            .clone()
            .unwrap_or_else(|| subkeys.namespace_id.clone());
        let status = state.to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
        (enrich_sync_status_json(data_dir, &status), ns)
    };
    Ok(json!({
        "ok": true,
        "code": recovery.as_str(),
        "recoverySecret": recovery.as_str(),
        "saltB64": salt_b64,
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
pub(crate) fn complete_pairing_initiator_core(
    data_dir: &std::path::Path,
    expected_room_id: Option<&str>,
    proxy_url: Option<&str>,
) -> Result<bool, String> {
    let start_burn_gen = current_burn_generation(data_dir);
    let (room_id, relay_url, allow_loopback, room_token, pairing_secret, sk_a, bundle) = {
        let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if current_burn_generation(data_dir) != start_burn_gen {
            return Ok(false);
        }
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
        if current_burn_generation(data_dir) != start_burn_gen {
            return Ok(false);
        }
        let mut tier_cfg = load_sync_tier_config(data_dir);
        if tier_cfg.pairing_room_id.as_deref() == Some(room_id.as_str()) {
            tier_cfg.clear_pending_pairing_secrets();
            if let Err(err) = save_sync_tier_config(data_dir, &tier_cfg) {
                eprintln!("[aether-sync] warning: failed to clear pending pairing secrets: {err}");
            }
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
    if current_burn_generation(data_dir) != start_burn_gen {
        return Ok(false);
    }
    client.pair_post_msg(&room_id, &room_token, "initiator_bundle", &init_bundle_b64)?;

    let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if current_burn_generation(data_dir) != start_burn_gen {
        return Ok(false);
    }
    let mut tier_cfg = load_sync_tier_config(data_dir);
    if tier_cfg.pairing_room_id.as_deref() == Some(room_id.as_str()) {
        tier_cfg.clear_pending_pairing_secrets();
        if let Err(err) = save_sync_tier_config(data_dir, &tier_cfg) {
            eprintln!("[aether-sync] warning: failed to clear pending pairing secrets: {err}");
        }
    }
    Ok(true)
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn join_pairing_core_with_wait(
    data_dir: &std::path::Path,
    raw_secret: &str,
    room_id_override: Option<&str>,
    room_token_override: Option<&str>,
    relay_url_override: Option<&str>,
    allow_loopback_override: Option<bool>,
    proxy_url: Option<&str>,
    max_wait: Duration,
) -> Result<Value, String> {
    join_pairing_core_inner(
        data_dir,
        raw_secret,
        room_id_override,
        room_token_override,
        relay_url_override,
        allow_loopback_override,
        None,
        false,
        proxy_url,
        max_wait,
    )
}

#[allow(clippy::too_many_arguments)]
fn join_pairing_core_inner(
    data_dir: &std::path::Path,
    raw_secret: &str,
    room_id_override: Option<&str>,
    room_token_override: Option<&str>,
    relay_url_override: Option<&str>,
    allow_loopback_override: Option<bool>,
    salt_b64_override: Option<&str>,
    legacy_deterministic: bool,
    proxy_url: Option<&str>,
    max_wait: Duration,
) -> Result<Value, String> {
    let start_burn_gen = current_burn_generation(data_dir);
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
            if current_burn_generation(data_dir) != start_burn_gen {
                return Err("Pairing canceled because sync state was wiped.".to_string());
            }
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
            std::thread::sleep(Duration::from_millis(100));
        };

        let bundle = open_initiator_bundle(&bundle_b64, &kp_b.secret, &pairing_secret, &room_id)?;
        let rk = decode_pairing_bundle_root_key(&bundle)?;
        let sealed_root = seal_root_key_dpapi(&rk)?;

        // Consume/delete room immediately after successful unsealing.
        let _ = client.pair_delete_room(&room_id, &room_token);

        let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if current_burn_generation(data_dir) != start_burn_gen {
            return Err("Pairing canceled because sync state was wiped.".to_string());
        }
        let mut state = load_sync_state(data_dir);
        let mut tier_cfg = load_sync_tier_config(data_dir);
        state.kdf = Some(bundle.kdf.clone());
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
        tier_cfg.relay_last_send_tab_seq = None;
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

    // Offline pairing fallback: strictly reject short 6-char codes. Passphrases require either
    // an explicit per-vault saltB64 or explicit legacyDeterministic=true import opt-in.
    let is_rec = looks_like_recovery_secret(raw_secret);
    let normalized = normalize_sync_secret(raw_secret, is_rec)?;
    let (kdf, salt_vec) = if let Some(s_b64) =
        salt_b64_override.map(str::trim).filter(|s| !s.is_empty())
    {
        let salt = B64
            .decode(s_b64)
            .map_err(|e| format!("Invalid pairing saltB64: {e}"))?;
        let kdf = SyncKdfMeta::new_scrypt(&salt);
        validate_sync_kdf_meta(&kdf)?;
        (kdf, salt)
    } else if is_rec || legacy_deterministic {
        let salt = derive_deterministic_sync_salt(&normalized);
        (SyncKdfMeta::new_scrypt(&salt), salt.to_vec())
    } else {
        return Err(
            "Offline passphrase pairing requires a saltB64 or explicit legacyDeterministic=true import flag; prefer relay X25519 pairing or a 256-bit recovery secret."
                .to_string(),
        );
    };
    let root_key = derive_sync_root_key(&normalized, &salt_vec, kdf.log_n, kdf.r, kdf.p)?;
    let subkeys = derive_sync_subkeys(&root_key, &salt_vec)?;
    let sealed_root = seal_root_key_dpapi(&root_key)?;

    let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if current_burn_generation(data_dir) != start_burn_gen {
        return Err("Pairing canceled because sync state was wiped.".to_string());
    }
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
    tier_cfg.relay_last_delta_seq = None;
    tier_cfg.relay_checkpoint_etag = None;
    tier_cfg.relay_last_send_tab_seq = None;
    if let Err(err) = save_sync_tier_config(data_dir, &tier_cfg) {
        eprintln!("[aether-sync] warning: failed to save offline join pairing tier config: {err}");
    }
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

impl BrowserEngine {
    pub(super) fn handle_sync_create_pairing(&mut self, msg: &IpcMessage) -> IpcReply {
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

        let err_proxy = self.proxy.clone();
        let err_data_dir = self.runtime.data_dir.clone();
        let err_ipc_id = msg.id.clone();
        if let Err(pool_err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
            let burn_gen = current_burn_generation(&data_dir);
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

            if let Some((room_id, expires_at_ms)) = watcher_room {
                spawn_pairing_watcher(data_dir, room_id, expires_at_ms, proxy_url, burn_gen);
            }
        }) {
            let status =
                load_sync_state(&err_data_dir).to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
            let _ = err_proxy.send_event(UserEvent::ResolveIpc {
                id: err_ipc_id,
                ok: true,
                payload: json!({
                    "ok": false,
                    "error": format!("Pairing worker unavailable: {pool_err}"),
                    "status": enrich_sync_status_json(&err_data_dir, &status),
                }),
            });
        }
        IpcReply::Deferred
    }

    pub(super) fn handle_sync_join_pairing(&mut self, msg: &IpcMessage) -> IpcReply {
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
        let salt_b64_override = obj
            .and_then(|o| o.get("saltB64").and_then(|v| v.as_str()))
            .map(String::from);
        let legacy_deterministic = obj
            .and_then(|o| o.get("legacyDeterministic").and_then(|v| v.as_bool()))
            .unwrap_or(false);
        let data_dir = self.runtime.data_dir.clone();
        let proxy_url = self.runtime.active_http_proxy_url();
        let proxy = self.proxy.clone();
        let window_id = self.window_id;
        let ipc_id = msg.id.clone();

        let err_proxy = self.proxy.clone();
        let err_data_dir = self.runtime.data_dir.clone();
        let err_ipc_id = msg.id.clone();
        if let Err(pool_err) = crate::browser::bg_pool::shared_pairing_pool().submit(move || {
            let payload = match join_pairing_core_inner(
                &data_dir,
                &raw_code,
                room_id_override.as_deref(),
                room_token_override.as_deref(),
                relay_url_override.as_deref(),
                allow_loopback_override,
                salt_b64_override.as_deref(),
                legacy_deterministic,
                proxy_url.as_deref(),
                Duration::from_secs(20),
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
        }) {
            let status =
                load_sync_state(&err_data_dir).to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
            let mut err_val = json!(error_operation_result(
                status.clone(),
                format!("Pairing worker unavailable: {pool_err}")
            ));
            if let Some(obj) = err_val.as_object_mut() {
                obj.insert(
                    "status".to_string(),
                    enrich_sync_status_json(&err_data_dir, &status),
                );
            }
            let _ = err_proxy.send_event(UserEvent::ResolveIpc {
                id: err_ipc_id,
                ok: true,
                payload: err_val,
            });
        }
        IpcReply::Deferred
    }
}
