//! Synchronous `sync:*` IPC handlers for status, configuration, disconnect, pairing, and tiers.

use super::super::BrowserEngine;
use super::byoc::{enrich_sync_status_json, load_sync_tier_config, save_sync_tier_config};
use super::scheduler::{
    set_auto_sync_configured_cache, update_auto_sync_cache_from_state, AUTO_SYNC_SCHEDULER,
    SYNC_IN_FLIGHT, SYNC_STATE_IO_LOCK,
};
use aether_core::sync::{
    load_sync_state, save_sync_state, seal_bearer_token_dpapi, validate_sync_endpoint_syntax,
    wipe_sync_state_file, zeroize_sync_string, SyncLocalState,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::time::Instant;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SyncConfigPatch {
    pub(super) collections: Option<SyncCollectionsPatch>,
    endpoint_url: Option<Value>,
    bearer_token: Option<Value>,
    auto_sync_enabled: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SyncCollectionsPatch {
    pub(super) bookmarks: Option<bool>,
    settings: Option<bool>,
    workspaces: Option<bool>,
    reading_list: Option<bool>,
    pub(super) history: Option<bool>,
    pub(super) open_tabs: Option<bool>,
    pub(super) vault: Option<bool>,
}

impl BrowserEngine {
    pub(in crate::browser) fn handle_ipc_sync(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "sync:get-status" => {
                let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let state = load_sync_state(&self.runtime.data_dir);
                let status = state.to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
                Ok(enrich_sync_status_json(&self.runtime.data_dir, &status))
            }
            "sync:configure" => (|| -> Result<Value, String> {
                let patch: SyncConfigPatch = match args.first() {
                    None | Some(Value::Null) => SyncConfigPatch::default(),
                    Some(v) => serde_json::from_value(v.clone())
                        .map_err(|e| format!("Invalid SyncConfigPatch payload: {e}"))?,
                };

                let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut state = load_sync_state(&self.runtime.data_dir);

                if let Some(cols) = patch.collections {
                    if let Some(b) = cols.bookmarks {
                        state.collections.bookmarks = b;
                    }
                    if let Some(s) = cols.settings {
                        state.collections.settings = s;
                    }
                    if let Some(w) = cols.workspaces {
                        state.collections.workspaces = w;
                    }
                    if let Some(r) = cols.reading_list {
                        state.collections.reading_list = r;
                    }
                    if let Some(h) = cols.history {
                        state.collections.history = h;
                    }
                    if let Some(t) = cols.open_tabs {
                        state.collections.open_tabs = t;
                    }
                    if let Some(v) = cols.vault {
                        state.collections.vault = v;
                    }
                }

                if let Some(ep_val) = patch.endpoint_url {
                    match ep_val {
                        Value::Null => {
                            state.endpoint_url = None;
                            state.remote_etag = None;
                            state.last_remote_revision = 0;
                        }
                        Value::String(raw) => {
                            let trimmed = raw.trim();
                            if trimmed.is_empty() {
                                state.endpoint_url = None;
                                state.remote_etag = None;
                                state.last_remote_revision = 0;
                            } else {
                                let (_, normalized, _) = validate_sync_endpoint_syntax(trimmed)?;
                                if state.endpoint_url.as_deref() != Some(normalized.as_str()) {
                                    state.remote_etag = None;
                                    state.last_remote_revision = 0;
                                }
                                state.endpoint_url = Some(normalized);
                            }
                        }
                        _ => return Err("endpointUrl must be a string or null".to_string()),
                    }
                }

                if let Some(enabled) = patch.auto_sync_enabled {
                    state.auto_sync_enabled = enabled;
                }

                if let Some(tok_val) = patch.bearer_token {
                    match tok_val {
                        Value::Null => {
                            state.encrypted_bearer_token = None;
                        }
                        Value::String(mut raw) => {
                            let trimmed = raw.trim();
                            if trimmed.is_empty() {
                                state.encrypted_bearer_token = None;
                            } else {
                                let sealed = seal_bearer_token_dpapi(trimmed)?;
                                state.encrypted_bearer_token = Some(sealed);
                            }
                            zeroize_sync_string(&mut raw);
                        }
                        _ => return Err("bearerToken must be a string or null".to_string()),
                    }
                }

                state.last_error = None;
                save_sync_state(&self.runtime.data_dir, &state)?;
                update_auto_sync_cache_from_state(&state);
                let status = state.to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
                self.emit("event:sync-status-updated", json!(&status));
                Ok(json!(status))
            })(),
            "sync:disconnect" => (|| -> Result<Value, String> {
                let wipe_local = args
                    .first()
                    .and_then(|v| v.as_bool())
                    .or_else(|| {
                        args.first()
                            .and_then(|v| v.get("wipeLocalState"))
                            .and_then(|v| v.as_bool())
                    })
                    .unwrap_or(false);

                let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let status = if wipe_local {
                    wipe_sync_state_file(&self.runtime.data_dir);
                    set_auto_sync_configured_cache(false);
                    if let Ok(mut sched) = AUTO_SYNC_SCHEDULER.lock() {
                        sched.reset_runtime_state(Instant::now());
                    }
                    SyncLocalState::default().to_status(false)
                } else {
                    let mut state = load_sync_state(&self.runtime.data_dir);
                    state.encrypted_root_key = None;
                    state.encrypted_bearer_token = None;
                    state.endpoint_url = None;
                    state.kdf = None;
                    state.namespace_id = None;
                    state.remote_etag = None;
                    state.last_remote_revision = 0;
                    state.auto_sync_enabled = true;
                    state.last_sync_at = None;
                    state.last_error = None;
                    state.revision = 0;
                    save_sync_state(&self.runtime.data_dir, &state)?;
                    set_auto_sync_configured_cache(false);
                    if let Ok(mut sched) = AUTO_SYNC_SCHEDULER.lock() {
                        sched.reset_runtime_state(Instant::now());
                    }
                    state.to_status(false)
                };
                self.emit("event:sync-status-updated", json!(&status));
                Ok(json!(status))
            })(),
            "sync:create-pairing" => {
                let code = aether_core::sync::generate_pairing_code();
                let salt = aether_core::sync::derive_deterministic_sync_salt(&code);
                let salt_hex: String = salt.iter().map(|b| format!("{b:02x}")).collect();
                Ok(json!({
                    "ok": true,
                    "pairingCode": code,
                    "saltFingerprint": &salt_hex[..16],
                }))
            }
            "sync:join-pairing" => self.handle_sync_join_pairing(args),
            "sync:set-tier" => self.handle_sync_set_tier(args),
            _ => return None,
        };
        Some(res)
    }

    fn handle_sync_join_pairing(&mut self, args: &[Value]) -> Result<Value, String> {
        let raw = args
            .first()
            .and_then(|v| {
                v.as_str()
                    .or_else(|| v.get("code").and_then(|c| c.as_str()))
            })
            .unwrap_or("");
        let normalized = aether_core::sync::validate_pairing_code(raw)?;
        let salt = aether_core::sync::derive_deterministic_sync_salt(&normalized);
        let salt_hex: String = salt.iter().map(|b| format!("{b:02x}")).collect();
        let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut state = load_sync_state(&self.runtime.data_dir);
        if state.kdf.is_none() {
            state.kdf = Some(aether_core::sync::SyncKdfMeta {
                algorithm: "pairing-v2".to_string(),
                salt: salt_hex.clone(),
                log_n: 15,
                r: 8,
                p: 1,
                key_len: 32,
            });
        }
        state.last_error = None;
        save_sync_state(&self.runtime.data_dir, &state)?;
        let status = state.to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
        self.emit("event:sync-status-updated", json!(&status));
        Ok(json!({
            "ok": true,
            "normalizedCode": normalized,
            "saltFingerprint": &salt_hex[..16],
            "status": status,
        }))
    }

    fn handle_sync_set_tier(&self, args: &[Value]) -> Result<Value, String> {
        let obj = args.first().and_then(|v| v.as_object());
        let tier = args
            .first()
            .and_then(|v| {
                v.as_str()
                    .or_else(|| v.get("tier").and_then(|t| t.as_str()))
            })
            .map(str::trim)
            .filter(|s| matches!(*s, "tier1-spake2" | "tier2-byoc" | "tier3-byos"))
            .ok_or_else(|| {
                "Invalid sync tier: expected tier1-spake2, tier2-byoc, or tier3-byos".to_string()
            })?;
        let byoc_provider = obj
            .and_then(|o| o.get("byocProvider").and_then(|v| v.as_str()))
            .map(String::from);
        let byoc_path_arg = obj
            .and_then(|o| o.get("byocPath").and_then(|v| v.as_str()))
            .map(str::trim)
            .map(String::from);
        let mut cfg = load_sync_tier_config(&self.runtime.data_dir);
        cfg.tier = tier.to_string();
        if byoc_provider.is_some() {
            cfg.byoc_provider = byoc_provider.clone();
        }
        if let Some(p) = byoc_path_arg {
            cfg.byoc_path = if p.is_empty() { None } else { Some(p) };
        }
        save_sync_tier_config(&self.runtime.data_dir, &cfg)?;
        let status = load_sync_state(&self.runtime.data_dir)
            .to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
        self.emit(
            "event:sync-status-updated",
            enrich_sync_status_json(&self.runtime.data_dir, &status),
        );
        Ok(json!({
            "ok": true,
            "tier": cfg.tier,
            "byocProvider": cfg.byoc_provider,
            "byocPath": cfg.byoc_path,
        }))
    }
}
