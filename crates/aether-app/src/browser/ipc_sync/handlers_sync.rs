//! Synchronous `sync:*` IPC handlers for status, configuration, disconnect, pairing, and tiers.

use super::super::BrowserEngine;
use super::byoc::{
    enrich_sync_status_json, load_sync_tier_config, save_sync_tier_config, validate_safe_local_path,
};
use super::scheduler::{
    bump_burn_generation, set_auto_sync_configured_cache, update_auto_sync_cache_from_state,
    AUTO_SYNC_SCHEDULER, SYNC_IN_FLIGHT, SYNC_STATE_IO_LOCK,
};
use aether_core::byoc_sync::ByocWebDavTransport;
use aether_core::sync::{
    load_sync_state, save_sync_state, seal_bearer_token_dpapi, secure_wipe_file,
    validate_relay_url_syntax, validate_sync_endpoint_syntax, wipe_sync_state_file, SyncLocalState,
    SyncSnapshot,
};
use serde_json::Value;
use std::sync::atomic::Ordering;
use std::time::Instant;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct SyncCollectionsPatch {
    pub(super) bookmarks: Option<bool>,
    pub(super) settings: Option<bool>,
    pub(super) workspaces: Option<bool>,
    pub(super) reading_list: Option<bool>,
    pub(super) history: Option<bool>,
    pub(super) open_tabs: Option<bool>,
    pub(super) vault: Option<bool>,
}

pub(super) fn parse_collections_patch(val: &Value) -> Result<SyncCollectionsPatch, String> {
    let cols = val.as_object().ok_or_else(|| {
        "Invalid SyncConfigPatch payload: collections must be an object".to_string()
    })?;
    let opt_bool = |k: &str| -> Result<Option<bool>, String> {
        match cols.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Bool(b)) => Ok(Some(*b)),
            Some(_) => Err(format!("collections.{k} must be a boolean")),
        }
    };
    Ok(SyncCollectionsPatch {
        bookmarks: opt_bool("bookmarks")?,
        settings: opt_bool("settings")?,
        workspaces: opt_bool("workspaces")?,
        reading_list: opt_bool("readingList")?,
        history: opt_bool("history")?,
        open_tabs: opt_bool("openTabs")?,
        vault: opt_bool("vault")?,
    })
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
                // Borrow directly from `args` so sensitive fields like `bearerToken` are never cloned.
                let obj = match args.first() {
                    None | Some(Value::Null) => None,
                    Some(Value::Object(map)) => Some(map),
                    Some(_) => {
                        return Err("Invalid SyncConfigPatch payload: expected object".to_string());
                    }
                };

                let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut state = load_sync_state(&self.runtime.data_dir);

                if let Some(cols_val) = obj
                    .and_then(|m| m.get("collections"))
                    .filter(|v| !v.is_null())
                {
                    let cols = parse_collections_patch(cols_val)?;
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

                if let Some(ep_val) = obj.and_then(|m| m.get("endpointUrl")) {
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

                if let Some(auto_val) = obj
                    .and_then(|m| m.get("autoSyncEnabled"))
                    .filter(|v| !v.is_null())
                {
                    let enabled = auto_val
                        .as_bool()
                        .ok_or_else(|| "autoSyncEnabled must be a boolean".to_string())?;
                    state.auto_sync_enabled = enabled;
                }

                if let Some(tok_val) = obj.and_then(|m| m.get("bearerToken")) {
                    match tok_val {
                        Value::Null => {
                            state.encrypted_bearer_token = None;
                        }
                        Value::String(raw) => {
                            // Seal directly from borrowed IPC arg without creating an unzeroized clone.
                            let trimmed = raw.trim();
                            if trimmed.is_empty() {
                                state.encrypted_bearer_token = None;
                            } else {
                                let sealed = seal_bearer_token_dpapi(trimmed)?;
                                state.encrypted_bearer_token = Some(sealed);
                            }
                        }
                        _ => return Err("bearerToken must be a string or null".to_string()),
                    }
                }

                state.last_error = None;
                save_sync_state(&self.runtime.data_dir, &state)?;
                update_auto_sync_cache_from_state(&self.runtime.data_dir, &state);
                let status = state.to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
                let enriched = enrich_sync_status_json(&self.runtime.data_dir, &status);
                self.emit("event:sync-status-updated", enriched.clone());
                Ok(enriched)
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
                bump_burn_generation(&self.runtime.data_dir);
                super::handlers_deferred::cancel_active_pairing_watcher();
                let status = if wipe_local {
                    wipe_sync_state_file(&self.runtime.data_dir);
                    secure_wipe_file(&self.runtime.data_dir.join("sync_tier.json"));
                    secure_wipe_file(&self.runtime.data_dir.join("sync_v2_byoc.json"));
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
                    state.auto_sync_enabled = false;
                    state.last_sync_at = None;
                    state.last_error = None;
                    state.revision = 0;
                    state.records = SyncSnapshot::default();
                    save_sync_state(&self.runtime.data_dir, &state)?;
                    secure_wipe_file(&self.runtime.data_dir.join("sync_v2_byoc.json"));
                    let mut tier_cfg = load_sync_tier_config(&self.runtime.data_dir);
                    tier_cfg.pairing_room_id = None;
                    tier_cfg.pairing_mode = None;
                    tier_cfg.clear_pending_pairing_secrets();
                    tier_cfg.relay_last_delta_seq = None;
                    tier_cfg.relay_checkpoint_etag = None;
                    tier_cfg.relay_last_send_tab_seq = None;
                    tier_cfg.encrypted_webdav_password = None;
                    tier_cfg.encrypted_webdav_token = None;
                    if let Err(err) = save_sync_tier_config(&self.runtime.data_dir, &tier_cfg) {
                        eprintln!("[aether-sync] warning: failed to persist cleared sync tier config: {err}");
                    }
                    set_auto_sync_configured_cache(false);
                    if let Ok(mut sched) = AUTO_SYNC_SCHEDULER.lock() {
                        sched.reset_runtime_state(Instant::now());
                    }
                    state.to_status(false)
                };
                let enriched = enrich_sync_status_json(&self.runtime.data_dir, &status);
                self.emit("event:sync-status-updated", enriched.clone());
                Ok(enriched)
            })(),
            "sync:set-tier" => self.handle_sync_set_tier(args),
            _ => return None,
        };
        Some(res)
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

        let _io_guard = SYNC_STATE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut cfg = load_sync_tier_config(&self.runtime.data_dir);
        cfg.tier = tier.to_string();
        if byoc_provider.is_some() {
            cfg.byoc_provider = byoc_provider;
        }
        if let Some(p) = byoc_path_arg {
            cfg.byoc_path = if p.is_empty() {
                None
            } else if p.starts_with("https://") || p.starts_with("http://") {
                Some(ByocWebDavTransport::validate_url_syntax(&p)?)
            } else {
                validate_safe_local_path(&p)?;
                Some(p)
            };
        }
        if let Some(allow_loopback) = obj
            .and_then(|o| o.get("relayAllowLoopbackHttp"))
            .and_then(|v| v.as_bool())
        {
            cfg.relay_allow_loopback_http = Some(allow_loopback);
        }
        let allow_loopback = cfg.relay_allow_loopback_http.unwrap_or(false);

        if let Some(relay_val) = obj.and_then(|o| o.get("relayUrl")) {
            match relay_val {
                Value::Null => {
                    cfg.relay_url = None;
                    cfg.relay_last_delta_seq = None;
                    cfg.relay_checkpoint_etag = None;
                    cfg.relay_last_send_tab_seq = None;
                }
                Value::String(raw) => {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        cfg.relay_url = None;
                        cfg.relay_last_delta_seq = None;
                        cfg.relay_checkpoint_etag = None;
                        cfg.relay_last_send_tab_seq = None;
                    } else {
                        let (_, normalized, _) =
                            validate_relay_url_syntax(trimmed, allow_loopback)?;
                        if cfg.relay_url.as_deref() != Some(normalized.as_str()) {
                            cfg.relay_last_delta_seq = None;
                            cfg.relay_checkpoint_etag = None;
                            cfg.relay_last_send_tab_seq = None;
                            cfg.pairing_room_id = None;
                            cfg.clear_pending_pairing_secrets();
                        }
                        cfg.relay_url = Some(normalized);
                    }
                }
                _ => return Err("relayUrl must be a string or null".to_string()),
            }
        } else if tier == "tier1-spake2" {
            if let Some(ep) = obj
                .and_then(|o| o.get("endpointUrl"))
                .and_then(|v| v.as_str())
            {
                let trimmed = ep.trim();
                if !trimmed.is_empty() {
                    let (_, normalized, _) = validate_relay_url_syntax(trimmed, allow_loopback)?;
                    cfg.relay_url = Some(normalized);
                }
            }
        }

        if let Some(dav_val) = obj.and_then(|o| o.get("webdavUrl")) {
            match dav_val {
                Value::Null => cfg.webdav_url = None,
                Value::String(raw) => {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        cfg.webdav_url = None;
                    } else {
                        let normalized = ByocWebDavTransport::validate_url_syntax(trimmed)?;
                        cfg.webdav_url = Some(normalized);
                    }
                }
                _ => return Err("webdavUrl must be a string or null".to_string()),
            }
        }

        if let Some(user_val) = obj.and_then(|o| o.get("webdavUsername")) {
            match user_val {
                Value::Null => cfg.webdav_username = None,
                Value::String(raw) => {
                    let trimmed = raw.trim();
                    cfg.webdav_username = if trimmed.is_empty() {
                        None
                    } else {
                        Some(trimmed.to_string())
                    };
                }
                _ => return Err("webdavUsername must be a string or null".to_string()),
            }
        }

        if let Some(pw_val) = obj.and_then(|o| o.get("webdavPassword")) {
            match pw_val {
                Value::Null => cfg.encrypted_webdav_password = None,
                Value::String(raw) => {
                    // Seal directly from borrowed IPC arg without creating an extra heap clone.
                    let trimmed = raw.trim();
                    cfg.encrypted_webdav_password = if trimmed.is_empty() {
                        None
                    } else {
                        Some(seal_bearer_token_dpapi(trimmed)?)
                    };
                }
                _ => return Err("webdavPassword must be a string or null".to_string()),
            }
        }

        if let Some(tok_val) = obj.and_then(|o| o.get("webdavToken")) {
            match tok_val {
                Value::Null => cfg.encrypted_webdav_token = None,
                Value::String(raw) => {
                    // Seal directly from borrowed IPC arg without creating an extra heap clone.
                    let trimmed = raw.trim();
                    cfg.encrypted_webdav_token = if trimmed.is_empty() {
                        None
                    } else {
                        Some(seal_bearer_token_dpapi(trimmed)?)
                    };
                }
                _ => return Err("webdavToken must be a string or null".to_string()),
            }
        }

        save_sync_tier_config(&self.runtime.data_dir, &cfg)?;
        let state = load_sync_state(&self.runtime.data_dir);
        update_auto_sync_cache_from_state(&self.runtime.data_dir, &state);
        let status = state.to_status(SYNC_IN_FLIGHT.load(Ordering::Acquire));
        let enriched = enrich_sync_status_json(&self.runtime.data_dir, &status);
        self.emit("event:sync-status-updated", enriched.clone());
        Ok(enriched)
    }
}
