//! Tab WebView2 creation via shared [`webview2_hooks::SharedTabEnvManager`] (`AetherWebView`),
//! live Direct HTTP/3 QUIC <-> Tunneled migration, URL sanitization, and per-tab teardown.

use super::forgetful::consume_partition_wipe;
use super::{ipc_vault, BrowserEngine};
use crate::events::UserEvent;
use crate::webview2_hooks::{self, AetherWebView, AsWebViewRef, TabWebViewSpec};
use aether_core::layout::compute_single_bounds;
use aether_core::models::INTERNAL_PROTOCOL;
use aether_tunnel::TunnelMode;
use serde_json::json;
use tao::dpi::LogicalSize;
use tao::event_loop::EventLoopProxy;
use tao::window::Window;

/// Unified tab WebView handle backing `BrowserEngine` (shared-env [`AetherWebView`]).
pub enum TabWebView {
    Aether(AetherWebView),
}

impl AsWebViewRef for TabWebView {
    #[cfg(target_os = "windows")]
    fn wv_controller(
        &self,
    ) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller> {
        match self {
            Self::Aether(awv) => awv.wv_controller(),
        }
    }

    fn wv_eval(&self, js: &str) -> Result<(), String> {
        match self {
            Self::Aether(awv) => awv.wv_eval(js),
        }
    }

    #[cfg(target_os = "windows")]
    fn wv_core(&self) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2> {
        match self {
            Self::Aether(awv) => awv.wv_core(),
        }
    }

    #[cfg(target_os = "windows")]
    fn wv_hwnd(&self) -> Option<windows::Win32::Foundation::HWND> {
        match self {
            Self::Aether(awv) => awv.wv_hwnd(),
        }
    }

    #[cfg(target_os = "windows")]
    fn wv_on_reparented(&self, new_parent: windows::Win32::Foundation::HWND) {
        match self {
            Self::Aether(awv) => awv.wv_on_reparented(new_parent),
        }
    }

    fn wv_close(&self) {
        match self {
            Self::Aether(awv) => awv.wv_close(),
        }
    }
}

impl TabWebView {
    pub fn load_url(&self, url: &str) -> Result<(), String> {
        match self {
            #[cfg(target_os = "windows")]
            Self::Aether(awv) => awv.load_url(url),
            #[cfg(not(target_os = "windows"))]
            Self::Aether(_) => {
                let _ = url;
                Err("WebView2 unsupported on non-Windows".to_string())
            }
        }
    }

    pub fn evaluate_script(&self, js: &str) -> Result<(), String> {
        match self {
            Self::Aether(awv) => awv.evaluate_script(js),
        }
    }

    pub fn set_visible(&self, visible: bool) -> Result<(), String> {
        match self {
            #[cfg(target_os = "windows")]
            Self::Aether(awv) => awv.set_visible(visible),
            #[cfg(not(target_os = "windows"))]
            Self::Aether(_) => {
                let _ = visible;
                Ok(())
            }
        }
    }

    pub fn is_tunneled(&self) -> bool {
        match self {
            #[cfg(target_os = "windows")]
            Self::Aether(awv) => awv.is_tunneled(),
            #[cfg(not(target_os = "windows"))]
            Self::Aether(_) => false,
        }
    }

    pub fn is_private(&self) -> bool {
        match self {
            #[cfg(target_os = "windows")]
            Self::Aether(awv) => awv.is_private(),
            #[cfg(not(target_os = "windows"))]
            Self::Aether(_) => false,
        }
    }

    pub fn profile_name(&self) -> &str {
        match self {
            #[cfg(target_os = "windows")]
            Self::Aether(awv) => awv.profile_name(),
            #[cfg(not(target_os = "windows"))]
            Self::Aether(_) => "default",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TunnelEnvTarget {
    DirectQuic,
    Tunneled { proxy_port: u16 },
    FailClosedWaiting,
}

pub(super) fn resolve_tunnel_env_target(mode: TunnelMode, proxy_port: u16) -> TunnelEnvTarget {
    if mode == TunnelMode::Off {
        TunnelEnvTarget::DirectQuic
    } else if proxy_port > 0 {
        TunnelEnvTarget::Tunneled { proxy_port }
    } else {
        TunnelEnvTarget::FailClosedWaiting
    }
}

pub(super) fn tab_needs_env_migration(
    current_is_tunneled: bool,
    current_proxy_port: u16,
    current_is_private: bool,
    force_private: bool,
    target: TunnelEnvTarget,
) -> bool {
    if force_private && !current_is_private {
        return true;
    }
    match target {
        TunnelEnvTarget::DirectQuic => current_is_tunneled,
        TunnelEnvTarget::Tunneled { proxy_port } => {
            !current_is_tunneled || current_proxy_port != proxy_port
        }
        TunnelEnvTarget::FailClosedWaiting => false,
    }
}

pub(super) fn window_raw_hwnd(window: &Window) -> isize {
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::WindowExtWindows;
        window.hwnd()
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = window;
        0
    }
}

impl BrowserEngine {
    pub(super) fn sync_tab_env_config_from_settings(
        &self,
        settings: &aether_core::models::BrowserSettings,
    ) {
        let mut cfg = self.runtime.tab_env_config_snapshot();
        cfg.shield_config = settings.shield.clone();
        cfg.hardware_acceleration = settings.eco.hardware_acceleration;
        self.runtime.update_tab_env_config(cfg);
    }

    pub(super) fn is_tor_ephemeral_private_active(&self) -> bool {
        let tor_active = self
            .tunnel
            .as_ref()
            .is_some_and(|t| t.status().mode == TunnelMode::Tor);
        if !tor_active {
            return false;
        }
        self.storage_lock().settings().tunnel.tor_ephemeral_private
    }

    pub(super) fn current_tunnel_mode_and_port(&self) -> (TunnelMode, u16) {
        let mode = self
            .tunnel
            .as_ref()
            .map(|t| t.status().mode)
            .unwrap_or(TunnelMode::Off);
        let runtime_port = self
            .runtime
            .effective_proxy_port
            .load(std::sync::atomic::Ordering::Acquire);
        let port = if runtime_port > 0 {
            runtime_port
        } else {
            self.security.effective_proxy_port
        };
        (mode, port)
    }

    pub(super) fn current_tunnel_env_target(&self) -> (bool, u16, bool) {
        let (mode, port) = self.current_tunnel_mode_and_port();
        let want_tunneled = mode != TunnelMode::Off;
        let tor_ephemeral = self.is_tor_ephemeral_private_active();
        (want_tunneled, port, tor_ephemeral)
    }

    pub(super) fn invalidate_spare_tab_if_needed(&self) {
        if self.runtime.has_tab_env_manager() {
            let env_mgr = self.runtime.get_or_init_tab_env_manager(0, None);
            let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
            mgr.invalidate_spare();
        }
    }

    pub(super) fn warm_spare_tab_if_idle(&mut self, window: &Window) {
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
        let is_private = active_ws_private || self.is_tor_ephemeral_private_active();
        let ws_id = self.tab_state.active_workspace_id.clone();
        let raw_hwnd = window_raw_hwnd(window);
        let env_mgr = self.runtime.get_or_init_tab_env_manager(raw_hwnd, None);
        let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
        #[cfg(target_os = "windows")]
        {
            let parent = windows::Win32::Foundation::HWND(raw_hwnd as *mut _);
            let _ = mgr.warm_spare_if_idle(parent, &ws_id, is_private, use_tunneled_env, port);
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = mgr.warm_spare_if_idle(raw_hwnd, &ws_id, is_private, use_tunneled_env, port);
        }
    }

    pub(super) fn migrate_tab_webview_to_current_env(&mut self, tab_id: &str, window: &Window) {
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
        let target = resolve_tunnel_env_target(mode, proxy_port);
        if target == TunnelEnvTarget::FailClosedWaiting {
            if self.runtime.has_tab_env_manager() {
                let env_mgr = self
                    .runtime
                    .get_or_init_tab_env_manager(window_raw_hwnd(window), None);
                let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
                mgr.invalidate_spare();
                if mode == TunnelMode::Off || proxy_port == 0 {
                    mgr.invalidate_tunneled_env();
                }
            }
            self.reconcile_sidebar_tunnel_env(mode, proxy_port, window);
            return;
        }

        let force_private = self.is_tor_ephemeral_private_active();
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
            if tab_needs_env_migration(
                current_tunneled,
                current_port,
                current_private,
                force_private,
                target,
            ) {
                migrating_ids.push(tid);
            } else {
                self.tab_state.pending_env_migration_tabs.remove(&tid);
            }
        }

        #[cfg(target_os = "windows")]
        let sidebar_needs_migration = self.sidebar.webview.as_ref().is_some_and(|swv| {
            tab_needs_env_migration(
                swv.is_tunneled(),
                self.sidebar.proxy_port,
                swv.is_private(),
                force_private,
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
            let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
            mgr.invalidate_spare();
            let timeout = webview2_hooks::env_manager::DEFAULT_ENV_SHUTDOWN_TIMEOUT;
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

        let mut migrated_any = false;
        for tid in visible_to_recreate {
            self.migrate_tab_webview_to_current_env(&tid, window);
            migrated_any = true;
        }
        if migrated_any {
            self.layout_webviews(window);
        }
        if let Some((app_id, url, width)) = reopen_sidebar {
            let _ = self.handle_ipc_sidebar(
                "sidebar:open-app",
                &[json!({ "appId": app_id, "url": url, "width": width })],
                window,
            );
        } else if !sidebar_needs_migration {
            self.reconcile_sidebar_tunnel_env(mode, proxy_port, window);
        }
        self.warm_spare_tab_if_idle(window);
    }

    pub(super) fn cleanup_tab_metadata_and_hooks(&mut self, tab_id: &str) {
        super::ipc_tabs::clear_pending_history_tab(tab_id);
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
        let cancelled_ai: Vec<String> = self
            .session
            .pending_ai_jobs
            .iter()
            .filter(|(_, job)| job.tab_id == tab_id)
            .map(|(k, _)| k.clone())
            .collect();
        for token in cancelled_ai {
            if let Some(job) = self.session.pending_ai_jobs.remove(&token) {
                let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                    id: job.ipc_id,
                    ok: true,
                    payload: json!({
                        "ok": false,
                        "message": "",
                        "error": "Tab closed or hibernated",
                    }),
                });
            }
        }
        self.tab_state.tab_visual_state.remove(tab_id);
        self.security
            .pending_burn_navigations
            .retain(|_, (tid, _)| tid != tab_id);
        webview2_hooks::security_cert::clear_tab_cert_scope(tab_id);
        webview2_hooks::cleanup_tab_hooks(tab_id);
    }

    pub(super) fn remove_tab_webview(&mut self, tab_id: &str) {
        self.cleanup_tab_metadata_and_hooks(tab_id);
        self.telemetry.tab_pid_cache.remove_tab(tab_id);
        let removed_wv = self.tab_state.tab_webviews.remove(tab_id);
        if let Some(wv) = removed_wv {
            webview2_hooks::invalidate_webview_region_cache(&wv);
            let env_key = webview2_hooks::get_webview_env_key(&wv);
            webview2_hooks::close_webview(&wv);
            drop(wv);
            if let Some(key) = env_key {
                webview2_hooks::evict_extended_cache_for_env(key);
            }
        }
        self.sync_shared_background_tabs_flag();
    }

    pub(super) fn drain_all_tab_webviews(&mut self, extra_tab_ids: &[String]) {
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
                webview2_hooks::evict_extended_cache_for_env(key);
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
            let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
            if sync_remove {
                mgr.shutdown_all_and_wait(
                    webview2_hooks::env_manager::DEFAULT_ENV_SHUTDOWN_TIMEOUT,
                );
            } else {
                mgr.invalidate_spare();
            }
        }
    }

    pub(super) fn wipe_private_context_if_empty(&mut self) {
        self.wipe_private_context_if_empty_with_mode(false);
    }

    pub(super) fn wipe_private_context_if_empty_with_mode(&mut self, _sync_remove: bool) {
        if self.tabs.iter().any(|t| t.is_private) || self.is_tor_ephemeral_private_active() {
            return;
        }
        if self.runtime.has_tab_env_manager() {
            let env_mgr = self.runtime.get_or_init_tab_env_manager(0, None);
            let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
            mgr.invalidate_spare();
        }
        self.purge_private_downloads_if_empty();
        webview2_hooks::security_cert::clear_temp_cert_bypasses_for_scope("private");
    }

    pub(super) fn ensure_tab_webview(&mut self, tab_id: &str, url: &str, window: &Window) {
        self.ensure_tab_webview_inner(tab_id, url, window, false);
    }

    pub(super) fn ensure_tab_webview_deferred_for_oauth(
        &mut self,
        tab_id: &str,
        url: &str,
        window: &Window,
    ) {
        self.ensure_tab_webview_inner(tab_id, url, window, true);
    }

    fn ensure_tab_webview_inner(
        &mut self,
        tab_id: &str,
        url: &str,
        window: &Window,
        defer_nav_for_oauth: bool,
    ) {
        if url.starts_with(INTERNAL_PROTOCOL) || self.tab_state.tab_webviews.contains_key(tab_id) {
            return;
        }

        let target_url = url.trim().to_string();
        let (tunnel_mode, proxy_port) = self.current_tunnel_mode_and_port();
        let use_tunneled_env = match resolve_tunnel_env_target(tunnel_mode, proxy_port) {
            TunnelEnvTarget::DirectQuic => false,
            TunnelEnvTarget::Tunneled { .. } => true,
            TunnelEnvTarget::FailClosedWaiting => {
                let _ = self.proxy.send_event(UserEvent::TabNavigationError {
                    tab_id: tab_id.to_string(),
                    url: target_url,
                    kind: "tunnel-connecting".to_string(),
                    code: "TUNNEL_PROXY_UNAVAILABLE".to_string(),
                });
                return;
            }
        };

        let scale = window.scale_factor();
        let eff_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let size: LogicalSize<i32> = window.inner_size().to_logical(eff_scale);
        let rect = compute_single_bounds(size.width, size.height, self.insets);
        let phys_bounds = (
            (rect.x as f64 * eff_scale).round() as i32,
            (rect.y as f64 * eff_scale).round() as i32,
            ((rect.width as f64 * eff_scale).round() as i32).max(1),
            ((rect.height as f64 * eff_scale).round() as i32).max(1),
        );

        let (tab_private, ws_id, initial_scroll_y, zoom_factor, is_muted) = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| {
                (
                    t.is_private,
                    t.workspace_id.clone(),
                    t.scroll_y,
                    t.zoom_factor,
                    t.is_muted,
                )
            })
            .unwrap_or((
                false,
                self.tab_state.active_workspace_id.clone(),
                None,
                1.0,
                false,
            ));

        let is_private = tab_private || self.is_tor_ephemeral_private_active();
        let partition = self.workspace_partition(&ws_id);
        if !is_private && self.security.mounted_partitions.insert(partition.clone()) {
            self.runtime.mount_partition(&partition);
        }

        let runtime = self.runtime.clone();
        let allowed_user_local_file = self.security.pending_allowed_local_files.remove(tab_id);
        let raw_hwnd = window_raw_hwnd(window);

        let mut spec = TabWebViewSpec::new(tab_id, &ws_id);
        spec.is_private = is_private;
        spec.use_tunneled_env = use_tunneled_env;
        spec.proxy_port = if use_tunneled_env { proxy_port } else { 0 };
        spec.bounds = phys_bounds;
        spec.visible = false;
        spec.initial_url = None;

        let env_mgr = runtime.get_or_init_tab_env_manager(raw_hwnd, None);
        let created = {
            let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
            #[cfg(target_os = "windows")]
            {
                let parent = windows::Win32::Foundation::HWND(raw_hwnd as *mut _);
                mgr.take_or_create_tab_webview(parent, spec)
            }
            #[cfg(not(target_os = "windows"))]
            {
                mgr.take_or_create_tab_webview(raw_hwnd, spec)
            }
        };

        match created {
            Ok(awv) => {
                let active_port = if use_tunneled_env { proxy_port } else { 0 };
                attach_tab_webview_events(&awv, tab_id, &self.proxy);
                let zoom_only = if (ipc_vault::extract_origin_strict(&target_url)
                    .and_then(|o| runtime.get_origin_zoom(&o))
                    .unwrap_or(zoom_factor)
                    - 1.0)
                    .abs()
                    > 0.01
                {
                    Some(
                        ipc_vault::extract_origin_strict(&target_url)
                            .and_then(|o| runtime.get_origin_zoom(&o))
                            .unwrap_or(zoom_factor),
                    )
                } else {
                    None
                };
                if let Some(ez) = zoom_only {
                    let _ = awv.zoom(ez);
                }

                let wrapped = TabWebView::Aether(awv);
                let mut defer_nav_until_burn = false;
                if !is_private {
                    let local_wipe = consume_partition_wipe(
                        &mut self.security.pending_partition_wipes,
                        &partition,
                    );
                    let shared_wipe = self.runtime.consume_partition_wipe(&partition);
                    let combined_wipe = match (local_wipe, shared_wipe) {
                        (Some(mut a), Some(b)) => {
                            a.merge(&b);
                            Some(a)
                        }
                        (Some(a), None) | (None, Some(a)) => Some(a),
                        (None, None) => None,
                    };
                    if let Some(wipe) = combined_wipe {
                        if wipe.full_burn {
                            webview2_hooks::clear_webview2_browsing_data(&wrapped);
                        } else {
                            webview2_hooks::clear_webview2_browsing_data_granular(
                                &wrapped,
                                wipe.cookies,
                                wipe.cache,
                                wipe.local_storage,
                                wipe.range_ms,
                            );
                        }
                    }
                    defer_nav_until_burn = self.flush_pending_forgetful_burns_for_partition(
                        &partition,
                        &wrapped,
                        tab_id,
                        &target_url,
                    );
                }

                let cert_scope =
                    webview2_hooks::security_cert::cert_scope_for_tab(is_private, &partition);
                webview2_hooks::security_cert::set_tab_cert_scope(tab_id, &cert_scope);

                webview2_hooks::attach_tab_hooks(
                    &wrapped,
                    tab_id.to_string(),
                    window.id(),
                    ws_id.clone(),
                    is_private,
                    initial_scroll_y,
                    allowed_user_local_file,
                    runtime.shield.clone(),
                    runtime.boost_css_map.clone(),
                    runtime.download_settings.clone(),
                    runtime.block_heavy_media.clone(),
                    runtime.shortcut_map.clone(),
                    runtime.locale_strings.clone(),
                    runtime.proxy_auth_credentials(),
                    active_port,
                    self.proxy.clone(),
                );
                webview2_hooks::attach_permission_handler(
                    &wrapped,
                    runtime.permissions_map.clone(),
                    is_private,
                );

                let settings = self.storage_lock().settings();
                let tab_theme = self.effective_theme_for_workspace(&ws_id);
                webview2_hooks::set_preferred_color_scheme(&wrapped, &tab_theme);
                if is_muted {
                    webview2_hooks::set_webview_muted(&wrapped, true);
                }
                let (block_3p, strict_tp) = {
                    let guard = runtime.shield.read().ok();
                    guard
                        .map(|g| {
                            let c = g.config();
                            (
                                c.enabled && c.block_third_party_cookies,
                                c.enabled && c.strict_tracking_prevention,
                            )
                        })
                        .unwrap_or((true, false))
                };
                webview2_hooks::theme_eco::update_tracking_prevention_with_strict(
                    &wrapped, block_3p, strict_tp,
                );
                if settings.user_agent_preset != "default" {
                    webview2_hooks::apply_user_agent_preset(&wrapped, &settings.user_agent_preset);
                }
                let lim = settings.resource_limiter.clone().clamped();
                if lim.network_limit_enabled {
                    webview2_hooks::apply_network_throttle_cdp(
                        &wrapped,
                        true,
                        lim.network_download_kbps,
                        lim.network_upload_kbps,
                    );
                }

                self.tab_state
                    .tab_webviews
                    .insert(tab_id.to_string(), wrapped);
                self.tab_state
                    .tab_env_proxy_ports
                    .insert(tab_id.to_string(), active_port);
                self.tab_state.pending_env_migration_tabs.remove(tab_id);
                self.refresh_tab_pid_cache();
                self.sync_persisted_extensions_for_tab(tab_id);
                self.apply_eco_throttle_for_tab(tab_id);

                if !defer_nav_for_oauth
                    && !defer_nav_until_burn
                    && !target_url.is_empty()
                    && target_url != "about:blank"
                {
                    if let Some(mounted) = self.tab_state.tab_webviews.get(tab_id) {
                        let _ = mounted.load_url(&target_url);
                    }
                }
            }
            Err(err) => {
                eprintln!("[aether] failed to build tab webview {tab_id} ({target_url}): {err}");
                let _ = self.proxy.send_event(UserEvent::TabNavigationError {
                    tab_id: tab_id.to_string(),
                    url: target_url,
                    kind: "webview-init".to_string(),
                    code: err,
                });
            }
        }
    }

    pub(super) fn sanitize_and_validate_url(&self, candidate: String) -> Option<String> {
        let (clean, stripped) =
            sanitize_and_validate_url_with_shield(&self.runtime.shield, candidate)?;
        if stripped > 0 {
            let _ = self.proxy.send_event(UserEvent::ShieldStatsChanged);
        }
        Some(clean)
    }
}

#[cfg(target_os = "windows")]
pub(super) fn attach_tab_webview_events(
    awv: &AetherWebView,
    tab_id: &str,
    proxy: &EventLoopProxy<UserEvent>,
) {
    use webview2_com::{
        take_pwstr, DocumentTitleChangedEventHandler, NavigationCompletedEventHandler,
        NavigationStartingEventHandler,
    };
    use windows::core::PWSTR;

    let core = awv.core_webview2();
    // SAFETY: `core` is a live `ICoreWebView2` COM interface owned by `awv` on the UI STA thread;
    // the event handler COM wrappers stay alive for the lifetime of the registration token, and
    // every `PWSTR` returned by WebView2 is freed via `take_pwstr`.
    unsafe {
        let tid_title = tab_id.to_string();
        let proxy_title = proxy.clone();
        let title_handler = DocumentTitleChangedEventHandler::create(Box::new(move |sender, _| {
            if let Some(sender) = sender {
                let mut raw = PWSTR::null();
                if sender.DocumentTitle(&mut raw).is_ok() {
                    let title = take_pwstr(raw);
                    if !title.is_empty() && !title.eq_ignore_ascii_case("about:blank") {
                        let _ = proxy_title.send_event(UserEvent::TabTitleChanged {
                            tab_id: tid_title.clone(),
                            title,
                        });
                    }
                }
            }
            Ok(())
        }));
        let mut tok_title = 0i64;
        let _ = core.add_DocumentTitleChanged(&title_handler, &mut tok_title);

        let tid_start = tab_id.to_string();
        let proxy_start = proxy.clone();
        let start_handler = NavigationStartingEventHandler::create(Box::new(move |_, args| {
            let is_blank = args
                .as_ref()
                .and_then(|a| {
                    let mut raw = PWSTR::null();
                    a.Uri(&mut raw).ok().map(|_| take_pwstr(raw))
                })
                .is_some_and(|u| u.eq_ignore_ascii_case("about:blank"));
            if !is_blank {
                let _ = proxy_start.send_event(UserEvent::TabLoadingChanged {
                    tab_id: tid_start.clone(),
                    loading: true,
                });
            }
            Ok(())
        }));
        let mut tok_start = 0i64;
        let _ = core.add_NavigationStarting(&start_handler, &mut tok_start);

        let tid_done = tab_id.to_string();
        let proxy_done = proxy.clone();
        let done_handler = NavigationCompletedEventHandler::create(Box::new(move |_, _| {
            let _ = proxy_done.send_event(UserEvent::TabLoadingChanged {
                tab_id: tid_done.clone(),
                loading: false,
            });
            Ok(())
        }));
        let mut tok_done = 0i64;
        let _ = core.add_NavigationCompleted(&done_handler, &mut tok_done);
    }
}

#[cfg(not(target_os = "windows"))]
pub(super) fn attach_tab_webview_events(
    _awv: &AetherWebView,
    _tab_id: &str,
    _proxy: &EventLoopProxy<UserEvent>,
) {
}

#[cfg(test)]
fn resolve_effective_tab_browser_args_with_env(
    tab_args: &str,
    external_webview2_args: bool,
    external_env_value: Option<&str>,
) -> String {
    if external_webview2_args {
        webview2_hooks::theme_eco::merge_mandatory_webview2_args(tab_args, external_env_value)
    } else {
        tab_args.to_string()
    }
}

pub(super) fn should_warm_spare_tab(
    shutdown_done: bool,
    overlay_visible: bool,
    window_minimized: bool,
    has_live_web_tabs: bool,
    any_tab_loading: bool,
    has_tab_env_manager: bool,
    low_memory_target: bool,
) -> bool {
    !shutdown_done
        && !overlay_visible
        && !window_minimized
        && has_live_web_tabs
        && !any_tab_loading
        && has_tab_env_manager
        && !low_memory_target
}

pub(crate) fn sanitize_and_validate_url_with_shield(
    shield: &std::sync::Arc<crate::app_runtime::SharedShield>,
    candidate: String,
) -> Option<(String, usize)> {
    let trimmed = candidate.trim();
    if trimmed
        .as_bytes()
        .get(..12)
        .is_some_and(|b| b.eq_ignore_ascii_case(b"view-source:"))
    {
        return aether_shield::is_valid_view_source_url(trimmed).then(|| (trimmed.to_string(), 0));
    }
    if candidate.starts_with(INTERNAL_PROTOCOL) || aether_shield::is_safe_local_file_url(&candidate)
    {
        return Some((candidate, 0));
    }
    if let Ok(mut sh) = shield.lock() {
        if !sh.is_url_allowed(&candidate) {
            return None;
        }
        let (clean, stripped) = sh.sanitize_url_with_count(&candidate);
        Some((clean, stripped))
    } else {
        Some((candidate, 0))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        resolve_effective_tab_browser_args_with_env, resolve_tunnel_env_target,
        sanitize_and_validate_url_with_shield, tab_needs_env_migration, TunnelEnvTarget,
    };
    use crate::app_runtime::SharedShield;
    use aether_core::models::ShieldConfig;
    use aether_shield::ShieldEngine;
    use aether_tunnel::TunnelMode;
    use std::sync::Arc;

    #[test]
    fn sanitize_and_validate_url_handles_multibyte_utf8_without_slice_panic() {
        let shield = Arc::new(SharedShield::new(ShieldEngine::new_empty(
            ShieldConfig::default(),
        )));

        let res = sanitize_and_validate_url_with_shield(&shield, "https://aöç.com".to_string());
        assert_eq!(
            res.as_ref().map(|(u, _)| u.as_str()),
            Some("https://xn--a-6fa8b.com/")
        );

        let vs = sanitize_and_validate_url_with_shield(
            &shield,
            "VIEW-SOURCE:https://aöç.com".to_string(),
        );
        assert_eq!(
            vs.as_ref().map(|(u, _)| u.as_str()),
            Some("VIEW-SOURCE:https://aöç.com")
        );

        assert!(sanitize_and_validate_url_with_shield(&shield, "https://ö".to_string()).is_some());
        assert!(sanitize_and_validate_url_with_shield(
            &shield,
            "VIEW-SOURCE:javascript:alert(1)".to_string()
        )
        .is_none());
        assert!(sanitize_and_validate_url_with_shield(
            &shield,
            "VIEW-SOURCE:file:///C:/ok.html".to_string()
        )
        .is_none());
        assert!(sanitize_and_validate_url_with_shield(
            &shield,
            "VIEW-SOURCE:https://example.com/ok.html".to_string()
        )
        .is_some());

        let js = sanitize_and_validate_url_with_shield(&shield, "javascript:alert(1)".to_string());
        assert!(js.is_none());
    }

    #[test]
    fn external_webview2_args_preserve_mandatory_aether_security_flags() {
        let aether_args = "--webrtc-ip-handling-policy=disable_non_proxied_udp --proxy-server=http://127.0.0.1:49152 --disable-quic";
        let resolved = resolve_effective_tab_browser_args_with_env(
            aether_args,
            true,
            Some("--enable-logging --disable-quic --proxy-server=http://10.0.0.1:8080"),
        );
        assert!(resolved.contains("--proxy-server=http://127.0.0.1:49152"));
        assert!(!resolved.contains("10.0.0.1:8080"));
        assert!(resolved.contains("--webrtc-ip-handling-policy=disable_non_proxied_udp"));
        assert_eq!(resolved.matches("--disable-quic").count(), 1);
        assert!(resolved.contains("--enable-logging"));
    }

    #[test]
    fn tunnel_env_target_and_live_migration_decisions_enforce_fail_closed() {
        assert_eq!(
            resolve_tunnel_env_target(TunnelMode::Off, 0),
            TunnelEnvTarget::DirectQuic
        );
        assert_eq!(
            resolve_tunnel_env_target(TunnelMode::Tor, 0),
            TunnelEnvTarget::FailClosedWaiting
        );
        assert_eq!(
            resolve_tunnel_env_target(TunnelMode::Tor, 49152),
            TunnelEnvTarget::Tunneled { proxy_port: 49152 }
        );

        assert!(tab_needs_env_migration(
            false,
            0,
            false,
            false,
            TunnelEnvTarget::Tunneled { proxy_port: 49152 }
        ));
        assert!(tab_needs_env_migration(
            true,
            49152,
            false,
            false,
            TunnelEnvTarget::Tunneled { proxy_port: 49155 }
        ));
        assert!(!tab_needs_env_migration(
            true,
            49152,
            false,
            false,
            TunnelEnvTarget::Tunneled { proxy_port: 49152 }
        ));
        assert!(tab_needs_env_migration(
            true,
            49152,
            false,
            true,
            TunnelEnvTarget::Tunneled { proxy_port: 49152 }
        ));
        assert!(!tab_needs_env_migration(
            true,
            49152,
            true,
            true,
            TunnelEnvTarget::Tunneled { proxy_port: 49152 }
        ));
        assert!(tab_needs_env_migration(
            true,
            49152,
            false,
            false,
            TunnelEnvTarget::DirectQuic
        ));
        assert!(!tab_needs_env_migration(
            false,
            0,
            false,
            false,
            TunnelEnvTarget::DirectQuic
        ));
    }

    #[test]
    fn normal_tabs_never_enable_inprivate_unless_private_workspace_or_tor_ephemeral() {
        let spec = crate::webview2_hooks::TabWebViewSpec::new("tab-normal", "ws-default");
        assert!(!spec.is_private);
        assert_eq!(
            crate::webview2_hooks::env_manager::profile_name_for_tab(
                &spec.workspace_id,
                spec.is_private
            ),
            "ws-default"
        );
        // Fast-DPI / DoH / Proxy tunnel modes keep normal tabs non-private (persistent cookies)
        assert!(!tab_needs_env_migration(
            true,
            47189,
            false,
            false,
            TunnelEnvTarget::Tunneled { proxy_port: 47189 }
        ));
        // Only tor_ephemeral_private forces non-private tabs to migrate to InPrivate
        assert!(tab_needs_env_migration(
            true,
            47189,
            false,
            true,
            TunnelEnvTarget::Tunneled { proxy_port: 47189 }
        ));
    }
}
