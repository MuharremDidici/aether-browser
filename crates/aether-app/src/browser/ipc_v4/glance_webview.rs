//! Isolated native WebView2 preview surface for Glance (`glance_stage_rect`).
//!
//! Security invariants:
//! - Never attaches `chrome_webview` IPC or custom `aether-chrome://` scheme handlers.
//! - Permits strictly `http://` and `https://` URLs via `aether_core::net::is_http_or_https_url`.
//! - Uses the parent workspace profile, or ephemeral private mode whenever the parent tab or
//!   workspace is private (or Tor ephemeral private mode is active).
//! - Gracefully degrades to metadata-only Glance state when `glance_stage_rect` is absent or
//!   WebView2 creation fails.

use super::super::tab_webview_factory::{
    resolve_tunnel_env_target, window_raw_hwnd, TunnelEnvTarget,
};
use super::super::BrowserEngine;
use crate::webview2_hooks::{self, TabWebViewSpec};
use aether_core::layout::Rect;
use aether_core::models::ChromeLayoutInsets;
use aether_core::net::is_http_or_https_url;
use tao::window::Window;

pub(crate) fn validate_glance_webview_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 || !is_http_or_https_url(trimmed) {
        return Err("Glance WebView only allows http:// or https:// URLs".to_string());
    }
    let parsed = url::Url::parse(trimmed).map_err(|_| "Invalid Glance URL".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none_or(|h| h.is_empty())
    {
        return Err("Glance WebView requires a valid http:// or https:// host".to_string());
    }
    Ok(parsed.to_string())
}

pub(crate) fn resolve_glance_stage_bounds(
    insets: ChromeLayoutInsets,
    logical_w: i32,
    logical_h: i32,
) -> Option<Rect> {
    let stage = insets.glance_stage_rect?;
    if stage.width <= 0 || stage.height <= 0 || logical_w <= 0 || logical_h <= 0 {
        return None;
    }
    let x = stage.x.clamp(0, (logical_w - 1).max(0));
    let y = stage.y.clamp(0, (logical_h - 1).max(0));
    let width = stage.width.clamp(1, (logical_w - x).max(1));
    let height = stage.height.clamp(1, (logical_h - y).max(1));
    Some(Rect {
        x,
        y,
        width,
        height,
    })
}

fn glance_hook_tab_id(window: &Window) -> String {
    format!("glance-{}", window_raw_hwnd(window))
}

impl BrowserEngine {
    pub(in crate::browser) fn hide_glance_webview(&self) {
        if let Some(ref gwv) = self.glance_webview {
            #[cfg(target_os = "windows")]
            {
                let _ = gwv.set_visible(false);
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = gwv;
            }
        }
    }

    pub(in crate::browser) fn close_glance_webview(&mut self) {
        if let Some(gwv) = self.glance_webview.take() {
            let hook_id = gwv.id().to_string();
            webview2_hooks::invalidate_webview_region_cache(&gwv);
            webview2_hooks::security_cert::clear_tab_cert_scope(&hook_id);
            webview2_hooks::cleanup_tab_hooks(&hook_id);
            webview2_hooks::close_webview(&gwv);
            drop(gwv);
        }
        self.glance_proxy_port = 0;
        self.glance_workspace_id = None;
        self.glance_is_private = false;
    }

    pub(super) fn ensure_glance_webview(
        &mut self,
        raw_url: &str,
        workspace_id: &str,
        is_private: bool,
        window: &Window,
    ) -> Result<(), String> {
        let clean_url = validate_glance_webview_url(raw_url)?;
        let phys_size = window.inner_size();
        let eff_scale = self.effective_chrome_scale(window, phys_size.width);
        let logical_w = (phys_size.width.max(1) as f64 / eff_scale).round() as i32;
        let logical_h = (phys_size.height.max(1) as f64 / eff_scale).round() as i32;
        let Some(rect) = resolve_glance_stage_bounds(self.insets, logical_w, logical_h) else {
            // No valid native stage rect reported yet; keep metadata Glance state cleanly.
            self.hide_glance_webview();
            return Ok(());
        };

        let (tunnel_mode, proxy_port) = self.current_tunnel_mode_and_port();
        let use_tunneled_env = match resolve_tunnel_env_target(tunnel_mode, proxy_port) {
            TunnelEnvTarget::DirectQuic => false,
            TunnelEnvTarget::Tunneled { .. } => true,
            TunnelEnvTarget::FailClosedWaiting => {
                return Err("Tunnel proxy is not ready yet".to_string());
            }
        };
        let active_port = if use_tunneled_env { proxy_port } else { 0 };
        let tor_ephemeral = self.is_tor_ephemeral_private_active_for_workspace(workspace_id);
        let ws_locked = self.locked_workspace_ids().contains(workspace_id);
        let effective_private = is_private || tor_ephemeral || ws_locked;

        let can_reuse = self.glance_webview.as_ref().is_some_and(|_| {
            self.glance_workspace_id.as_deref() == Some(workspace_id)
                && self.glance_is_private == effective_private
                && self.glance_proxy_port == active_port
        });
        if can_reuse {
            if let Some(ref gwv) = self.glance_webview {
                #[cfg(target_os = "windows")]
                gwv.load_url(&clean_url)?;
                #[cfg(not(target_os = "windows"))]
                let _ = (gwv, &clean_url);
            }
            return Ok(());
        }

        self.close_glance_webview();

        let hook_id = glance_hook_tab_id(window);
        let raw_hwnd = window_raw_hwnd(window);
        let mut spec = TabWebViewSpec::new(&hook_id, workspace_id);
        spec.is_private = effective_private;
        spec.use_tunneled_env = use_tunneled_env;
        spec.proxy_port = active_port;
        spec.bounds = super::super::layout_chrome::logical_rect_to_phys_bounds(rect, eff_scale);
        spec.visible = false;
        spec.initial_url = None;

        let runtime = self.runtime.clone();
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
        }?;

        let cert_partition = if effective_private {
            "private:ephemeral".to_string()
        } else {
            self.workspace_partition(workspace_id)
        };
        webview2_hooks::security_cert::set_tab_cert_scope(
            &hook_id,
            &webview2_hooks::security_cert::cert_scope_for_tab(effective_private, &cert_partition),
        );
        webview2_hooks::attach_tab_hooks(
            &created,
            hook_id,
            window.id(),
            workspace_id.to_string(),
            effective_private,
            None,
            None,
            runtime.shield.clone(),
            runtime.boost_css_map.clone(),
            runtime.download_settings.clone(),
            runtime.block_heavy_media.clone(),
            runtime.shortcut_map.clone(),
            runtime.locale_strings.clone(),
            if use_tunneled_env {
                runtime.proxy_auth_credentials_for_workspace(workspace_id)
            } else {
                None
            },
            active_port,
            self.proxy.clone(),
        );
        webview2_hooks::attach_permission_handler(
            &created,
            runtime.permissions_map.clone(),
            effective_private,
        );
        let active_theme = self.effective_theme_for_workspace(workspace_id);
        webview2_hooks::set_preferred_color_scheme(&created, &active_theme);

        #[cfg(target_os = "windows")]
        created.load_url(&clean_url)?;

        crate::window_subclass::subclass_tab_webview_child(&created, window);
        self.glance_webview = Some(created);
        self.glance_proxy_port = active_port;
        self.glance_workspace_id = Some(workspace_id.to_string());
        self.glance_is_private = effective_private;
        Ok(())
    }

    pub(in crate::browser) fn layout_glance_webview(
        &mut self,
        logical_w: i32,
        logical_h: i32,
        eff_scale: f64,
        is_maximized: bool,
    ) {
        if self.glance.is_none() {
            self.hide_glance_webview();
            return;
        }
        let Some(rect) = resolve_glance_stage_bounds(self.insets, logical_w, logical_h) else {
            self.hide_glance_webview();
            return;
        };
        if let Some(ref gwv) = self.glance_webview {
            let (px, py, pw, ph) =
                super::super::layout_chrome::logical_rect_to_phys_bounds(rect, eff_scale);
            let cutouts = super::super::focus_cutouts::effective_cutouts_for_mode(
                false,
                &self.chrome.overlay_cutouts,
            );
            let effective_radius = super::super::focus_cutouts::effective_cutout_corner_radius(
                false,
                is_maximized,
                self.chrome.viewport_corner_radius,
            );
            webview2_hooks::set_tab_webview_bounds_and_cutouts_sync(
                gwv,
                px,
                py,
                pw,
                ph,
                eff_scale,
                cutouts,
                false,
                effective_radius,
            );
            webview2_hooks::cutouts::bring_webview_to_top(gwv);
            #[cfg(target_os = "windows")]
            let _ = gwv.set_visible(true);
        }
    }

    pub(in crate::browser) fn apply_cutouts_to_glance_webview(
        &self,
        logical_w: i32,
        logical_h: i32,
        eff_scale: f64,
        is_maximized: bool,
    ) {
        if self.glance.is_none() {
            return;
        }
        let Some(rect) = resolve_glance_stage_bounds(self.insets, logical_w, logical_h) else {
            return;
        };
        if let Some(ref gwv) = self.glance_webview {
            let cutouts = super::super::focus_cutouts::effective_cutouts_for_mode(
                false,
                &self.chrome.overlay_cutouts,
            );
            let effective_radius = super::super::focus_cutouts::effective_cutout_corner_radius(
                false,
                is_maximized,
                self.chrome.viewport_corner_radius,
            );
            webview2_hooks::apply_webview_cutouts(
                gwv,
                rect.x as f64,
                rect.y as f64,
                rect.width as f64,
                rect.height as f64,
                eff_scale,
                cutouts,
                effective_radius,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{resolve_glance_stage_bounds, validate_glance_webview_url};
    use aether_core::models::{ChromeLayoutInsets, SidebarStageRect};

    #[test]
    fn glance_webview_allows_only_http_and_https_urls() {
        assert!(validate_glance_webview_url("https://example.com/article").is_ok());
        assert!(validate_glance_webview_url("http://localhost:8080/preview").is_ok());
        assert!(validate_glance_webview_url("aether-chrome://localhost/index.html").is_err());
        assert!(validate_glance_webview_url("file:///C:/Windows/win.ini").is_err());
        assert!(validate_glance_webview_url("javascript:alert(1)").is_err());
        assert!(validate_glance_webview_url("data:text/html,<script>alert(1)</script>").is_err());
        assert!(validate_glance_webview_url("https://").is_err());
    }

    #[test]
    fn resolve_glance_stage_bounds_clamps_to_logical_viewport() {
        let missing = ChromeLayoutInsets::default();
        assert!(resolve_glance_stage_bounds(missing, 1280, 720).is_none());

        let oob = ChromeLayoutInsets {
            glance_stage_rect: Some(SidebarStageRect {
                x: -50,
                y: 40,
                width: 2000,
                height: 900,
            }),
            ..ChromeLayoutInsets::default()
        };
        let r = resolve_glance_stage_bounds(oob, 1280, 720).expect("clamped rect");
        assert_eq!(r.x, 0);
        assert_eq!(r.y, 40);
        assert_eq!(r.width, 1280);
        assert_eq!(r.height, 680);

        let zero = ChromeLayoutInsets {
            glance_stage_rect: Some(SidebarStageRect {
                x: 10,
                y: 10,
                width: 0,
                height: 100,
            }),
            ..ChromeLayoutInsets::default()
        };
        assert!(resolve_glance_stage_bounds(zero, 1280, 720).is_none());
    }
}
