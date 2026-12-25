//! `BrowserEngine` tab environment config sync, spare warming, tunnel migration, and teardown.

use super::super::ipc_tabs;
use super::super::BrowserEngine;
use super::helpers::{
    extract_tunnel_connecting_retry_url, is_tor_ephemeral_private_for_workspace_policy,
    resolve_tunnel_env_target, resolve_tunnel_env_target_with_lanes,
    should_mark_tunnel_retry_tab_loading, should_warm_spare_tab, tab_needs_env_migration,
    window_raw_hwnd, TunnelEnvTarget,
};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::INTERNAL_PROTOCOL;
use aether_tunnel::TunnelMode;
use serde_json::json;
use tao::window::Window;

pub(super) fn cancel_pending_ai_jobs_in_registry(
    pending_ai_jobs: &mut std::collections::HashMap<String, super::super::PendingAiJob>,
    tab_id: &str,
    reason: &str,
    mut resolve_ipc: impl FnMut(String, bool, serde_json::Value),
) -> usize {
    let cancelled: Vec<(String, std::sync::Arc<std::sync::atomic::AtomicBool>)> = pending_ai_jobs
        .iter()
        .filter(|(_, job)| job.tab_id == tab_id)
        .map(|(k, job)| (k.clone(), std::sync::Arc::clone(&job.cancel_flag)))
        .collect();
    let mut count = 0usize;
    for (req_id, cancel_flag) in cancelled {
        cancel_flag.store(true, std::sync::atomic::Ordering::Release);
        if let Some(job) = pending_ai_jobs.remove(&req_id) {
            super::super::ipc_media_ai::clear_ai_attachments(&job.ipc_id);
            let _ = super::super::ipc_media_ai::take_strict_isolation_ipc_id(&job.ipc_id);
            let _ = super::super::ipc_media_ai::take_streaming_ipc_id(&job.ipc_id);
            let _ = super::super::ipc_media_ai::discard_multi_tab_collector(&job.ipc_id);
            resolve_ipc(job.ipc_id, false, json!(reason));
            count += 1;
        }
    }
    count
}

impl BrowserEngine {
    pub(in crate::browser) fn sync_tab_env_config_from_settings(
        &self,
        settings: &aether_core::models::BrowserSettings,
    ) {
        let mut cfg = self.runtime.tab_env_config_snapshot();
        cfg.shield_config = settings.shield.clone();
        cfg.hardware_acceleration = settings.eco.hardware_acceleration;
        self.runtime.update_tab_env_config(cfg);
    }

    pub(in crate::browser) fn has_active_workspace_lanes(&self) -> bool {
        self.tunnel
            .as_ref()
            .is_some_and(|t| t.has_active_workspace_lanes())
    }

    pub(in crate::browser) fn is_tor_ephemeral_private_active(&self) -> bool {
        let tor_active = self
            .tunnel
            .as_ref()
            .is_some_and(|t| t.status().mode == TunnelMode::Tor);
        if !tor_active {
            return false;
        }
        self.storage_lock().settings().tunnel.tor_ephemeral_private
    }

    pub(in crate::browser) fn is_tor_ephemeral_private_active_for_workspace(
        &self,
        ws_id: &str,
    ) -> bool {
        let setting_enabled = self
            .storage_lock()
            .settings_ref()
            .tunnel
            .tor_ephemeral_private;
        if !setting_enabled {
            return false;
        }
        let Some(ref tunnel) = self.tunnel else {
            return false;
        };
        let global_mode = tunnel.status().mode;
        let ws_lane_mode = tunnel.get_workspace_lane(ws_id).map(|p| p.mode);
        is_tor_ephemeral_private_for_workspace_policy(global_mode, ws_lane_mode, setting_enabled)
    }

    /// Returns the effective WebView2 tunnel environment routing mode and loopback proxy port.
    /// Whenever any workspace has an active non-`Direct` lane (even when global `TunnelMode::Off`),
    /// routes tabs through the shared `tunneled_env` on `primary_user_data_dir` so per-workspace
    /// `Proxy-Authorization: Basic ws-<id>` lane enforcement applies while preserving cookies.
    pub(in crate::browser) fn current_tunnel_mode_and_port(&self) -> (TunnelMode, u16) {
        let global_mode = self
            .tunnel
            .as_ref()
            .map(|t| t.status().mode)
            .unwrap_or(TunnelMode::Off);
        let has_lanes = self.has_active_workspace_lanes();
        let mode = if global_mode == TunnelMode::Off && has_lanes {
            TunnelMode::Proxy
        } else {
            global_mode
        };
        let runtime_port = self
            .runtime
            .effective_proxy_port
            .load(std::sync::atomic::Ordering::Acquire);
        let port = if runtime_port > 0 {
            runtime_port
        } else if self.security.effective_proxy_port > 0 {
            self.security.effective_proxy_port
        } else {
            self.tunnel.as_ref().map(|t| t.proxy_port()).unwrap_or(0)
        };
        (mode, port)
    }

    pub(in crate::browser) fn current_tunnel_env_target(&self) -> (bool, u16, bool) {
        let (mode, port) = self.current_tunnel_mode_and_port();
        let want_tunneled = mode != TunnelMode::Off;
        let tor_ephemeral =
            self.is_tor_ephemeral_private_active_for_workspace(&self.tab_state.active_workspace_id);
        (want_tunneled, port, tor_ephemeral)
    }

    pub(in crate::browser) fn invalidate_spare_tab_if_needed(&self) {
        if self.runtime.has_tab_env_manager() {
            let env_mgr = self.runtime.get_or_init_tab_env_manager(0, None);
            let stale_spare = {
                let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
                mgr.take_spare_webview()
            };
            drop(stale_spare);
        }
    }

    pub(in crate::browser) fn warm_spare_tab_if_idle(&mut self, window: &Window) {
        let policy = self.hibernation_lock().policy();
        let any_loading = self.tabs.iter().any(|t| t.is_loading);
        if !should_warm_spare_tab(
            self.session.shutdown_done,
            self.overlay_visible,
            window.is_minimized(),
            !self.tab_state.tab_webviews.is_empty(),
            any_loading,
            self.runtime.has_tab_env_manager(),
            policy.memory_usage_target_low,
        ) {
            return;
        }
        let (mode, port) = self.current_tunnel_mode_and_port();
        let use_tunneled_env = match resolve_tunnel_env_target(mode, port) {
            TunnelEnvTarget::DirectQuic => false,
            TunnelEnvTarget::Tunneled { .. } => true,
            TunnelEnvTarget::FailClosedWaiting => return,
        };
        let active_ws_private = self
            .tab_state
            .workspaces
            .iter()
            .find(|w| w.id == self.tab_state.active_workspace_id)
            .is_some_and(|w| w.is_private);
        let ws_id = self.tab_state.active_workspace_id.clone();
        let is_private =
            active_ws_private || self.is_tor_ephemeral_private_active_for_workspace(&ws_id);
        let raw_hwnd = window_raw_hwnd(window);
        let env_mgr = self.runtime.get_or_init_tab_env_manager(raw_hwnd, None);
        #[cfg(target_os = "windows")]
        {
            let parent = windows::Win32::Foundation::HWND(raw_hwnd as *mut _);
            let _ = webview2_hooks::env_manager::warm_spare_if_idle_unlocked(
                &env_mgr,
                parent,
                &ws_id,
                is_private,
                use_tunneled_env,
                port,
            );
        }
        #[cfg(not(target_os = "windows"))]
        {
            let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
            let _ = mgr.warm_spare_if_idle(raw_hwnd, &ws_id, is_private, use_tunneled_env, port);
        }
    }

    pub(in crate::browser) fn migrate_tab_webview_to_current_env(
        &mut self,
        tab_id: &str,
        window: &Window,
    ) {
        let Some((url, is_hibernated)) = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| (t.url.clone(), t.is_hibernated))
        else {
            self.tab_state.pending_env_migration_tabs.remove(tab_id);
            return;
        };
        if is_hibernated || url.starts_with(INTERNAL_PROTOCOL) {
            self.tab_state.pending_env_migration_tabs.remove(tab_id);
            return;
        }
        self.remove_tab_webview(tab_id);
        self.ensure_tab_webview(tab_id, &url, window);
    }

    pub fn reconcile_tunnel_tab_migration(
        &mut self,
        mode: TunnelMode,
        proxy_port: u16,
        window: &Window,
    ) {
        let has_lanes = self.has_active_workspace_lanes();
        let effective_port = if proxy_port > 0 {
            proxy_port
        } else {
            self.tunnel.as_ref().map(|t| t.proxy_port()).unwrap_or(0)
        };
        let target = resolve_tunnel_env_target_with_lanes(mode, has_lanes, effective_port);
        let sidebar_mode = if mode == TunnelMode::Off && has_lanes {
            TunnelMode::Proxy
        } else {
            mode
        };
        if target == TunnelEnvTarget::FailClosedWaiting {
            if self.runtime.has_tab_env_manager() {
                let env_mgr = self
                    .runtime
                    .get_or_init_tab_env_manager(window_raw_hwnd(window), None);
                let (stale_spare, extra_spare) = {
                    let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
                    let spare = mgr.take_spare_webview();
                    let extra = if (mode == TunnelMode::Off && !has_lanes) || effective_port == 0 {
                        mgr.invalidate_tunneled_env()
                    } else {
                        None
                    };
                    (spare, extra)
                };
                drop(stale_spare);
                drop(extra_spare);
            }
            self.reconcile_sidebar_tunnel_env(sidebar_mode, effective_port, window);
            return;
        }

        let mut migrating_ids: Vec<String> = Vec::new();
        let live_ids: Vec<String> = self.tab_state.tab_webviews.keys().cloned().collect();
        for tid in live_ids {
            let (current_tunneled, current_private) = self
                .tab_state
                .tab_webviews
                .get(&tid)
                .map(|wv| (wv.is_tunneled(), wv.is_private()))
                .unwrap_or((false, false));
            let current_port = self
                .tab_state
                .tab_env_proxy_ports
                .get(&tid)
                .copied()
                .unwrap_or(0);
            let (tab_is_private, tab_ws_id) = self
                .tabs
                .iter()
                .find(|t| t.id == tid)
                .map(|t| (t.is_private, t.workspace_id.clone()))
                .unwrap_or_else(|| (false, self.tab_state.active_workspace_id.clone()));
            let force_private = self.is_tor_ephemeral_private_active_for_workspace(&tab_ws_id);
            if tab_needs_env_migration(
                current_tunneled,
                current_port,
                current_private,
                tab_is_private,
                force_private,
                target,
            ) {
                migrating_ids.push(tid);
            } else {
                self.tab_state.pending_env_migration_tabs.remove(&tid);
            }
        }

        #[cfg(target_os = "windows")]
        let sidebar_force_private = self.is_tor_ephemeral_private_active_for_workspace("sidebar");
        #[cfg(target_os = "windows")]
        let sidebar_needs_migration = self.sidebar.webview.as_ref().is_some_and(|swv| {
            tab_needs_env_migration(
                swv.is_tunneled(),
                self.sidebar.proxy_port,
                swv.is_private(),
                false,
                sidebar_force_private,
                target,
            )
        });
        #[cfg(not(target_os = "windows"))]
        let sidebar_needs_migration = false;

        let reopen_sidebar = if sidebar_needs_migration {
            let saved = if self.sidebar.open {
                self.sidebar
                    .app_id
                    .clone()
                    .zip(self.sidebar.app_url.clone())
                    .map(|(id, url)| (id, url, self.sidebar.panel_width))
            } else {
                None
            };
            // Close the outgoing sidebar controller BEFORE shutting down the outgoing environment
            // so the shared primary UserDataFolder is cleanly released for the incoming mode.
            self.reconcile_sidebar_tunnel_env(TunnelMode::Tor, 0, window);
            saved
        } else {
            None
        };

        let visible_ids = self.visible_tab_ids();
        let mut visible_to_recreate: Vec<String> = Vec::new();
        for tid in &migrating_ids {
            if visible_ids.contains(tid) {
                visible_to_recreate.push(tid.clone());
            }
            // Close EVERY outgoing controller (visible and background) so the outgoing
            // WebView2 browser process can flush cookies and exit cleanly before the incoming
            // environment opens the same shared UserDataFolder. Background tabs lazy-mount
            // on the new environment when activated.
            self.remove_tab_webview(tid);
        }

        if self.runtime.has_tab_env_manager() {
            let env_mgr = self
                .runtime
                .get_or_init_tab_env_manager(window_raw_hwnd(window), None);
            let timeout = webview2_hooks::env_manager::DEFAULT_ENV_SHUTDOWN_TIMEOUT;
            #[cfg(target_os = "windows")]
            {
                // Extract parked spare and detached environment handles under lock, drop the
                // MutexGuard, and close/pump Win32 shutdown messages strictly OUTSIDE the lock.
                let (stale_spare, shutdown_handles) = {
                    let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
                    let spare = mgr.take_spare_webview();
                    let mut handles = Vec::new();
                    match target {
                        TunnelEnvTarget::DirectQuic => {
                            if let Some(h) = mgr.take_tunneled_env_for_shutdown() {
                                handles.push(h);
                            }
                        }
                        TunnelEnvTarget::Tunneled { proxy_port: next } => {
                            if let Some(h) = mgr.take_direct_env_for_shutdown() {
                                handles.push(h);
                            }
                            if mgr.tunneled_proxy_port().is_some_and(|p| p != next) {
                                if let Some(h) = mgr.take_tunneled_env_for_shutdown() {
                                    handles.push(h);
                                }
                            }
                        }
                        TunnelEnvTarget::FailClosedWaiting => {}
                    }
                    (spare, handles)
                };
                drop(stale_spare);
                webview2_hooks::env_manager::wait_for_envs_shutdown(shutdown_handles, timeout);
            }
            #[cfg(not(target_os = "windows"))]
            {
                let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
                mgr.invalidate_spare();
                match target {
                    TunnelEnvTarget::DirectQuic => {
                        let _ = mgr.shutdown_tunneled_env_and_wait(timeout);
                    }
                    TunnelEnvTarget::Tunneled { proxy_port: next } => {
                        let _ = mgr.shutdown_direct_env_and_wait(timeout);
                        if mgr.tunneled_proxy_port().is_some_and(|p| p != next) {
                            let _ = mgr.shutdown_tunneled_env_and_wait(timeout);
                        }
                    }
                    TunnelEnvTarget::FailClosedWaiting => {}
                }
            }
        }

        let mut migrated_any = false;
        for tid in &visible_to_recreate {
            self.migrate_tab_webview_to_current_env(tid, window);
            migrated_any = true;
        }
        let tunnel_retry_tabs: Vec<(String, String)> = self
            .tabs
            .iter()
            .filter_map(|t| {
                if t.is_hibernated {
                    return None;
                }
                extract_tunnel_connecting_retry_url(&t.url).map(|url| (t.id.clone(), url))
            })
            .collect();
        let retried_any = !tunnel_retry_tabs.is_empty();
        for (tid, retry_url) in tunnel_retry_tabs {
            let is_visible = visible_ids.contains(&tid);
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tid) {
                tab.url = retry_url.clone();
                tab.is_loading = false;
            }
            if is_visible && !self.tab_state.tab_webviews.contains_key(&tid) {
                self.ensure_tab_webview(&tid, &retry_url, window);
                let is_mounted = self.tab_state.tab_webviews.contains_key(&tid);
                if should_mark_tunnel_retry_tab_loading(is_visible, is_mounted) {
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tid) {
                        tab.is_loading = true;
                    }
                    migrated_any = true;
                }
            }
        }
        if migrated_any {
            self.layout_webviews(window);
        }
        if retried_any {
            self.emit_tabs_now();
        }
        if let Some((app_id, url, width)) = reopen_sidebar {
            let _ = self.handle_ipc_sidebar(
                "sidebar:open-app",
                &[json!({ "appId": app_id, "url": url, "width": width })],
                window,
            );
        } else if !sidebar_needs_migration {
            self.reconcile_sidebar_tunnel_env(sidebar_mode, effective_port, window);
        }
        self.warm_spare_tab_if_idle(window);
    }

    pub(in crate::browser) fn cancel_pending_ai_jobs_for_tab(
        &mut self,
        tab_id: &str,
        reason: &str,
    ) -> usize {
        let proxy = &self.proxy;
        cancel_pending_ai_jobs_in_registry(
            &mut self.session.pending_ai_jobs,
            tab_id,
            reason,
            |id, ok, payload| {
                let _ = proxy.send_event(UserEvent::ResolveIpc { id, ok, payload });
            },
        )
    }

    pub(in crate::browser) fn cleanup_tab_metadata_and_hooks(&mut self, tab_id: &str) {
        ipc_tabs::clear_pending_history_tab(tab_id);
        super::super::tab_health::clear_tab_startup_health(tab_id);
        super::super::tab_health::clear_reload_zoom_guard(tab_id);
        self.on_tab_closed_cancel_translate(tab_id);
        super::super::ipc_v4::clear_ax_snapshot(tab_id);
        self.tab_state.pending_suspend_tabs.remove(tab_id);
        self.tab_state.pending_env_migration_tabs.remove(tab_id);
        self.tab_state.tab_env_proxy_ports.remove(tab_id);
        self.tab_state.last_thumbnail_capture.remove(tab_id);
        self.vault_ui.password_form_tabs.remove(tab_id);
        self.security.tab_certificates.remove(tab_id);
        self.tab_state.tab_media_states.remove(tab_id);
        self.security.pending_allowed_local_files.remove(tab_id);
        if self
            .vault_ui
            .pending_password_prompt
            .as_ref()
            .map(|p| p.tab_id.as_str())
            == Some(tab_id)
        {
            self.clear_pending_password_prompt();
        }
        let _ = self.cancel_pending_ai_jobs_for_tab(tab_id, "Tab closed or hibernated");
        self.tab_state.tab_visual_state.remove(tab_id);
        self.security
            .pending_burn_navigations
            .retain(|_, (tid, _)| tid != tab_id);
        webview2_hooks::security_cert::clear_tab_cert_scope(tab_id);
        webview2_hooks::cleanup_tab_hooks(tab_id);
    }

    pub(in crate::browser) fn remove_tab_webview(&mut self, tab_id: &str) {
        self.cleanup_tab_metadata_and_hooks(tab_id);
        self.telemetry.tab_pid_cache.remove_tab(tab_id);
        super::super::layout_chrome::remove_tab_logical_bounds(tab_id);
        let removed_wv = self.tab_state.tab_webviews.remove(tab_id);
        if let Some(wv) = removed_wv {
            webview2_hooks::invalidate_webview_region_cache(&wv);
            let env_key = webview2_hooks::get_webview_env_key(&wv);
            webview2_hooks::close_webview(&wv);
            drop(wv);
            if let Some(key) = env_key {
                if self.tab_state.tab_webviews.is_empty() {
                    webview2_hooks::evict_extended_cache_for_env(key);
                }
            }
        }
        self.sync_shared_background_tabs_flag();
    }

    pub(in crate::browser) fn drain_all_tab_webviews(&mut self, extra_tab_ids: &[String]) {
        let mut drain_ids: Vec<String> = self.tab_state.tab_webviews.keys().cloned().collect();
        for id in extra_tab_ids {
            if !drain_ids.contains(id) {
                drain_ids.push(id.clone());
            }
        }
        for id in &drain_ids {
            self.remove_tab_webview(id);
        }
        for (_, wv) in self.security.pending_burn_webviews.drain() {
            webview2_hooks::invalidate_webview_region_cache(&wv);
            let env_key = webview2_hooks::get_webview_env_key(&wv);
            webview2_hooks::close_webview(&wv);
            drop(wv);
            if let Some(key) = env_key {
                if self.tab_state.tab_webviews.is_empty() {
                    webview2_hooks::evict_extended_cache_for_env(key);
                }
            }
        }
    }

    pub fn cleanup_private_profile_with_mode(&mut self, sync_remove: bool) {
        let all_ids: Vec<String> = self.tab_state.tab_webviews.keys().cloned().collect();
        for id in all_ids {
            if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                webview2_hooks::clear_server_certificate_error_actions(wv);
            }
            self.remove_tab_webview(&id);
        }
        for (_, wv) in self.security.pending_burn_webviews.drain() {
            webview2_hooks::invalidate_webview_region_cache(&wv);
            webview2_hooks::close_webview(&wv);
            drop(wv);
        }
        self.purge_private_downloads_if_empty();
        webview2_hooks::security_cert::clear_temp_cert_bypasses_for_scope("private");
        if self.runtime.has_tab_env_manager() {
            let env_mgr = self.runtime.get_or_init_tab_env_manager(0, None);
            let timeout = webview2_hooks::env_manager::DEFAULT_ENV_SHUTDOWN_TIMEOUT;
            #[cfg(target_os = "windows")]
            {
                let (stale_spare, handles) = {
                    let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
                    if sync_remove {
                        mgr.take_all_for_shutdown_with_spare()
                    } else {
                        (mgr.take_spare_webview(), Vec::new())
                    }
                };
                drop(stale_spare);
                webview2_hooks::env_manager::wait_for_envs_shutdown(handles, timeout);
            }
            #[cfg(not(target_os = "windows"))]
            {
                let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
                if sync_remove {
                    mgr.shutdown_all_and_wait(timeout);
                } else {
                    mgr.invalidate_spare();
                }
            }
        }
    }

    pub(in crate::browser) fn wipe_private_context_if_empty(&mut self) {
        self.wipe_private_context_if_empty_with_mode(false);
    }

    pub(in crate::browser) fn wipe_private_context_if_empty_with_mode(
        &mut self,
        _sync_remove: bool,
    ) {
        let any_tor_ephemeral = self.is_tor_ephemeral_private_active()
            || (self
                .storage_lock()
                .settings_ref()
                .tunnel
                .tor_ephemeral_private
                && self.tunnel.as_ref().is_some_and(|t| {
                    t.lane_router()
                        .has_active_mode(aether_tunnel::WorkspaceRouteMode::Tor)
                }));
        if self.tabs.iter().any(|t| t.is_private) || any_tor_ephemeral {
            return;
        }
        if self.runtime.has_tab_env_manager() {
            let env_mgr = self.runtime.get_or_init_tab_env_manager(0, None);
            let stale_spare = {
                let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
                mgr.take_spare_webview()
            };
            drop(stale_spare);
        }
        self.purge_private_downloads_if_empty();
        webview2_hooks::security_cert::clear_temp_cert_bypasses_for_scope("private");
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::PendingAiJob;
    use super::cancel_pending_ai_jobs_in_registry;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    fn mk_job(ipc_id: &str, tab_id: &str) -> (PendingAiJob, Arc<AtomicBool>) {
        let flag = Arc::new(AtomicBool::new(false));
        let job = PendingAiJob {
            ipc_id: ipc_id.to_string(),
            request_id: format!("req-{ipc_id}"),
            cancel_flag: Arc::clone(&flag),
            tab_id: tab_id.to_string(),
            messages: Vec::new(),
            page_title: String::new(),
            page_url: String::new(),
            summarize_lang: None,
            is_private: false,
            draft_config: None,
        };
        (job, flag)
    }

    #[test]
    fn cancel_pending_ai_jobs_sets_flag_resolves_err_and_keeps_other_tabs() {
        let mut jobs = HashMap::new();
        let (j1, f1) = mk_job("ipc-1", "tab-a");
        let (j2, f2) = mk_job("ipc-2", "tab-b");
        jobs.insert("k1".to_string(), j1);
        jobs.insert("k2".to_string(), j2);

        let mut resolved = Vec::new();
        let count = cancel_pending_ai_jobs_in_registry(
            &mut jobs,
            "tab-a",
            "Tab closed or hibernated",
            |id, ok, payload| resolved.push((id, ok, payload)),
        );
        assert_eq!(count, 1);
        assert!(f1.load(Ordering::Acquire));
        assert!(!f2.load(Ordering::Acquire));
        assert!(!jobs.contains_key("k1"));
        assert!(jobs.contains_key("k2"));
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].0, "ipc-1");
        assert!(!resolved[0].1);
        assert_eq!(resolved[0].2, serde_json::json!("Tab closed or hibernated"));
    }
}
