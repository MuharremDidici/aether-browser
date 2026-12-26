//! Startup tunnel initialization, proxy auth wiring, and persisted workspace lane hydration.

use crate::browser;
use crate::events::UserEvent;
use aether_core::models::BrowserSettings;
use aether_core::storage::StorageManager;
use aether_tunnel::{
    StatusCallback, TunnelConnectionState, TunnelManager, TunnelMode, TunnelRuntimeConfig,
    TunnelStatus, DEFAULT_PREFERRED_PROXY_PORT,
};
use std::path::Path;
use std::sync::{Arc, Mutex};
use tao::event_loop::EventLoopProxy;
use uuid::Uuid;

// Keeps a fail-closed fallback router alive if `TunnelManager` fails startup so CNAME DoH
// hooks never observe a dropped `Weak` and treat persisted non-Direct workspaces as Direct.
static STARTUP_FAIL_CLOSED_ROUTER: Mutex<Option<Arc<aether_tunnel::WorkspaceLaneRouter>>> =
    Mutex::new(None);

pub(super) struct TunnelBootstrap {
    pub tunnel: Option<Arc<TunnelManager>>,
    pub startup_error: Option<String>,
    pub proxy_auth_realm: String,
    pub proxy_auth_password: String,
    pub proxy_port: u16,
}

fn fail_closed_reason_for_persisted_lane(
    route_mode: &str,
    tunnel: &TunnelManager,
    workspace_id: &str,
    custom_proxy_url: &str,
) -> Option<String> {
    let trimmed = route_mode.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("direct")
        || trimmed.eq_ignore_ascii_case("off")
    {
        return None;
    }
    let Some(parsed_mode) = aether_tunnel::WorkspaceRouteMode::parse_str(trimmed) else {
        return Some(format!(
            "unrecognized persisted workspace route mode '{trimmed}' (fail-closed)"
        ));
    };
    if parsed_mode == aether_tunnel::WorkspaceRouteMode::Direct {
        return None;
    }
    if parsed_mode == aether_tunnel::WorkspaceRouteMode::WireGuard {
        return Some(aether_tunnel::WIREGUARD_UNIMPLEMENTED_ERR.to_string());
    }
    let mut pol = match aether_tunnel::WorkspaceRoutePolicy::new(workspace_id, parsed_mode) {
        Ok(p) => p,
        Err(err) => return Some(format!("invalid persisted workspace lane policy: {err}")),
    };
    if parsed_mode == aether_tunnel::WorkspaceRouteMode::CustomProxy
        && !custom_proxy_url.trim().is_empty()
    {
        pol.custom_proxy_url = Some(custom_proxy_url.to_string());
    }
    tunnel.set_workspace_lane(pol).err()
}

pub(super) fn start_tunnel_and_hydrate_lanes(
    data_dir: &Path,
    storage_mgr: &StorageManager,
    settings: &BrowserSettings,
    proxy: &EventLoopProxy<UserEvent>,
) -> TunnelBootstrap {
    let clean_tunnel_cfg = settings.tunnel.clone().sanitized();
    let initial_tunnel_mode = if clean_tunnel_cfg.auto_connect_on_start {
        TunnelMode::parse_str(&clean_tunnel_cfg.mode).unwrap_or(TunnelMode::Off)
    } else {
        TunnelMode::Off
    };
    let runtime_tunnel_cfg = TunnelRuntimeConfig {
        mode: initial_tunnel_mode.as_str().to_string(),
        auto_connect_on_start: clean_tunnel_cfg.auto_connect_on_start,
        dpi_split_sni: clean_tunnel_cfg.dpi_split_sni,
        dpi_chunk_size: clean_tunnel_cfg.dpi_chunk_size,
        block_lan_in_tor: clean_tunnel_cfg.block_lan_in_tor,
        tor_exit_country: clean_tunnel_cfg.tor_exit_country.clone(),
        tor_bridges: clean_tunnel_cfg.tor_bridges.clone(),
        custom_proxy_url: clean_tunnel_cfg.custom_proxy_url.clone(),
    };
    let tunnel_proxy = proxy.clone();
    let status_cb: StatusCallback = Arc::new(move |status| {
        let _ = tunnel_proxy.send_event(UserEvent::TunnelStatusChanged(status));
    });
    let tunnel_start_res = if initial_tunnel_mode == TunnelMode::Off {
        TunnelManager::start_lazy_off_with_preferred_port(
            data_dir,
            runtime_tunnel_cfg,
            settings.shield.doh_provider.clone(),
            settings.shield.doh_custom_url.clone(),
            status_cb,
            Some(DEFAULT_PREFERRED_PROXY_PORT),
        )
    } else {
        TunnelManager::start_with_preferred_port(
            data_dir,
            initial_tunnel_mode,
            runtime_tunnel_cfg,
            settings.shield.doh_provider.clone(),
            settings.shield.doh_custom_url.clone(),
            status_cb,
            Some(DEFAULT_PREFERRED_PROXY_PORT),
        )
    };
    let (tunnel, mut startup_error) = match tunnel_start_res {
        Ok(mgr) => (Some(Arc::new(mgr)), None),
        Err(err) => {
            eprintln!("[aether] tunnel startup failed: {err}");
            (None, Some(err))
        }
    };
    let proxy_auth_realm = format!("aether-{}", Uuid::new_v4());
    let proxy_auth_password = aether_core::net::generate_proxy_secret_256();
    if let Some(ref t) = tunnel {
        if let Ok(mut fallback) = STARTUP_FAIL_CLOSED_ROUTER.lock() {
            *fallback = None;
        }
        t.set_doh_enabled(settings.shield.doh_enabled);
        let basic_token = format!("aether:{proxy_auth_password}");
        t.set_proxy_auth_credentials(Some(basic_token), Some(proxy_auth_realm.clone()));
        crate::webview2_hooks::resource_filter::bind_cname_doh_lane_router(Some(Arc::downgrade(
            t.lane_router(),
        )));
        let mut lane_errors = Vec::new();
        for ws in storage_mgr.workspaces() {
            if let Some(reason) = fail_closed_reason_for_persisted_lane(
                &ws.route_mode,
                t,
                &ws.id,
                &clean_tunnel_cfg.custom_proxy_url,
            ) {
                eprintln!(
                    "[aether] fail-closed workspace lane '{}' ({}): {reason}",
                    ws.id, ws.route_mode
                );
                if let Err(bind_err) = t.mark_workspace_fail_closed(&ws.id, reason.clone()) {
                    eprintln!(
                        "[aether] failed binding fail-closed lane for '{}': {bind_err}",
                        ws.id
                    );
                }
                lane_errors.push(format!("workspace '{}': {reason}", ws.id));
            }
        }
        if !lane_errors.is_empty() {
            let combined = format!(
                "One or more persisted workspace lanes failed hydration and were locked fail-closed: {}",
                lane_errors.join("; ")
            );
            let mut status = t.status();
            status.state = TunnelConnectionState::Error;
            status.last_error = Some(combined.clone());
            let _ = proxy.send_event(UserEvent::TunnelStatusChanged(status));
            startup_error = Some(combined);
        }
    } else {
        let fallback_router = Arc::new(aether_tunnel::WorkspaceLaneRouter::new());
        let mut blocked_ids = Vec::new();
        let base_err = startup_error
            .clone()
            .unwrap_or_else(|| "Tunnel manager failed to start".to_string());
        for ws in storage_mgr.workspaces() {
            let trimmed = ws.route_mode.trim();
            if trimmed.is_empty()
                || trimmed.eq_ignore_ascii_case("direct")
                || trimmed.eq_ignore_ascii_case("off")
            {
                continue;
            }
            if let Err(bind_err) = fallback_router.bind_blocked_workspace(&ws.id, base_err.clone())
            {
                eprintln!(
                    "[aether] failed recording startup fail-closed lane for '{}': {bind_err}",
                    ws.id
                );
            } else {
                blocked_ids.push(ws.id.clone());
            }
        }
        if !blocked_ids.is_empty() {
            let combined = format!(
                "{base_err}; fail-closed blocked non-direct workspaces: {}",
                blocked_ids.join(", ")
            );
            eprintln!("[aether] {combined}");
            startup_error = Some(combined);
            let weak = Arc::downgrade(&fallback_router);
            if let Ok(mut slot) = STARTUP_FAIL_CLOSED_ROUTER.lock() {
                *slot = Some(fallback_router);
            }
            crate::webview2_hooks::resource_filter::bind_cname_doh_lane_router(Some(weak));
        } else {
            crate::webview2_hooks::resource_filter::bind_cname_doh_lane_router(None);
        }
        if let Some(ref err_msg) = startup_error {
            let _ = proxy.send_event(UserEvent::TunnelStatusChanged(TunnelStatus {
                mode: initial_tunnel_mode,
                state: TunnelConnectionState::Error,
                proxy_port: 0,
                tor_bootstrap_percent: 0,
                tor_status_text: format!("Tunnel error: {err_msg}"),
                active_connections: 0,
                bytes_proxied: 0,
                doh_provider: settings.shield.doh_provider.clone(),
                last_error: Some(err_msg.clone()),
                doh_enabled: settings.shield.doh_enabled,
                doh_custom_url: settings.shield.doh_custom_url.clone(),
                doh_queries_total: 0,
                doh_cache_hits: 0,
                doh_last_latency_ms: None,
                blocked_leaks: 0,
                tor_circuit_generation: 0,
                tor_engine: String::new(),
                dpi_active: false,
                tor_exit_country: clean_tunnel_cfg.tor_exit_country.clone(),
                custom_proxy_display: String::new(),
            }));
        }
    }
    let proxy_port = tunnel.as_ref().map(|t| t.proxy_port()).unwrap_or(0);
    if proxy_port > 0 {
        browser::write_active_proxy_record(data_dir, std::process::id(), proxy_port);
    }
    TunnelBootstrap {
        tunnel,
        startup_error,
        proxy_auth_realm,
        proxy_auth_password,
        proxy_port,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn fail_closed_lane_hydration_blocks_invalid_custom_proxy_wireguard_and_unknown_modes() {
        let dir = std::env::temp_dir().join(format!("aether-lane-hydr-{}", Uuid::new_v4()));
        let mgr = TunnelManager::start_lazy_off(
            &dir,
            TunnelRuntimeConfig::default(),
            "cloudflare",
            "",
            Arc::new(|_| {}),
        )
        .unwrap();

        let err_proxy = fail_closed_reason_for_persisted_lane("custom-proxy", &mgr, "ws-p", "")
            .expect("custom-proxy without URL must fail closed");
        mgr.mark_workspace_fail_closed("ws-p", err_proxy).unwrap();
        assert!(mgr.workspace_fail_closed_reason("ws-p").is_some());
        assert!(!mgr.resolve_workspace_route("ws-p").allows_direct_fallback());

        let err_wg = fail_closed_reason_for_persisted_lane("wire-guard", &mgr, "ws-wg", "")
            .expect("wire-guard must fail closed");
        assert!(err_wg.contains("WireGuard"));
        mgr.mark_workspace_fail_closed("ws-wg", err_wg).unwrap();
        assert!(mgr.workspace_fail_closed_reason("ws-wg").is_some());

        let err_unknown = fail_closed_reason_for_persisted_lane("mystery-vpn", &mgr, "ws-u", "")
            .expect("unknown persisted mode must fail closed");
        assert!(err_unknown.contains("unrecognized"));
        mgr.mark_workspace_fail_closed("ws-u", err_unknown).unwrap();
        assert!(mgr.workspace_fail_closed_reason("ws-u").is_some());

        assert!(fail_closed_reason_for_persisted_lane("direct", &mgr, "ws-d", "").is_none());
        mgr.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
