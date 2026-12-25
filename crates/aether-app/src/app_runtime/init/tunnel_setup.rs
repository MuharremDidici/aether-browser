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
use std::sync::Arc;
use tao::event_loop::EventLoopProxy;
use uuid::Uuid;

pub(super) struct TunnelBootstrap {
    pub tunnel: Option<Arc<TunnelManager>>,
    pub startup_error: Option<String>,
    pub proxy_auth_realm: String,
    pub proxy_auth_password: String,
    pub proxy_port: u16,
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
    let (tunnel, startup_error) = match tunnel_start_res {
        Ok(mgr) => (Some(Arc::new(mgr)), None),
        Err(err) => {
            eprintln!("[aether] tunnel startup failed: {err}");
            let _ = proxy.send_event(UserEvent::TunnelStatusChanged(TunnelStatus {
                mode: initial_tunnel_mode,
                state: TunnelConnectionState::Error,
                proxy_port: 0,
                tor_bootstrap_percent: 0,
                tor_status_text: format!("Tunnel error: {err}"),
                active_connections: 0,
                bytes_proxied: 0,
                doh_provider: settings.shield.doh_provider.clone(),
                last_error: Some(err.clone()),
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
            (None, Some(err))
        }
    };
    let proxy_auth_realm = format!("aether-{}", Uuid::new_v4());
    let proxy_auth_password = Uuid::new_v4().to_string();
    if let Some(ref t) = tunnel {
        t.set_doh_enabled(settings.shield.doh_enabled);
        let basic_token = format!("aether:{proxy_auth_password}");
        t.set_proxy_auth_credentials(Some(basic_token), Some(proxy_auth_realm.clone()));
        crate::webview2_hooks::resource_filter::bind_cname_doh_lane_router(Some(Arc::downgrade(
            t.lane_router(),
        )));
        for ws in storage_mgr.workspaces() {
            let Some(route_mode) = aether_tunnel::WorkspaceRouteMode::parse_str(&ws.route_mode)
            else {
                continue;
            };
            if matches!(
                route_mode,
                aether_tunnel::WorkspaceRouteMode::Direct
                    | aether_tunnel::WorkspaceRouteMode::WireGuard
            ) {
                continue;
            }
            if let Ok(mut pol) = aether_tunnel::WorkspaceRoutePolicy::new(&ws.id, route_mode) {
                if route_mode == aether_tunnel::WorkspaceRouteMode::CustomProxy
                    && !clean_tunnel_cfg.custom_proxy_url.trim().is_empty()
                {
                    pol.custom_proxy_url = Some(clean_tunnel_cfg.custom_proxy_url.clone());
                }
                if let Err(err) = t.set_workspace_lane(pol) {
                    eprintln!(
                        "[aether] failed to hydrate workspace lane '{}' ({}): {err}",
                        ws.id, ws.route_mode
                    );
                }
            }
        }
    } else {
        crate::webview2_hooks::resource_filter::bind_cname_doh_lane_router(None);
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
