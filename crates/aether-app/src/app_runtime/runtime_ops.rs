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

static WS_PROXY_PW_INIT_LOCK: Mutex<()> = Mutex::new(());

/// Returns the dedicated per-workspace `(realm, 256-bit password)` for `ws-<workspace_id>`,
/// issuing and binding one lazily under `WS_PROXY_PW_INIT_LOCK` so concurrent window/tab
/// creation never overwrites an in-flight credential and triggers a 407 loop.
pub(crate) fn resolve_or_issue_workspace_proxy_creds(
    tunnel: &aether_tunnel::TunnelManager,
    realm: &str,
    fallback_password: &str,
    workspace_id: &str,
) -> Option<(String, String)> {
    if realm.is_empty() {
        return None;
    }
    let _guard = WS_PROXY_PW_INIT_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = tunnel.workspace_proxy_password(workspace_id) {
        return Some((realm.to_string(), existing));
    }
    match tunnel.issue_workspace_proxy_password(workspace_id) {
        Ok(issued) => Some((realm.to_string(), issued)),
        Err(_) if !fallback_password.is_empty() => {
            Some((realm.to_string(), fallback_password.to_string()))
        }
        Err(_) => None,
    }
}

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

    /// Returns `(realm, password)` scoped strictly to `workspace_id`'s dedicated 256-bit
    /// loopback proxy credential (`ws-<id>`), lazily issuing it on first tunneled WebView use.
    pub fn proxy_auth_credentials_for_workspace(
        &self,
        workspace_id: &str,
    ) -> Option<(String, String)> {
        let tunnel = self.tunnel.as_ref()?;
        resolve_or_issue_workspace_proxy_creds(
            tunnel,
            &self.proxy_auth_realm,
            &self.proxy_auth_password,
            workspace_id,
        )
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

#[cfg(test)]
mod tests {
    use super::resolve_or_issue_workspace_proxy_creds;
    use crate::webview2_hooks::tab_hooks::proxy_auth_username_for_workspace;
    use aether_tunnel::{TunnelManager, TunnelMode, TunnelRuntimeConfig};
    use base64::Engine as _;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::sync::Arc;
    use std::time::Duration;
    use uuid::Uuid;

    fn send_proxy_connect_status(port: u16, basic_creds: Option<&str>) -> u16 {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect local proxy");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let auth_hdr = match basic_creds {
            Some(c) => format!(
                "Proxy-Authorization: Basic {}\r\n",
                base64::engine::general_purpose::STANDARD.encode(c)
            ),
            None => String::new(),
        };
        let req = format!("CONNECT 127.0.0.1:1 HTTP/1.1\r\nHost: 127.0.0.1:1\r\n{auth_hdr}\r\n");
        stream.write_all(req.as_bytes()).unwrap();
        let mut buf = [0u8; 512];
        let n = stream.read(&mut buf).unwrap();
        let head = String::from_utf8_lossy(&buf[..n]);
        head.lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse::<u16>().ok())
            .expect("HTTP status code")
    }

    #[test]
    fn workspace_proxy_credentials_are_isolated_stable_and_prevent_cross_ws_auth() {
        let dir = std::env::temp_dir().join(format!("aether-ws-proxy-creds-{}", Uuid::new_v4()));
        let mgr = TunnelManager::start(
            &dir,
            TunnelMode::Doh,
            TunnelRuntimeConfig::default(),
            "cloudflare",
            "",
            Arc::new(|_| {}),
        )
        .expect("start local proxy");
        let port = mgr.proxy_port();
        assert!(port > 0);
        let realm = "aether-test-realm";
        let fallback_pw = aether_core::net::generate_proxy_secret_256();
        mgr.set_proxy_auth_credentials(
            Some(format!("aether:{fallback_pw}")),
            Some(realm.to_string()),
        );

        // Empty realm fails closed to None.
        assert!(
            resolve_or_issue_workspace_proxy_creds(&mgr, "", &fallback_pw, "ws-alpha").is_none()
        );

        // Issuing twice is idempotent (prevents concurrent tab creation 407 races).
        let (r1, pw_a1) =
            resolve_or_issue_workspace_proxy_creds(&mgr, realm, &fallback_pw, "ws-alpha").unwrap();
        let (r2, pw_a2) =
            resolve_or_issue_workspace_proxy_creds(&mgr, realm, &fallback_pw, "ws-alpha").unwrap();
        let (_, pw_b) =
            resolve_or_issue_workspace_proxy_creds(&mgr, realm, &fallback_pw, "ws-beta").unwrap();
        assert_eq!(r1, realm);
        assert_eq!(r2, realm);
        assert_eq!(pw_a1, pw_a2);
        assert_eq!(pw_a1.len(), 64);
        assert_eq!(pw_b.len(), 64);
        assert_ne!(pw_a1, pw_b);
        assert_ne!(pw_a1, fallback_pw);

        let user_a = proxy_auth_username_for_workspace("ws-alpha");
        let user_b = proxy_auth_username_for_workspace("ws-beta");
        assert_eq!(send_proxy_connect_status(port, None), 407);
        assert_ne!(
            send_proxy_connect_status(port, Some(&format!("{user_a}:{pw_a1}"))),
            407
        );
        assert_ne!(
            send_proxy_connect_status(port, Some(&format!("{user_b}:{pw_b}"))),
            407
        );
        // Native ureq default `aether` account keeps working.
        assert_ne!(
            send_proxy_connect_status(port, Some(&format!("aether:{fallback_pw}"))),
            407
        );

        // Cross-workspace, default-on-workspace, and workspace-on-default attempts all return 407.
        assert_eq!(
            send_proxy_connect_status(port, Some(&format!("{user_b}:{pw_a1}"))),
            407
        );
        assert_eq!(
            send_proxy_connect_status(port, Some(&format!("{user_a}:{pw_b}"))),
            407
        );
        assert_eq!(
            send_proxy_connect_status(port, Some(&format!("{user_a}:{fallback_pw}"))),
            407
        );
        assert_eq!(
            send_proxy_connect_status(port, Some(&format!("aether:{pw_a1}"))),
            407
        );

        // Removing a deleted workspace clears its bound secret and re-issuing rotates cleanly.
        mgr.remove_workspace_proxy_password("ws-alpha");
        assert!(mgr.workspace_proxy_password("ws-alpha").is_none());
        let (_, pw_a_rotated) =
            resolve_or_issue_workspace_proxy_creds(&mgr, realm, &fallback_pw, "ws-alpha").unwrap();
        assert_ne!(pw_a_rotated, pw_a1);
        assert_eq!(
            send_proxy_connect_status(port, Some(&format!("{user_a}:{pw_a1}"))),
            407
        );
        assert_ne!(
            send_proxy_connect_status(port, Some(&format!("{user_a}:{pw_a_rotated}"))),
            407
        );

        // Invalid workspace ID falls back to default `aether` credentials matching tab_hooks.
        let (_, bad_pw) =
            resolve_or_issue_workspace_proxy_creds(&mgr, realm, &fallback_pw, "bad:user").unwrap();
        assert_eq!(bad_pw, fallback_pw);
        assert_eq!(proxy_auth_username_for_workspace("bad:user"), "aether");

        mgr.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
