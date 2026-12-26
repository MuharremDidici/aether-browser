//! `BrowserEngine` tab WebView creation, hook attachment, and Shield URL sanitization.

use super::super::forgetful::consume_partition_wipe;
use super::super::{ipc_vault, BrowserEngine};
use super::events::attach_tab_webview_events;
use super::helpers::{
    resolve_tunnel_env_target, sanitize_and_validate_url_with_shield, window_raw_hwnd,
    TunnelEnvTarget,
};
use super::webview::TabWebView;
use crate::events::UserEvent;
use crate::webview2_hooks::{self, TabWebViewSpec};
use aether_core::layout::compute_single_bounds;
use aether_core::models::INTERNAL_PROTOCOL;
use tao::dpi::LogicalSize;
use tao::window::Window;

impl BrowserEngine {
    pub(in crate::browser) fn ensure_tab_webview(
        &mut self,
        tab_id: &str,
        url: &str,
        window: &Window,
    ) {
        self.ensure_tab_webview_inner(tab_id, url, window, false);
    }

    pub(in crate::browser) fn ensure_tab_webview_deferred_for_oauth(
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

        let is_private = tab_private || self.is_tor_ephemeral_private_active_for_workspace(&ws_id);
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
            #[cfg(target_os = "windows")]
            {
                let parent = windows::Win32::Foundation::HWND(raw_hwnd as *mut _);
                webview2_hooks::env_manager::take_or_create_tab_webview_unlocked(
                    &env_mgr, parent, spec,
                )
            }
            #[cfg(not(target_os = "windows"))]
            {
                let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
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
                    if use_tunneled_env {
                        runtime.proxy_auth_credentials_for_workspace(&ws_id)
                    } else {
                        None
                    },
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
                webview2_hooks::update_selection_toolbar_theme(&wrapped, tab_id, &tab_theme);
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
                super::super::tab_health::record_tab_webview_created(tab_id);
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

    pub(in crate::browser) fn sanitize_and_validate_url(
        &self,
        candidate: String,
    ) -> Option<String> {
        let (clean, stripped) =
            sanitize_and_validate_url_with_shield(&self.runtime.shield, candidate)?;
        if stripped > 0 {
            let _ = self.proxy.send_event(UserEvent::ShieldStatsChanged);
        }
        Some(clean)
    }
}
