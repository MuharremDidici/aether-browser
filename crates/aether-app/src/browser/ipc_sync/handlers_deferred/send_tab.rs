//! Relay v2 Send-Tab deferred IPC handlers (`sync:send-tab`, `sync:poll-sent-tabs`).

use super::super::super::{arg_str, BrowserEngine, IpcMessage, IpcReply};
use super::super::byoc::{load_sync_tier_config, resolve_tier1_relay_url, save_sync_tier_config};
use super::super::byos::queue_synced_open_tabs;
use super::super::scheduler::{SYNC_ENGINE_DIRTY, SYNC_STATE_IO_LOCK};
use crate::events::UserEvent;
use aether_core::models::SavedTab;
use aether_core::sync::{
    derive_relay_bearer_token, derive_sync_subkeys, is_safe_synced_url, load_sync_state,
    open_send_tab_payload, seal_send_tab_payload, sync_now_millis, unseal_bearer_token_dpapi,
    unseal_root_key_dpapi, validate_sync_kdf_meta, SendTabPayload, SyncRelayV2Client,
};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use uuid::Uuid;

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
        if let Err(err) = save_sync_tier_config(data_dir, &tier_cfg) {
            eprintln!("[aether-sync] warning: failed to persist send-tab cursor: {err}");
        }
    }

    Ok(json!({
        "ok": true,
        "headSeq": polled.head_seq,
        "lastSeq": max_seq,
        "items": decrypted,
    }))
}

impl BrowserEngine {
    pub(super) fn handle_sync_send_tab(&mut self, msg: &IpcMessage) -> IpcReply {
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

        let err_proxy = proxy.clone();
        let err_ipc_id = ipc_id.clone();
        if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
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
        }) {
            eprintln!("[aether-sync] failed to queue send-tab task: {err}");
            let _ = err_proxy.send_event(UserEvent::ResolveIpc {
                id: err_ipc_id,
                ok: true,
                payload: json!({
                    "ok": false,
                    "error": format!("Failed to queue send-tab task: {err}"),
                }),
            });
        }
        IpcReply::Deferred
    }

    pub(super) fn handle_sync_poll_sent_tabs(&mut self, msg: &IpcMessage) -> IpcReply {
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

        let err_proxy = proxy.clone();
        let err_ipc_id = ipc_id.clone();
        if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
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
        }) {
            eprintln!("[aether-sync] failed to queue send-tab poll task: {err}");
            let _ = err_proxy.send_event(UserEvent::ResolveIpc {
                id: err_ipc_id,
                ok: true,
                payload: json!({
                    "ok": false,
                    "error": format!("Failed to queue send-tab poll task: {err}"),
                    "items": [],
                }),
            });
        }
        IpcReply::Deferred
    }
}
