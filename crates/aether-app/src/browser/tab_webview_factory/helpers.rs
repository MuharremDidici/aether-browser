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
    resolve_tunnel_env_target_with_lanes(mode, false, proxy_port)
}

pub(in crate::browser) fn resolve_tunnel_env_target_with_lanes(
    mode: TunnelMode,
    has_active_workspace_lanes: bool,
    proxy_port: u16,
) -> TunnelEnvTarget {
    if mode == TunnelMode::Off && !has_active_workspace_lanes {
        TunnelEnvTarget::DirectQuic
    } else if proxy_port > 0 {
        TunnelEnvTarget::Tunneled { proxy_port }
    } else {
        TunnelEnvTarget::FailClosedWaiting
    }
}

pub(in crate::browser) fn is_tor_ephemeral_private_for_workspace_policy(
    global_mode: TunnelMode,
    ws_lane_mode: Option<aether_tunnel::WorkspaceRouteMode>,
    tor_ephemeral_private_setting: bool,
) -> bool {
    if !tor_ephemeral_private_setting {
        return false;
    }
    match ws_lane_mode {
        Some(aether_tunnel::WorkspaceRouteMode::Tor) => true,
        Some(aether_tunnel::WorkspaceRouteMode::Direct) | None => global_mode == TunnelMode::Tor,
        Some(_) => false,
    }
}

pub(in crate::browser) fn should_mark_tunnel_retry_tab_loading(
    is_visible: bool,
    is_mounted: bool,
) -> bool {
    is_visible && is_mounted
}

pub(in crate::browser) fn tab_needs_env_migration(
    current_is_tunneled: bool,
    current_proxy_port: u16,
    current_is_private: bool,
    tab_is_private: bool,
    force_private: bool,
    target: TunnelEnvTarget,
) -> bool {
    if target == TunnelEnvTarget::FailClosedWaiting {
        return false;
    }
    let desired_private = tab_is_private || force_private;
    if current_is_private != desired_private {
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

pub(in crate::browser) fn extract_tunnel_connecting_retry_url(tab_url: &str) -> Option<String> {
    let parsed = url::Url::parse(tab_url.trim()).ok()?;
    if !parsed.scheme().eq_ignore_ascii_case("aether")
        || !parsed
            .host_str()
            .is_some_and(|h| h.eq_ignore_ascii_case("error"))
    {
        return None;
    }
    let mut kind = None;
    let mut target = None;
    for (k, v) in parsed.query_pairs() {
        if k == "kind" {
            kind = Some(v.into_owned());
        } else if k == "url" {
            target = Some(v.into_owned());
        }
    }
    if kind.as_deref() != Some("tunnel-connecting") {
        return None;
    }
    let target_url = target?.trim().to_string();
    if target_url.is_empty()
        || target_url == "about:blank"
        || target_url.starts_with(INTERNAL_PROTOCOL)
    {
        return None;
    }
    let target_parsed = url::Url::parse(&target_url).ok()?;
    if !matches!(target_parsed.scheme(), "http" | "https") {
        return None;
    }
    Some(target_url)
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
        // Fail closed when the Shield mutex is poisoned.
        None
    }
}

#[cfg(test)]
mod v3_helpers_tests {
    use super::*;
    use aether_tunnel::WorkspaceRouteMode;

    #[test]
    fn resolve_tunnel_env_target_with_lanes_routes_tunneled_when_any_workspace_lane_is_active() {
        assert_eq!(
            resolve_tunnel_env_target_with_lanes(TunnelMode::Off, false, 0),
            TunnelEnvTarget::DirectQuic
        );
        assert_eq!(
            resolve_tunnel_env_target_with_lanes(TunnelMode::Off, true, 47189),
            TunnelEnvTarget::Tunneled { proxy_port: 47189 }
        );
        assert_eq!(
            resolve_tunnel_env_target_with_lanes(TunnelMode::Off, true, 0),
            TunnelEnvTarget::FailClosedWaiting
        );
        assert_eq!(
            resolve_tunnel_env_target_with_lanes(TunnelMode::Doh, false, 47189),
            TunnelEnvTarget::Tunneled { proxy_port: 47189 }
        );
    }

    #[test]
    fn tor_ephemeral_private_is_scoped_per_workspace_lane() {
        // Global Off + Tor workspace lane -> only Tor workspace is ephemeral private.
        assert!(is_tor_ephemeral_private_for_workspace_policy(
            TunnelMode::Off,
            Some(WorkspaceRouteMode::Tor),
            true
        ));
        assert!(!is_tor_ephemeral_private_for_workspace_policy(
            TunnelMode::Off,
            Some(WorkspaceRouteMode::Direct),
            true
        ));
        assert!(!is_tor_ephemeral_private_for_workspace_policy(
            TunnelMode::Off,
            None,
            true
        ));
        assert!(!is_tor_ephemeral_private_for_workspace_policy(
            TunnelMode::Off,
            Some(WorkspaceRouteMode::CustomProxy),
            true
        ));
        // Respects tor_ephemeral_private_setting = false.
        assert!(!is_tor_ephemeral_private_for_workspace_policy(
            TunnelMode::Off,
            Some(WorkspaceRouteMode::Tor),
            false
        ));
        // Global Tor applies to Direct/unbound workspaces, while explicit non-Tor workspace lanes override.
        assert!(is_tor_ephemeral_private_for_workspace_policy(
            TunnelMode::Tor,
            None,
            true
        ));
        assert!(is_tor_ephemeral_private_for_workspace_policy(
            TunnelMode::Tor,
            Some(WorkspaceRouteMode::Direct),
            true
        ));
        assert!(!is_tor_ephemeral_private_for_workspace_policy(
            TunnelMode::Tor,
            Some(WorkspaceRouteMode::CustomProxy),
            true
        ));
    }

    #[test]
    fn tunnel_retry_tab_loading_flag_requires_visible_and_mounted() {
        assert!(should_mark_tunnel_retry_tab_loading(true, true));
        assert!(!should_mark_tunnel_retry_tab_loading(false, true));
        assert!(!should_mark_tunnel_retry_tab_loading(true, false));
        assert!(!should_mark_tunnel_retry_tab_loading(false, false));
    }

    #[test]
    fn sanitize_and_validate_url_fails_closed_on_poisoned_shield_mutex() {
        let shield = std::sync::Arc::new(crate::app_runtime::SharedShield::new(
            aether_shield::ShieldEngine::new(aether_core::models::ShieldConfig::default()),
        ));
        let poisoned = std::sync::Arc::clone(&shield);
        let _ = std::thread::spawn(move || {
            let _guard = poisoned.lock().unwrap();
            panic!("poison shield mutex");
        })
        .join();
        assert!(
            sanitize_and_validate_url_with_shield(&shield, "https://example.com/".into()).is_none()
        );
    }
}
