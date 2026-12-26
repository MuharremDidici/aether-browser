//! Docked right SidebarAppWebView (`AetherWebView` on profile `"sidebar"` -> `"ws-sidebar"`),
//! right-inset layout coordination, fullscreen auto-hide, and `sidebar:*` IPC handlers.

use super::tab_webview_factory::{tab_needs_env_migration, window_raw_hwnd, TunnelEnvTarget};
use super::BrowserEngine;
use crate::webview2_hooks::{self, TabWebViewSpec};
use aether_core::layout::Rect;
use aether_core::models::ChromeLayoutInsets;
use aether_tunnel::TunnelMode;
use serde_json::{json, Value};
use tao::window::Window;

pub(crate) const SIDEBAR_MIN_WIDTH: i32 = 260;
pub(crate) const SIDEBAR_MAX_WIDTH: i32 = 640;
pub(crate) const SIDEBAR_HEADER_HEIGHT: i32 = 44;
pub(crate) const SIDEBAR_RESIZE_HANDLE_WIDTH: i32 = 5;
pub(crate) const SIDEBAR_DEFAULT_RAIL_WIDTH: i32 = 44;
pub(crate) const SIDEBAR_WORKSPACE_ID: &str = "sidebar";

pub(crate) fn clamp_sidebar_width(width: i32) -> i32 {
    width.clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH)
}

pub(crate) fn validate_sidebar_app_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return Err("Invalid sidebar URL".to_string());
    }
    let parsed = url::Url::parse(trimmed).map_err(|_| "Invalid sidebar URL".to_string())?;
    match parsed.scheme() {
        "http" | "https" if parsed.host_str().is_some_and(|h| !h.is_empty()) => {
            Ok(parsed.to_string())
        }
        _ => Err("Sidebar apps only allow http:// or https:// URLs".to_string()),
    }
}

fn resolve_rail_right(base_right: i32, panel_w: i32) -> i32 {
    if base_right > panel_w {
        (base_right - panel_w).min(96)
    } else if base_right > 0 && base_right < SIDEBAR_MIN_WIDTH {
        base_right
    } else {
        SIDEBAR_DEFAULT_RAIL_WIDTH
    }
}

pub(crate) fn compute_effective_insets_and_sidebar_bounds(
    base: ChromeLayoutInsets,
    sidebar_open: bool,
    sidebar_width: i32,
    logical_w: i32,
    logical_h: i32,
) -> (ChromeLayoutInsets, Option<Rect>) {
    if !sidebar_open {
        return (base, None);
    }
    let panel_w = clamp_sidebar_width(sidebar_width);
    let rail_right = resolve_rail_right(base.right, panel_w);
    let max_right = (logical_w - base.left - 180).max(0);

    if let Some(stage) = base
        .sidebar_stage_rect
        .filter(|s| s.width > 0 && s.height > 0)
    {
        let effective_right = base.right.max(rail_right + panel_w).min(max_right);
        let min_x = base.left.max(0);
        let min_y = base.top.max(0);
        let max_x = logical_w.max(min_x + 1);
        let max_y = (logical_h - base.bottom).max(min_y + 1);

        let stage_x = stage.x.clamp(min_x, max_x - 1);
        let stage_y = stage.y.clamp(min_y, max_y - 1);
        let stage_w = stage.width.clamp(1, (max_x - stage_x).max(1));
        let stage_h = stage.height.clamp(1, (max_y - stage_y).max(1));

        let mut effective = base;
        effective.right = effective_right;
        return (
            effective,
            Some(Rect {
                x: stage_x,
                y: stage_y,
                width: stage_w,
                height: stage_h,
            }),
        );
    }

    let effective_right = (rail_right + panel_w).min(max_right);
    let panel_total_w = (effective_right - rail_right).max(1);
    let panel_left = (logical_w - rail_right - panel_total_w).max(base.left);
    let handle_w = SIDEBAR_RESIZE_HANDLE_WIDTH.min((panel_total_w - 1).max(0));
    let sidebar_x = panel_left + handle_w;
    let sidebar_w = (panel_total_w - handle_w).max(1);

    let avail_h = (logical_h - base.top - base.bottom).max(1);
    let header_h = SIDEBAR_HEADER_HEIGHT.min((avail_h - 1).max(0));
    let sidebar_y = base.top + header_h;
    let sidebar_h = (avail_h - header_h).max(1);

    let mut effective = base;
    effective.right = effective_right;
    (
        effective,
        Some(Rect {
            x: sidebar_x,
            y: sidebar_y,
            width: sidebar_w,
            height: sidebar_h,
        }),
    )
}

fn resolve_sidebar_tunnel_env_target(
    global_mode: TunnelMode,
    active_ws_lane: Option<aether_tunnel::WorkspaceRouteMode>,
    sidebar_lane: Option<aether_tunnel::WorkspaceRouteMode>,
    proxy_port: u16,
) -> TunnelEnvTarget {
    let active_requires_tunnel =
        active_ws_lane.is_some_and(|m| m != aether_tunnel::WorkspaceRouteMode::Direct);
    let sidebar_requires_tunnel =
        sidebar_lane.is_some_and(|m| m != aether_tunnel::WorkspaceRouteMode::Direct);
    if global_mode == TunnelMode::Off && !active_requires_tunnel && !sidebar_requires_tunnel {
        TunnelEnvTarget::DirectQuic
    } else if proxy_port > 0 {
        TunnelEnvTarget::Tunneled { proxy_port }
    } else {
        TunnelEnvTarget::FailClosedWaiting
    }
}

fn sidebar_hook_tab_id(window: &Window) -> String {
    format!("sidebar-{}", window_raw_hwnd(window))
}

impl BrowserEngine {
    fn sidebar_tunnel_target(&self) -> (TunnelEnvTarget, u16) {
        let active_ws_id = self.tab_state.active_workspace_id.as_str();
        let active_ws_lane = self
            .tunnel
            .as_ref()
            .and_then(|t| t.get_workspace_lane(active_ws_id))
            .map(|p| p.mode);
        let sidebar_lane = self
            .tunnel
            .as_ref()
            .and_then(|t| t.get_workspace_lane(SIDEBAR_WORKSPACE_ID))
            .map(|p| p.mode);
        let global_mode = self
            .tunnel
            .as_ref()
            .map(|t| t.status().mode)
            .unwrap_or(TunnelMode::Off);
        let (_, proxy_port) = self.current_tunnel_mode_and_port();
        let target = resolve_sidebar_tunnel_env_target(
            global_mode,
            active_ws_lane,
            sidebar_lane,
            proxy_port,
        );
        (target, proxy_port)
    }

    fn preflight_sidebar_access(&self) -> Result<(bool, u16), String> {
        if self.is_sidebar_isolated_for_active_workspace() {
            self.hide_sidebar_webview();
            return Err(
                "Persistent sidebar web apps are disabled in private, strict, or locked workspaces"
                    .to_string(),
            );
        }
        let (target, proxy_port) = self.sidebar_tunnel_target();
        match target {
            TunnelEnvTarget::DirectQuic => Ok((false, 0)),
            TunnelEnvTarget::Tunneled { proxy_port } => Ok((true, proxy_port)),
            TunnelEnvTarget::FailClosedWaiting => {
                let _ = proxy_port;
                Err("Tunnel proxy is not ready yet".to_string())
            }
        }
    }
    fn is_sidebar_isolated_for_active_workspace(&self) -> bool {
        let locked = self.locked_workspace_ids();
        let active_id = self.tab_state.active_workspace_id.as_str();
        if locked.contains(&active_id) {
            return true;
        }
        if self
            .tab_state
            .active_tab_id
            .as_deref()
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .is_some_and(|t| t.is_private)
        {
            return true;
        }
        self.tab_state
            .workspaces
            .iter()
            .find(|w| w.id == active_id)
            .is_some_and(|w| {
                w.is_private || w.strict_isolation || w.locked_by_biometric || w.id == "ws-private"
            })
    }

    pub(super) fn effective_insets_and_sidebar_bounds(
        &self,
        logical_w: i32,
        logical_h: i32,
    ) -> (ChromeLayoutInsets, Option<Rect>) {
        let isolated = self.is_sidebar_isolated_for_active_workspace();
        compute_effective_insets_and_sidebar_bounds(
            self.insets,
            self.sidebar.open && !isolated,
            self.sidebar.panel_width,
            logical_w,
            logical_h,
        )
    }

    pub(super) fn hide_sidebar_webview(&self) {
        if let Some(ref swv) = self.sidebar.webview {
            #[cfg(target_os = "windows")]
            {
                let _ = swv.set_visible(false);
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = swv;
            }
        }
    }

    pub(super) fn close_sidebar_webview_on_shutdown(&mut self) {
        if let Some(swv) = self.sidebar.webview.take() {
            let hook_id = swv.id().to_string();
            webview2_hooks::invalidate_webview_region_cache(&swv);
            webview2_hooks::security_cert::clear_tab_cert_scope(&hook_id);
            webview2_hooks::cleanup_tab_hooks(&hook_id);
            webview2_hooks::close_webview(&swv);
            drop(swv);
        }
        self.sidebar.open = false;
        self.sidebar.proxy_port = 0;
    }

    pub(super) fn reconcile_sidebar_tunnel_env(
        &mut self,
        mode: TunnelMode,
        proxy_port: u16,
        window: &Window,
    ) {
        if self.sidebar.webview.is_none() {
            return;
        }
        let (target, _) = self.sidebar_tunnel_target();
        if target == TunnelEnvTarget::FailClosedWaiting {
            self.close_sidebar_webview_preserving_state();
            return;
        }
        let _ = (mode, proxy_port);
        #[cfg(target_os = "windows")]
        let (cur_tunneled, cur_private) = self
            .sidebar
            .webview
            .as_ref()
            .map(|swv| (swv.is_tunneled(), swv.is_private()))
            .unwrap_or((false, false));
        #[cfg(not(target_os = "windows"))]
        let (cur_tunneled, cur_private) = (false, false);

        let force_private =
            self.is_tor_ephemeral_private_active_for_workspace(SIDEBAR_WORKSPACE_ID);
        if !tab_needs_env_migration(
            cur_tunneled,
            self.sidebar.proxy_port,
            cur_private,
            false,
            force_private,
            target,
        ) {
            return;
        }

        self.close_sidebar_webview_preserving_state();
        if self.sidebar.open {
            if let Some(url) = self.sidebar.app_url.clone() {
                let _ = self.ensure_sidebar_webview(&url, window);
                self.layout_webviews(window);
            }
        }
    }

    fn close_sidebar_webview_preserving_state(&mut self) {
        if let Some(swv) = self.sidebar.webview.take() {
            let hook_id = swv.id().to_string();
            webview2_hooks::invalidate_webview_region_cache(&swv);
            webview2_hooks::security_cert::clear_tab_cert_scope(&hook_id);
            webview2_hooks::cleanup_tab_hooks(&hook_id);
            webview2_hooks::close_webview(&swv);
            drop(swv);
        }
        self.sidebar.proxy_port = 0;
    }

    fn ensure_sidebar_webview(&mut self, url: &str, window: &Window) -> Result<(), String> {
        let (use_tunneled_env, active_port) = self.preflight_sidebar_access()?;

        if let Some(ref swv) = self.sidebar.webview {
            #[cfg(target_os = "windows")]
            swv.load_url(url)?;
            #[cfg(not(target_os = "windows"))]
            let _ = (swv, url);
            return Ok(());
        }

        let hook_id = sidebar_hook_tab_id(window);
        let scale = window.scale_factor();
        let eff_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let size = window.inner_size().to_logical::<i32>(eff_scale);
        let (_, sidebar_rect) = self.effective_insets_and_sidebar_bounds(size.width, size.height);
        let rect = sidebar_rect.unwrap_or(Rect {
            x: (size.width - self.sidebar.panel_width + SIDEBAR_RESIZE_HANDLE_WIDTH).max(0),
            y: self.insets.top + SIDEBAR_HEADER_HEIGHT,
            width: (clamp_sidebar_width(self.sidebar.panel_width) - SIDEBAR_RESIZE_HANDLE_WIDTH)
                .max(1),
            height: (size.height - self.insets.top - SIDEBAR_HEADER_HEIGHT - self.insets.bottom)
                .max(1),
        });

        let is_private = self.is_tor_ephemeral_private_active_for_workspace(SIDEBAR_WORKSPACE_ID);
        let raw_hwnd = window_raw_hwnd(window);

        let mut spec = TabWebViewSpec::new(&hook_id, SIDEBAR_WORKSPACE_ID);
        spec.is_private = is_private;
        spec.use_tunneled_env = use_tunneled_env;
        spec.proxy_port = active_port;
        spec.bounds = (
            (rect.x as f64 * eff_scale).round() as i32,
            (rect.y as f64 * eff_scale).round() as i32,
            ((rect.width as f64 * eff_scale).round() as i32).max(1),
            ((rect.height as f64 * eff_scale).round() as i32).max(1),
        );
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

        webview2_hooks::security_cert::set_tab_cert_scope(
            &hook_id,
            &webview2_hooks::security_cert::cert_scope_for_tab(is_private, "persist:ws-sidebar"),
        );
        webview2_hooks::attach_tab_hooks(
            &created,
            hook_id,
            window.id(),
            SIDEBAR_WORKSPACE_ID.to_string(),
            is_private,
            None,
            None,
            runtime.shield.clone(),
            runtime.boost_css_map.clone(),
            runtime.download_settings.clone(),
            runtime.block_heavy_media.clone(),
            runtime.shortcut_map.clone(),
            runtime.locale_strings.clone(),
            if use_tunneled_env {
                runtime.proxy_auth_credentials_for_workspace(SIDEBAR_WORKSPACE_ID)
            } else {
                None
            },
            active_port,
            self.proxy.clone(),
        );
        webview2_hooks::attach_permission_handler(
            &created,
            runtime.permissions_map.clone(),
            is_private,
        );
        let active_theme = self.effective_theme_for_workspace(&self.tab_state.active_workspace_id);
        webview2_hooks::set_preferred_color_scheme(&created, &active_theme);

        #[cfg(target_os = "windows")]
        created.load_url(url)?;

        crate::window_subclass::subclass_tab_webview_child(&created, window);
        self.sidebar.webview = Some(created);
        self.sidebar.proxy_port = active_port;
        Ok(())
    }

    pub(super) fn sidebar_state_payload(&self) -> Value {
        json!({
            "open": self.sidebar.open,
            "appId": self.sidebar.app_id,
            "url": self.sidebar.app_url,
            "width": self.sidebar.panel_width,
        })
    }

    pub(super) fn handle_ipc_sidebar(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "sidebar:get-state" => Ok(self.sidebar_state_payload()),
            "sidebar:open-app" => {
                let first = args.first();
                let app_id = first
                    .and_then(|v| v.get("appId").or_else(|| v.get("app_id")))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.len() <= 64)
                    .map(String::from);
                let Some(app_id) = app_id else {
                    return Some(Err("Invalid or missing sidebar appId".to_string()));
                };
                let raw_url = first
                    .and_then(|v| v.get("url"))
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let validated_url = match validate_sidebar_app_url(raw_url) {
                    Ok(u) => u,
                    Err(err) => return Some(Err(err)),
                };
                let Some(clean_url) = self.sanitize_and_validate_url(validated_url) else {
                    return Some(Err("Sidebar URL blocked by Aether Shield".to_string()));
                };
                // Check isolation and active-workspace tunnel lane readiness BEFORE mutating state.
                if let Err(err) = self.preflight_sidebar_access() {
                    return Some(Err(err));
                }
                if let Err(err) = self.ensure_sidebar_webview(&clean_url, window) {
                    self.sidebar.open = false;
                    self.layout_webviews(window);
                    return Some(Err(err));
                }
                if let Some(w) = first.and_then(|v| v.get("width")).and_then(|v| v.as_i64()) {
                    self.sidebar.panel_width = clamp_sidebar_width(w as i32);
                }
                self.sidebar.open = true;
                self.sidebar.app_id = Some(app_id);
                self.sidebar.app_url = Some(clean_url);
                self.layout_webviews(window);
                let payload = self.sidebar_state_payload();
                self.emit("event:sidebar-updated", payload.clone());
                Ok(payload)
            }
            "sidebar:close-app" => {
                self.sidebar.open = false;
                self.hide_sidebar_webview();
                self.layout_webviews(window);
                let payload = self.sidebar_state_payload();
                self.emit("event:sidebar-updated", payload.clone());
                Ok(payload)
            }
            "sidebar:resize" => {
                let requested = args
                    .first()
                    .and_then(|v| {
                        v.as_i64()
                            .or_else(|| v.get("width").and_then(|w| w.as_i64()))
                    })
                    .ok_or_else(|| "Missing sidebar width".to_string());
                match requested {
                    Ok(w) => {
                        self.sidebar.panel_width = clamp_sidebar_width(w as i32);
                        if self.sidebar.open {
                            self.layout_webviews(window);
                        }
                        let payload = self.sidebar_state_payload();
                        self.emit("event:sidebar-updated", payload.clone());
                        Ok(payload)
                    }
                    Err(err) => Err(err),
                }
            }
            "sidebar:navigate" => {
                let raw_url = args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("url").and_then(|u| u.as_str())))
                    .unwrap_or_default();
                let validated_url = match validate_sidebar_app_url(raw_url) {
                    Ok(u) => u,
                    Err(err) => return Some(Err(err)),
                };
                let Some(clean_url) = self.sanitize_and_validate_url(validated_url) else {
                    return Some(Err("Sidebar URL blocked by Aether Shield".to_string()));
                };
                if let Err(err) = self.preflight_sidebar_access() {
                    return Some(Err(err));
                }
                if let Err(err) = self.ensure_sidebar_webview(&clean_url, window) {
                    return Some(Err(err));
                }
                self.sidebar.app_url = Some(clean_url);
                if self.sidebar.open {
                    self.layout_webviews(window);
                }
                let payload = self.sidebar_state_payload();
                self.emit("event:sidebar-updated", payload.clone());
                Ok(payload)
            }
            _ => return None,
        };
        Some(res)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        clamp_sidebar_width, compute_effective_insets_and_sidebar_bounds,
        resolve_sidebar_tunnel_env_target, validate_sidebar_app_url, TunnelEnvTarget,
        SIDEBAR_DEFAULT_RAIL_WIDTH, SIDEBAR_HEADER_HEIGHT, SIDEBAR_MAX_WIDTH, SIDEBAR_MIN_WIDTH,
        SIDEBAR_RESIZE_HANDLE_WIDTH,
    };
    use aether_core::layout::compute_single_bounds;
    use aether_core::models::{ChromeLayoutInsets, SidebarStageRect};
    use aether_tunnel::{TunnelMode, WorkspaceRouteMode};

    #[test]
    fn sidebar_width_clamping_enforces_260_to_640() {
        assert_eq!(clamp_sidebar_width(0), SIDEBAR_MIN_WIDTH);
        assert_eq!(clamp_sidebar_width(259), 260);
        assert_eq!(clamp_sidebar_width(360), 360);
        assert_eq!(clamp_sidebar_width(641), 640);
        assert_eq!(clamp_sidebar_width(9999), SIDEBAR_MAX_WIDTH);
    }

    #[test]
    fn sidebar_url_validation_allows_only_http_and_https() {
        assert!(validate_sidebar_app_url("https://chatgpt.com/").is_ok());
        assert!(validate_sidebar_app_url("http://localhost:3000/panel").is_ok());
        assert!(validate_sidebar_app_url("javascript:alert(1)").is_err());
        assert!(validate_sidebar_app_url("file:///C:/Windows/System32/calc.exe").is_err());
        assert!(validate_sidebar_app_url("aether://settings").is_err());
        assert!(validate_sidebar_app_url("https://").is_err());
        assert!(validate_sidebar_app_url("").is_err());
    }

    #[test]
    fn docked_sidebar_inset_coordinates_preserve_header_rail_and_resize_handle() {
        let base = ChromeLayoutInsets {
            top: 40,
            left: 60,
            right: 48,
            bottom: 24,
            sidebar_stage_rect: None,
            glance_stage_rect: None,
        };
        let (eff_closed, rect_closed) =
            compute_effective_insets_and_sidebar_bounds(base, false, 360, 1280, 800);
        assert_eq!(eff_closed.right, 48);
        assert!(rect_closed.is_none());

        let (eff_open, rect_open) =
            compute_effective_insets_and_sidebar_bounds(base, true, 360, 1280, 800);
        let rect = rect_open.expect("open sidebar rect");
        assert_eq!(eff_open.right, 408);
        assert_eq!(rect.x, 872 + SIDEBAR_RESIZE_HANDLE_WIDTH);
        assert_eq!(rect.y, 40 + SIDEBAR_HEADER_HEIGHT);
        assert_eq!(rect.width, 360 - SIDEBAR_RESIZE_HANDLE_WIDTH);
        assert_eq!(rect.height, 736 - SIDEBAR_HEADER_HEIGHT);

        let content = compute_single_bounds(1280, 800, eff_open);
        assert_eq!(
            content.x + content.width + SIDEBAR_RESIZE_HANDLE_WIDTH,
            rect.x
        );
        assert_eq!(1280 - (rect.x + rect.width), 48);
    }

    #[test]
    fn docked_sidebar_preserves_right_rail_when_base_right_already_includes_panel() {
        let base = ChromeLayoutInsets {
            top: 40,
            left: 0,
            right: 404, // 360px docked panel + 44px right rail
            bottom: 0,
            sidebar_stage_rect: None,
            glance_stage_rect: None,
        };
        let (eff_open, rect_open) =
            compute_effective_insets_and_sidebar_bounds(base, true, 360, 1280, 800);
        let rect = rect_open.expect("open sidebar rect");
        assert_eq!(eff_open.right, 404);
        assert_eq!(rect.x, 876 + SIDEBAR_RESIZE_HANDLE_WIDTH);
        assert_eq!(rect.y, 40 + SIDEBAR_HEADER_HEIGHT);
        assert_eq!(rect.width, 360 - SIDEBAR_RESIZE_HANDLE_WIDTH);
        assert_eq!(rect.height, 760 - SIDEBAR_HEADER_HEIGHT);
        // Right utility rail (44px) stays completely uncovered
        assert_eq!(1280 - (rect.x + rect.width), SIDEBAR_DEFAULT_RAIL_WIDTH);

        // Even when base.right is 0, default 44px rail is reserved
        let zero_right = ChromeLayoutInsets { right: 0, ..base };
        let (eff_zero, rect_zero) =
            compute_effective_insets_and_sidebar_bounds(zero_right, true, 360, 1280, 800);
        let rz = rect_zero.expect("open sidebar rect");
        assert_eq!(eff_zero.right, 360 + SIDEBAR_DEFAULT_RAIL_WIDTH);
        assert_eq!(1280 - (rz.x + rz.width), SIDEBAR_DEFAULT_RAIL_WIDTH);
    }

    #[test]
    fn docked_sidebar_uses_exact_clamped_sidebar_stage_rect_when_present() {
        let stage = SidebarStageRect {
            x: 865,
            y: 92,
            width: 355,
            height: 692,
        };
        let base = ChromeLayoutInsets {
            top: 40,
            left: 60,
            right: 420, // 360px panel + 8px gap + 44px rail + 8px outer pad
            bottom: 8,
            sidebar_stage_rect: Some(stage),
            glance_stage_rect: None,
        };
        let (eff_open, rect_open) =
            compute_effective_insets_and_sidebar_bounds(base, true, 360, 1280, 800);
        let rect = rect_open.expect("stage rect");
        assert_eq!(eff_open.right, 420);
        assert_eq!(rect.x, stage.x);
        assert_eq!(rect.y, stage.y);
        assert_eq!(rect.width, stage.width);
        assert_eq!(rect.height, stage.height);

        // Out-of-bounds stage rect is safely clamped inside [base.left..logical_w, base.top..logical_h - base.bottom]
        let oob_base = ChromeLayoutInsets {
            sidebar_stage_rect: Some(SidebarStageRect {
                x: 10,
                y: 10,
                width: 2000,
                height: 2000,
            }),
            ..base
        };
        let (eff_oob, rect_oob) =
            compute_effective_insets_and_sidebar_bounds(oob_base, true, 360, 1280, 800);
        let roob = rect_oob.expect("clamped oob stage rect");
        assert_eq!(eff_oob.right, 420);
        assert_eq!(roob.x, 60);
        assert_eq!(roob.y, 40);
        assert_eq!(roob.width, 1220);
        assert_eq!(roob.height, 752);
    }

    #[test]
    fn sidebar_tunnel_target_consults_active_workspace_and_sidebar_lanes() {
        assert_eq!(
            resolve_sidebar_tunnel_env_target(TunnelMode::Off, None, None, 0),
            TunnelEnvTarget::DirectQuic
        );
        assert_eq!(
            resolve_sidebar_tunnel_env_target(
                TunnelMode::Off,
                Some(WorkspaceRouteMode::Tor),
                None,
                0
            ),
            TunnelEnvTarget::FailClosedWaiting
        );
        assert_eq!(
            resolve_sidebar_tunnel_env_target(
                TunnelMode::Off,
                Some(WorkspaceRouteMode::Tor),
                None,
                47890
            ),
            TunnelEnvTarget::Tunneled { proxy_port: 47890 }
        );
        assert_eq!(
            resolve_sidebar_tunnel_env_target(
                TunnelMode::Off,
                Some(WorkspaceRouteMode::Direct),
                Some(WorkspaceRouteMode::CustomProxy),
                0
            ),
            TunnelEnvTarget::FailClosedWaiting
        );
    }
}
