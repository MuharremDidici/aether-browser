//! Pure tunnel environment routing, spare-tab warming, HWND, and URL sanitization helpers.

#[cfg(test)]
use crate::webview2_hooks;
use aether_core::models::INTERNAL_PROTOCOL;
use aether_tunnel::TunnelMode;
use tao::window::Window;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::browser) enum TunnelEnvTarget {
    DirectQuic,
    Tunneled { proxy_port: u16 },
    FailClosedWaiting,
}

pub(in crate::browser) fn resolve_tunnel_env_target(
    mode: TunnelMode,
    proxy_port: u16,
) -> TunnelEnvTarget {
    if mode == TunnelMode::Off {
        TunnelEnvTarget::DirectQuic
    } else if proxy_port > 0 {
        TunnelEnvTarget::Tunneled { proxy_port }
    } else {
        TunnelEnvTarget::FailClosedWaiting
    }
}

pub(in crate::browser) fn tab_needs_env_migration(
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

pub(in crate::browser) fn window_raw_hwnd(window: &Window) -> isize {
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

#[cfg(test)]
pub(super) fn resolve_effective_tab_browser_args_with_env(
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

pub(in crate::browser) fn should_warm_spare_tab(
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
