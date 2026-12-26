use super::helpers::{
    active_http_proxy_url_for, mount_partition_in, notify_ticker_pair,
    schedule_coalesced_origin_zoom_save, unmount_partition_in,
};
use super::AppRuntime;
use crate::browser;
use crate::locale_strings::{LocaleStrings, GLOBAL_LOCALE};
use crate::translator;
use crate::webview2_hooks::{SharedTabEnvManager, TabEnvConfig};
use aether_core::storage::write_json_atomic;
use aether_tunnel::TunnelMode;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ZOOM_SAVE_DEBOUNCE: Duration = Duration::from_millis(250);

impl AppRuntime {
    /// Wakes the background ticker thread immediately when dirty/telemetry/tab flags transition.
    pub fn notify_ticker(&self) {
        notify_ticker_pair(&self.ticker_wake);
    }

    pub fn active_http_proxy_url(&self) -> Option<String> {
        active_http_proxy_url_for(
            &self.tunnel,
            &self.effective_proxy_port,
            &self.proxy_auth_password,
        )
    }

    pub fn proxy_auth_credentials(&self) -> Option<(String, String)> {
        if self.tunnel.is_some()
            && !self.proxy_auth_realm.is_empty()
            && !self.proxy_auth_password.is_empty()
        {
            Some((
                self.proxy_auth_realm.clone(),
                self.proxy_auth_password.clone(),
            ))
        } else {
            None
        }
    }

    pub fn sync_translator_proxy(&self) {
        let is_tor = self
            .tunnel
            .as_ref()
            .is_some_and(|t| t.status().mode == TunnelMode::Tor);
        let has_private_ws_lane = self
            .tunnel
            .as_ref()
            .is_some_and(|t| t.has_active_tor_or_proxy_workspace_lane());
        translator::set_active_proxy_mode(self.active_http_proxy_url(), is_tor);
        crate::webview2_hooks::resource_filter::set_workspace_private_lane_active(
            has_private_ws_lane,
        );
    }

    pub fn sync_shortcuts_and_locale(&self, overrides: &HashMap<String, String>, language: &str) {
        if let Ok(mut map) = self.shortcut_map.lock() {
            map.sync_overrides(overrides);
        }
        let next_loc = LocaleStrings::for_language(language);
        if let Ok(mut loc) = self.locale_strings.lock() {
            *loc = next_loc.clone();
        }
        if let Ok(mut g) = GLOBAL_LOCALE.lock() {
            *g = next_loc;
        }
    }

    pub fn get_origin_zoom(&self, origin: &str) -> Option<f64> {
        let key = origin.trim();
        if key.is_empty() {
            return None;
        }
        self.origin_zooms
            .lock()
            .ok()
            .and_then(|m| m.get(key).copied())
    }

    pub fn set_origin_zoom(&self, origin: &str, factor: f64) -> f64 {
        let clamped = if factor.is_finite() {
            factor.clamp(0.25, 3.0)
        } else {
            1.0
        };
        let key = origin.trim();
        if key.is_empty() {
            return clamped;
        }
        if let Ok(mut m) = self.origin_zooms.lock() {
            if (clamped - 1.0).abs() <= 0.01 {
                m.remove(key);
            } else {
                m.insert(key.to_string(), clamped);
            }
        }
        self.persist_origin_zooms_async();
        clamped
    }

    pub fn persist_origin_zooms_async(&self) {
        schedule_coalesced_origin_zoom_save(
            Arc::clone(&self.origin_zooms),
            Arc::clone(&self.origin_zooms_save_lock),
            Arc::clone(&self.origin_zooms_dirty),
            Arc::clone(&self.origin_zooms_worker_active),
            self.data_dir.join("zoom-levels.json"),
            ZOOM_SAVE_DEBOUNCE,
        );
    }

    pub fn flush_origin_zooms_if_dirty_sync(&self) {
        if !self.origin_zooms_dirty.swap(false, Ordering::AcqRel) {
            return;
        }
        let _guard = self
            .origin_zooms_save_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let snapshot = self
            .origin_zooms
            .lock()
            .map(|m| m.clone())
            .unwrap_or_default();
        let zoom_path = self.data_dir.join("zoom-levels.json");
        if let Err(err) = write_json_atomic(&zoom_path, &snapshot) {
            eprintln!(
                "[aether] failed to flush origin zoom levels to {}: {err}",
                zoom_path.display()
            );
        }
    }

    pub fn folders_with_live_items_json(&self) -> serde_json::Value {
        let folders = self
            .tab_folders
            .lock()
            .map(|f| f.clone())
            .unwrap_or_default();
        let items_map = self
            .live_folder_items
            .lock()
            .map(|m| m.clone())
            .unwrap_or_default();
        let arr: Vec<serde_json::Value> = folders
            .into_iter()
            .map(|f| {
                let id = f.id.clone();
                let mut val = serde_json::to_value(f).unwrap_or(serde_json::Value::Null);
                if let Some(obj) = val.as_object_mut() {
                    if let Some(items) = items_map.get(&id) {
                        obj.insert("liveItems".to_string(), serde_json::json!(items));
                    }
                }
                val
            })
            .collect();
        serde_json::Value::Array(arr)
    }

    pub fn clear_tunnel_startup_error(&self) {
        if let Ok(mut err) = self.tunnel_startup_error.lock() {
            *err = None;
        }
    }

    pub fn tunnel_startup_error(&self) -> Option<String> {
        self.tunnel_startup_error
            .lock()
            .ok()
            .and_then(|err| err.clone())
    }

    pub fn mount_partition(&self, partition: &str) {
        if let Ok(mut map) = self.mounted_partitions.lock() {
            mount_partition_in(&mut map, partition);
        }
    }

    pub fn unmount_partition(&self, partition: &str) {
        if let Ok(mut map) = self.mounted_partitions.lock() {
            unmount_partition_in(&mut map, partition);
        }
    }

    pub fn unmount_partitions(&self, partitions: impl IntoIterator<Item = String>) {
        if let Ok(mut map) = self.mounted_partitions.lock() {
            for partition in partitions {
                unmount_partition_in(&mut map, &partition);
            }
        }
    }

    pub fn is_partition_mounted_anywhere(&self, partition: &str) -> bool {
        self.mounted_partitions
            .lock()
            .map(|map| map.get(partition).copied().unwrap_or(0) > 0)
            .unwrap_or(false)
    }

    pub fn queue_partition_wipe(&self, partition: &str, wipe: browser::PendingPartitionWipe) {
        if let Ok(mut map) = self.pending_partition_wipes.lock() {
            browser::queue_partition_wipe(&mut map, partition, wipe);
        }
    }

    pub fn consume_partition_wipe(&self, partition: &str) -> Option<browser::PendingPartitionWipe> {
        self.pending_partition_wipes
            .lock()
            .ok()
            .and_then(|mut map| browser::consume_partition_wipe(&mut map, partition))
    }

    pub fn remove_pending_partition_wipe(&self, partition: &str) {
        if let Ok(mut map) = self.pending_partition_wipes.lock() {
            map.remove(partition);
        }
    }

    // --- Shared WebView2 Tab Environment Manager ---

    pub fn tab_env_config_snapshot(&self) -> TabEnvConfig {
        self.tab_env_config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn update_tab_env_config(&self, config: TabEnvConfig) {
        if let Ok(mut cfg) = self.tab_env_config.lock() {
            *cfg = config.clone();
        }
        if let Ok(guard) = self.tab_env_manager.lock() {
            if let Some(ref mgr) = *guard {
                if let Ok(mut m) = mgr.lock() {
                    m.update_config(config);
                }
            }
        }
    }

    /// Lazily initializes and returns the single process-wide `SharedTabEnvManager` on the UI thread.
    #[allow(clippy::arc_with_non_send_sync)]
    pub fn get_or_init_tab_env_manager(
        &self,
        _hwnd_owner: isize,
        data_dir: Option<&Path>,
    ) -> Arc<Mutex<SharedTabEnvManager>> {
        let mut guard = self
            .tab_env_manager
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(ref existing) = *guard {
            return Arc::clone(existing);
        }
        let mut cfg = self.tab_env_config_snapshot();
        if let Some(dir) = data_dir {
            cfg.data_root = dir.to_path_buf();
        }
        let mgr = Arc::new(Mutex::new(SharedTabEnvManager::new(cfg)));
        *guard = Some(Arc::clone(&mgr));
        mgr
    }

    pub fn has_tab_env_manager(&self) -> bool {
        self.tab_env_manager
            .lock()
            .map(|g| g.is_some())
            .unwrap_or(false)
    }

    /// Ensures the local authenticated MCP pipe bridge matches `posture`:
    /// strictly stopped (zero threads, zero pipes) in `Pure` and `Assist` modes,
    /// started only in `Pilot` mode.
    pub fn sync_mcp_bridge_for_posture(
        &self,
        posture: aether_core::models::AiPosture,
        proxy: &tao::event_loop::EventLoopProxy<crate::events::UserEvent>,
    ) {
        let mut guard = self.mcp_bridge.lock().unwrap_or_else(|e| e.into_inner());
        if posture != aether_core::models::AiPosture::Pilot {
            let old = guard.take();
            drop(guard);
            drop(old);
            return;
        }
        if guard.is_some() {
            return;
        }
        let mcp_proxy = proxy.clone();
        match crate::mcp_bridge::start_mcp_bridge(&self.data_dir, move |req| {
            mcp_proxy
                .send_event(crate::events::UserEvent::McpBridgeRequest(req))
                .map_err(|e| format!("Failed to dispatch MCP bridge request: {e}"))
        }) {
            Ok(handle) => {
                *guard = Some(handle);
            }
            Err(err) => {
                eprintln!("[aether-mcp] failed to start MCP bridge: {err}");
            }
        }
    }

    /// Cleanly stops the local MCP bridge listener and removes `mcp-bridge.json`.
    pub fn shutdown_mcp_bridge(&self) {
        let old = self
            .mcp_bridge
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        drop(old);
    }
}
