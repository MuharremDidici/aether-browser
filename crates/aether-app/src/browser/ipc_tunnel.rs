use super::{arg_str, merge_json_object_patch, BrowserEngine, IpcMessage, IpcReply};
use crate::events::UserEvent;
use aether_core::models::TunnelConfig;
use aether_tunnel::{
    validate_supported_route_mode, TunnelConnectionState, TunnelMode, TunnelRuntimeConfig,
    TunnelStatus, WorkspaceRouteMode, WorkspaceRoutePolicy,
};
use serde_json::{json, Value};

use tao::window::Window;

/// Validates and maps a mode string strictly against the allowed tunnel modes.
pub(crate) fn parse_allowed_tunnel_mode(raw: &str) -> Result<TunnelMode, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "off" => Ok(TunnelMode::Off),
        "doh" => Ok(TunnelMode::Doh),
        "fast-dpi" => Ok(TunnelMode::FastDpi),
        "tor" => Ok(TunnelMode::Tor),
        "proxy" => Ok(TunnelMode::Proxy),
        _ => Err(
            "Invalid tunnel mode; expected 'off', 'doh', 'fast-dpi', 'tor', or 'proxy'".to_string(),
        ),
    }
}

/// Extracts and validates the tunnel mode from IPC arguments (`"fast-dpi"` or `{ mode: "fast-dpi" }`).
pub(crate) fn parse_tunnel_mode_arg(args: &[Value]) -> Result<TunnelMode, String> {
    let raw = match args.first() {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Object(map)) => map
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        _ => arg_str(args, 0),
    };
    parse_allowed_tunnel_mode(&raw)
}

/// Converts persisted `aether_core::models::TunnelConfig` into `aether_tunnel::TunnelRuntimeConfig`.
pub(crate) fn to_runtime_config(cfg: &TunnelConfig) -> TunnelRuntimeConfig {
    let clean = cfg.clone().sanitized();
    TunnelRuntimeConfig {
        mode: clean.mode,
        auto_connect_on_start: clean.auto_connect_on_start,
        dpi_split_sni: clean.dpi_split_sni,
        dpi_chunk_size: clean.dpi_chunk_size,
        block_lan_in_tor: clean.block_lan_in_tor,
        tor_exit_country: clean.tor_exit_country,
        tor_bridges: clean.tor_bridges,
        custom_proxy_url: clean.custom_proxy_url,
    }
}

/// Merges a partial JSON patch into `TunnelConfig`, validates mode allow-list, and clamps bounds.
pub(crate) fn parse_tunnel_config_update(
    current: &TunnelConfig,
    patch: Option<&Value>,
) -> Result<(TunnelConfig, bool), String> {
    let mode_in_patch = patch
        .and_then(|v| v.as_object())
        .and_then(|obj| obj.get("mode"))
        .is_some();

    if let Some(mode_val) = patch
        .and_then(|v| v.as_object())
        .and_then(|obj| obj.get("mode"))
    {
        let mode_str = mode_val
            .as_str()
            .ok_or_else(|| "Invalid TunnelConfig.mode: expected string".to_string())?;
        parse_allowed_tunnel_mode(mode_str)?;
    }

    let mut cur = serde_json::to_value(current).unwrap_or_else(|_| json!({}));
    merge_json_object_patch(&mut cur, patch, "TunnelConfig")?;
    let parsed = serde_json::from_value::<TunnelConfig>(cur)
        .map_err(|e| format!("Invalid TunnelConfig payload: {e}"))?;
    Ok((parsed.sanitized(), mode_in_patch))
}

/// Returns `true` when `raw` carries redacted proxy credentials (`***:***`, `***@`, or
/// URL userinfo equal to `"***"`) echoed back from the UI settings payload.
pub(crate) fn custom_proxy_url_has_redacted_credentials(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.contains("***:***") || trimmed.contains("***@") {
        return true;
    }
    url::Url::parse(trimmed)
        .is_ok_and(|parsed| parsed.username() == "***" || parsed.password() == Some("***"))
}

/// Redacts embedded userinfo credentials in a proxy URL to `***:***@` so raw secrets are
/// never returned to the renderer over IPC.
pub(crate) fn redact_proxy_url_credentials(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some(scheme_end) = trimmed.find("://") {
        let prefix = &trimmed[..scheme_end + 3];
        let rest = &trimmed[scheme_end + 3..];
        let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..auth_end];
        let suffix = &rest[auth_end..];
        if let Some(at_idx) = authority.rfind('@') {
            return format!("{prefix}***:***@{}{suffix}", &authority[at_idx + 1..]);
        }
    }
    if let Ok(mut parsed) = url::Url::parse(trimmed) {
        if !parsed.username().is_empty() || parsed.password().is_some() {
            let _ = parsed.set_username("***");
            let _ = parsed.set_password(Some("***"));
            return parsed.to_string();
        }
    }
    trimmed.to_string()
}

pub(crate) fn redact_workspace_lane_json(policy: &WorkspaceRoutePolicy) -> Value {
    let mut redacted = policy.clone();
    redacted.custom_proxy_url = redacted
        .custom_proxy_url
        .as_deref()
        .map(redact_proxy_url_credentials);
    json!(redacted)
}

pub(crate) fn should_reconcile_workspace_lane_change(
    had_active_lanes: bool,
    has_active_lanes: bool,
    prev_mode: Option<WorkspaceRouteMode>,
    next_mode: Option<WorkspaceRouteMode>,
) -> bool {
    had_active_lanes != has_active_lanes || prev_mode != next_mode
}

/// Parses and validates a `tunnel:set-workspace-lane` IPC payload into a `WorkspaceRoutePolicy`,
/// optionally falling back to persisted `settings.tunnel.custom_proxy_url` for `custom-proxy`.
pub(crate) fn parse_workspace_lane_arg_with_fallback(
    args: &[Value],
    fallback_custom_proxy_url: Option<&str>,
) -> Result<WorkspaceRoutePolicy, String> {
    let obj = args
        .first()
        .and_then(|v| v.as_object())
        .ok_or_else(|| "Expected object payload for tunnel:set-workspace-lane".to_string())?;
    let workspace_id = obj
        .get("workspaceId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "workspaceId is required for tunnel:set-workspace-lane".to_string())?;
    let mode_raw = obj
        .get("mode")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "mode is required for tunnel:set-workspace-lane".to_string())?;
    let mode = WorkspaceRouteMode::parse_str(mode_raw).ok_or_else(|| {
        format!(
            "Invalid workspace route mode '{mode_raw}'; expected 'direct', 'doh3-only', 'dpi-ech-bypass', 'tor', or 'custom-proxy'"
        )
    })?;
    let mode = validate_supported_route_mode(mode)?;
    let mut policy = WorkspaceRoutePolicy::new(workspace_id, mode)?;
    if let Some(block_lan) = obj.get("blockLanSsrf").and_then(|v| v.as_bool()) {
        policy.block_lan_ssrf = block_lan;
    }
    if let Some(disable_udp) = obj.get("disableNonProxiedUdp").and_then(|v| v.as_bool()) {
        policy.disable_non_proxied_udp = disable_udp;
    }
    if let Some(fail_closed) = obj.get("failClosed").and_then(|v| v.as_bool()) {
        policy.fail_closed = fail_closed;
    }
    if let Some(custom_proxy) = obj.get("customProxyUrl").and_then(|v| v.as_str()) {
        let trimmed = custom_proxy.trim();
        policy.custom_proxy_url =
            if trimmed.is_empty() || custom_proxy_url_has_redacted_credentials(trimmed) {
                None
            } else {
                Some(trimmed.to_string())
            };
    }
    if mode == WorkspaceRouteMode::CustomProxy && policy.custom_proxy_url.is_none() {
        policy.custom_proxy_url = fallback_custom_proxy_url
            .map(str::trim)
            .filter(|s| !s.is_empty() && !custom_proxy_url_has_redacted_credentials(s))
            .map(String::from);
    }
    if let Some(country) = obj.get("torExitCountry").and_then(|v| v.as_str()) {
        let trimmed = country.trim();
        policy.tor_exit_country = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
    }
    policy.sanitized()
}

/// Parses and validates a `tunnel:set-workspace-lane` IPC payload into a `WorkspaceRoutePolicy`.
#[cfg(test)]
pub(crate) fn parse_workspace_lane_arg(args: &[Value]) -> Result<WorkspaceRoutePolicy, String> {
    parse_workspace_lane_arg_with_fallback(args, None)
}

pub(crate) fn parse_workspace_id_arg(args: &[Value]) -> Result<String, String> {
    let raw = match args.first() {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Object(map)) => map
            .get("workspaceId")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or_default()
            .to_string(),
        _ => arg_str(args, 0).trim().to_string(),
    };
    if raw.is_empty() {
        return Err("workspaceId is required".to_string());
    }
    Ok(raw)
}

pub(crate) fn enrich_tunnel_status_with_config(status: &TunnelStatus, cfg: &TunnelConfig) -> Value {
    let mut val = json!(status);
    if let Some(obj) = val.as_object_mut() {
        obj.insert(
            "onionSupported".to_string(),
            json!(aether_tunnel::is_onion_supported()),
        );
        obj.insert("firstPartyIsolation".to_string(), json!(true));
        obj.insert("torBridges".to_string(), json!(cfg.tor_bridges));
        obj.insert(
            "torEphemeralPrivate".to_string(),
            json!(cfg.tor_ephemeral_private),
        );
        obj.insert(
            "quicDirect".to_string(),
            json!(status.mode == TunnelMode::Off),
        );
    }
    val
}

#[cfg(test)]
pub(crate) fn enrich_tunnel_status_json(status: &TunnelStatus) -> Value {
    enrich_tunnel_status_with_config(status, &TunnelConfig::default())
}

pub(crate) fn enrich_tunnel_config_json(cfg: &TunnelConfig, active_mode: TunnelMode) -> Value {
    let mut val = json!(cfg);
    if let Some(obj) = val.as_object_mut() {
        if let Some(raw_proxy) = obj.get("customProxyUrl").and_then(|v| v.as_str()) {
            let redacted = redact_proxy_url_credentials(raw_proxy);
            obj.insert("customProxyUrl".to_string(), json!(redacted));
        }
        obj.insert(
            "onionSupported".to_string(),
            json!(aether_tunnel::is_onion_supported()),
        );
        obj.insert("firstPartyIsolation".to_string(), json!(true));
        obj.insert(
            "quicDirect".to_string(),
            json!(active_mode == TunnelMode::Off),
        );
    }
    val
}

impl BrowserEngine {
    pub fn on_tunnel_status_changed(&mut self, status: TunnelStatus) {
        let cfg = self.storage_lock().settings_ref().tunnel.clone();
        self.emit(
            "event:tunnel-status-changed",
            enrich_tunnel_status_with_config(&status, &cfg),
        );
    }

    pub(super) fn handle_ipc_tunnel_deferred(&self, msg: &IpcMessage) -> Option<IpcReply> {
        match msg.channel.as_str() {
            "tunnel:test-connection" => {
                let Some(tunnel) = self.tunnel.clone() else {
                    return Some(IpcReply::Immediate(
                        msg.id.clone(),
                        false,
                        json!("Tunnel engine is unavailable"),
                    ));
                };
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                if let Err(err) = std::thread::Builder::new()
                    .name("aether-tunnel-test".into())
                    .spawn(move || {
                        let result = tunnel.test_connection();
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: true,
                            payload: json!(result),
                        });
                    })
                {
                    return Some(IpcReply::Immediate(
                        msg.id.clone(),
                        false,
                        json!(format!("Failed to start tunnel test thread: {err}")),
                    ));
                }
                Some(IpcReply::Deferred)
            }
            _ => None,
        }
    }

    pub(super) fn tunnel_status_payload(&self) -> Value {
        let cfg = self.storage_lock().settings_ref().tunnel.clone();
        if let Some(ref tunnel) = self.tunnel {
            enrich_tunnel_status_with_config(&tunnel.status(), &cfg)
        } else {
            let shield = self.storage_lock().settings_ref().shield.clone();
            enrich_tunnel_status_with_config(
                &TunnelStatus {
                    mode: TunnelMode::Off,
                    state: TunnelConnectionState::Off,
                    proxy_port: 0,
                    tor_bootstrap_percent: 0,
                    tor_status_text: "Unavailable".into(),
                    active_connections: 0,
                    bytes_proxied: 0,
                    doh_provider: shield.doh_provider,
                    last_error: Some("Tunnel engine is unavailable".into()),
                    doh_enabled: shield.doh_enabled,
                    doh_custom_url: shield.doh_custom_url,
                    doh_queries_total: 0,
                    doh_cache_hits: 0,
                    doh_last_latency_ms: None,
                    blocked_leaks: 0,
                    tor_circuit_generation: 0,
                    tor_engine: aether_tunnel::tor::TOR_ENGINE_ID.into(),
                    dpi_active: false,
                    tor_exit_country: String::new(),
                    custom_proxy_display: String::new(),
                },
                &cfg,
            )
        }
    }

    pub(super) fn handle_ipc_tunnel(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "tunnel:get-status" => Ok(self.tunnel_status_payload()),
            "tunnel:get-config" => {
                let cfg = self
                    .storage_lock()
                    .settings_ref()
                    .tunnel
                    .clone()
                    .sanitized();
                let mode = self
                    .tunnel
                    .as_ref()
                    .map(|t| t.status().mode)
                    .unwrap_or(TunnelMode::Off);
                Ok(enrich_tunnel_config_json(&cfg, mode))
            }
            "tunnel:set-mode" => match parse_tunnel_mode_arg(args) {
                Ok(mode) => {
                    let Some(ref tunnel) = self.tunnel else {
                        return Some(Err("Tunnel engine is unavailable".into()));
                    };
                    match tunnel.set_mode(mode) {
                        Ok(status) => {
                            let mut settings = self.storage_lock().settings();
                            settings.tunnel.mode = mode.as_str().to_string();
                            let tunnel_cfg = settings.tunnel.clone();
                            self.save_and_emit_settings(settings);
                            self.set_effective_proxy_port(status.proxy_port);
                            self.reconcile_tunnel_tab_migration(
                                status.mode,
                                status.proxy_port,
                                window,
                            );
                            Ok(enrich_tunnel_status_with_config(&status, &tunnel_cfg))
                        }
                        Err(err) => Err(err),
                    }
                }
                Err(err) => Err(err),
            },
            "tunnel:update-config" => {
                let mut settings = self.storage_lock().settings();
                match parse_tunnel_config_update(&settings.tunnel, args.first()) {
                    Ok((next_cfg, mode_in_patch)) => {
                        let Some(ref tunnel) = self.tunnel else {
                            return Some(Err("Tunnel engine is unavailable".into()));
                        };
                        let mode_changed = next_cfg.mode != settings.tunnel.mode;
                        let runtime_cfg = to_runtime_config(&next_cfg);
                        let target_mode = if mode_in_patch || mode_changed {
                            match parse_allowed_tunnel_mode(&next_cfg.mode) {
                                Ok(mode) => Some(mode),
                                Err(err) => return Some(Err(err)),
                            }
                        } else {
                            None
                        };
                        let status = match tunnel.update_config_and_mode(runtime_cfg, target_mode) {
                            Ok(next_status) => next_status,
                            Err(err) => return Some(Err(err)),
                        };
                        settings.tunnel = next_cfg.clone();
                        self.save_and_emit_settings(settings);
                        self.set_effective_proxy_port(status.proxy_port);
                        self.reconcile_tunnel_tab_migration(status.mode, status.proxy_port, window);
                        Ok(enrich_tunnel_status_with_config(&status, &next_cfg))
                    }
                    Err(err) => Err(err),
                }
            }
            "tunnel:new-tor-circuit" => {
                let Some(ref tunnel) = self.tunnel else {
                    return Some(Err("Tunnel engine is unavailable".into()));
                };
                match tunnel.rotate_tor_circuit() {
                    Ok(gen) if gen > 0 => Ok(json!({ "ok": true, "circuitGeneration": gen })),
                    Ok(_) => Ok(json!({ "ok": false })),
                    Err(err) => Err(err),
                }
            }
            "tunnel:get-workspace-lanes" => {
                let Some(ref tunnel) = self.tunnel else {
                    return Some(Err("Tunnel engine is unavailable".into()));
                };
                let lanes: Vec<Value> = tunnel
                    .list_workspace_lanes()
                    .iter()
                    .map(redact_workspace_lane_json)
                    .collect();
                Ok(json!(lanes))
            }
            "tunnel:set-workspace-lane" => {
                let Some(tunnel) = self.tunnel.clone() else {
                    return Some(Err("Tunnel engine is unavailable".into()));
                };
                let fallback_custom_proxy = {
                    let storage = self.storage_lock();
                    storage.settings_ref().tunnel.custom_proxy_url.clone()
                };
                let had_active_lanes = tunnel.has_active_workspace_lanes();
                let parsed = parse_workspace_lane_arg_with_fallback(
                    args,
                    Some(fallback_custom_proxy.as_str()),
                );
                let prev_mode = parsed
                    .as_ref()
                    .ok()
                    .and_then(|p| tunnel.get_workspace_lane(&p.workspace_id))
                    .map(|p| p.mode);
                match parsed.and_then(|pol| tunnel.set_workspace_lane(pol)) {
                    Ok(policy) => {
                        let mut changed = false;
                        for ws in &mut self.tab_state.workspaces {
                            if ws.id.eq_ignore_ascii_case(&policy.workspace_id) {
                                ws.route_mode = policy.mode.as_str().to_string();
                                changed = true;
                            }
                        }
                        if changed {
                            if let Err(err) = self
                                .storage_lock()
                                .save_workspaces(self.tab_state.workspaces.clone())
                            {
                                eprintln!(
                                    "[aether-workspaces] warning: failed to persist workspaces: {err}"
                                );
                            }
                            self.emit_workspaces_updated();
                            let _ = self
                                .proxy
                                .send_event(UserEvent::WorkspacesUpdatedBroadcast {
                                    source_window_id: self.window_id,
                                    workspaces: self.tab_state.workspaces.clone(),
                                    deleted_workspace_id: None,
                                });
                        }
                        let status = tunnel.status();
                        let has_active_lanes = tunnel.has_active_workspace_lanes();
                        self.set_effective_proxy_port(status.proxy_port);
                        if should_reconcile_workspace_lane_change(
                            had_active_lanes,
                            has_active_lanes,
                            prev_mode,
                            Some(policy.mode),
                        ) {
                            self.reconcile_tunnel_tab_migration(
                                status.mode,
                                status.proxy_port,
                                window,
                            );
                        }
                        Ok(redact_workspace_lane_json(&policy))
                    }
                    Err(err) => Err(err),
                }
            }
            "tunnel:remove-workspace-lane" => {
                let Some(tunnel) = self.tunnel.clone() else {
                    return Some(Err("Tunnel engine is unavailable".into()));
                };
                match parse_workspace_id_arg(args) {
                    Ok(ws_id) => {
                        let had_active_lanes = tunnel.has_active_workspace_lanes();
                        let prev_mode = tunnel.get_workspace_lane(&ws_id).map(|p| p.mode);
                        let removed = tunnel.remove_workspace_lane(&ws_id);
                        let mut changed = false;
                        for ws in &mut self.tab_state.workspaces {
                            if ws.id.eq_ignore_ascii_case(&ws_id) && ws.route_mode != "direct" {
                                ws.route_mode = "direct".to_string();
                                changed = true;
                            }
                        }
                        if changed {
                            if let Err(err) = self
                                .storage_lock()
                                .save_workspaces(self.tab_state.workspaces.clone())
                            {
                                eprintln!(
                                    "[aether-workspaces] warning: failed to persist workspaces: {err}"
                                );
                            }
                            self.emit_workspaces_updated();
                            let _ = self
                                .proxy
                                .send_event(UserEvent::WorkspacesUpdatedBroadcast {
                                    source_window_id: self.window_id,
                                    workspaces: self.tab_state.workspaces.clone(),
                                    deleted_workspace_id: None,
                                });
                        }
                        let status = tunnel.status();
                        let has_active_lanes = tunnel.has_active_workspace_lanes();
                        self.set_effective_proxy_port(status.proxy_port);
                        if removed
                            || should_reconcile_workspace_lane_change(
                                had_active_lanes,
                                has_active_lanes,
                                prev_mode,
                                None,
                            )
                        {
                            self.reconcile_tunnel_tab_migration(
                                status.mode,
                                status.proxy_port,
                                window,
                            );
                        }
                        Ok(json!({ "ok": removed, "workspaceId": ws_id }))
                    }
                    Err(err) => Err(err),
                }
            }
            _ => return None,
        };
        Some(res)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_tunnel_mode_arg_validates_allow_list() {
        assert_eq!(
            parse_tunnel_mode_arg(&[json!("off")]).unwrap(),
            TunnelMode::Off
        );
        assert_eq!(
            parse_tunnel_mode_arg(&[json!("doh")]).unwrap(),
            TunnelMode::Doh
        );
        assert_eq!(
            parse_tunnel_mode_arg(&[json!("fast-dpi")]).unwrap(),
            TunnelMode::FastDpi
        );
        assert_eq!(
            parse_tunnel_mode_arg(&[json!({ "mode": "TOR" })]).unwrap(),
            TunnelMode::Tor
        );
        assert_eq!(
            parse_tunnel_mode_arg(&[json!("proxy")]).unwrap(),
            TunnelMode::Proxy
        );
        assert!(parse_tunnel_mode_arg(&[json!("socks5")]).is_err());
        assert!(parse_tunnel_mode_arg(&[json!("fastdpi")]).is_err());
        assert!(parse_tunnel_mode_arg(&[]).is_err());
    }

    #[test]
    fn parse_tunnel_config_update_clamps_chunk_size_and_rejects_bad_mode() {
        let base = TunnelConfig::default();

        let (updated, mode_in_patch) = parse_tunnel_config_update(
            &base,
            Some(&json!({
                "autoConnectOnStart": true,
                "dpiSplitSni": false,
                "dpiChunkSize": 128,
                "blockLanInTor": false
            })),
        )
        .unwrap();
        assert!(!mode_in_patch);
        assert_eq!(updated.mode, "off");
        assert!(updated.auto_connect_on_start);
        assert!(!updated.dpi_split_sni);
        assert_eq!(updated.dpi_chunk_size, 32);
        assert!(!updated.block_lan_in_tor);
        assert!(updated.tor_ephemeral_private);

        let (doh_mode, doh_set) =
            parse_tunnel_config_update(&base, Some(&json!({ "mode": "doh" }))).unwrap();
        assert!(doh_set);
        assert_eq!(doh_mode.mode, "doh");

        let (low_clamped, mode_set) = parse_tunnel_config_update(
            &base,
            Some(&json!({ "mode": "fast-dpi", "dpiChunkSize": 0 })),
        )
        .unwrap();
        assert!(mode_set);
        assert_eq!(low_clamped.mode, "fast-dpi");
        assert_eq!(low_clamped.dpi_chunk_size, 1);

        assert!(parse_tunnel_config_update(&base, Some(&json!({ "mode": "direct" }))).is_err());
        assert!(parse_tunnel_config_update(&base, Some(&json!({ "mode": 123 }))).is_err());
    }

    #[test]
    fn to_runtime_config_preserves_sanitized_fields() {
        let cfg = TunnelConfig {
            mode: "fast-dpi".into(),
            auto_connect_on_start: true,
            dpi_split_sni: false,
            dpi_chunk_size: 999,
            block_lan_in_tor: false,
            tor_exit_country: "fi".into(),
            tor_bridges: Vec::new(),
            tor_ephemeral_private: false,
            custom_proxy_url: "socks5://127.0.0.1:1080".into(),
        };
        let rt = to_runtime_config(&cfg);
        assert_eq!(rt.mode, "fast-dpi");
        assert!(rt.auto_connect_on_start);
        assert!(!rt.dpi_split_sni);
        assert_eq!(rt.dpi_chunk_size, 32);
        assert!(!rt.block_lan_in_tor);
        assert_eq!(rt.tor_exit_country, "FI");
        assert_eq!(rt.custom_proxy_url, "socks5://127.0.0.1:1080");
    }

    #[test]
    fn tunnel_status_and_config_json_expose_honest_capabilities() {
        let status = TunnelStatus {
            mode: TunnelMode::Off,
            state: TunnelConnectionState::Off,
            proxy_port: 0,
            tor_bootstrap_percent: 0,
            tor_status_text: "Off".into(),
            active_connections: 0,
            bytes_proxied: 0,
            doh_provider: "cloudflare".into(),
            last_error: None,
            doh_enabled: true,
            doh_custom_url: String::new(),
            doh_queries_total: 0,
            doh_cache_hits: 0,
            doh_last_latency_ms: None,
            blocked_leaks: 0,
            tor_circuit_generation: 0,
            tor_engine: aether_tunnel::tor::TOR_ENGINE_ID.into(),
            dpi_active: false,
            tor_exit_country: String::new(),
            custom_proxy_display: String::new(),
        };
        let cfg = TunnelConfig {
            tor_bridges: vec!["obfs4 1.2.3.4:443".into()],
            tor_ephemeral_private: true,
            ..TunnelConfig::default()
        };
        let val = enrich_tunnel_status_with_config(&status, &cfg);
        assert_eq!(
            val["onionSupported"],
            json!(aether_tunnel::is_onion_supported())
        );
        assert_eq!(val["firstPartyIsolation"], json!(true));
        assert_eq!(val["quicDirect"], json!(true));
        assert_eq!(val["torEphemeralPrivate"], json!(true));
        assert_eq!(val["torBridges"], json!(["obfs4 1.2.3.4:443"]));
        assert_eq!(val["mode"], json!("off"));
        assert_eq!(val["dohProvider"], json!("cloudflare"));

        let cfg_val = enrich_tunnel_config_json(&cfg, TunnelMode::Tor);
        assert_eq!(cfg_val["quicDirect"], json!(false));
        assert_eq!(cfg_val["torEphemeralPrivate"], json!(true));
        assert_eq!(cfg_val["torBridges"], json!(["obfs4 1.2.3.4:443"]));
        assert_eq!(
            cfg_val["onionSupported"],
            json!(aether_tunnel::is_onion_supported())
        );
        assert_eq!(
            enrich_tunnel_status_json(&status)["quicDirect"],
            json!(true)
        );
        assert_eq!(
            enrich_tunnel_status_json(&status)["torEphemeralPrivate"],
            json!(true)
        );
    }

    #[test]
    fn parse_workspace_lane_arg_validates_modes_and_enforces_invariants() {
        let tor = parse_workspace_lane_arg(&[json!({
            "workspaceId": "Research",
            "mode": "tor",
            "blockLanSsrf": false,
            "disableNonProxiedUdp": false,
            "failClosed": false,
            "torExitCountry": "fi"
        })])
        .unwrap();
        assert_eq!(tor.workspace_id, "research");
        assert_eq!(tor.mode, WorkspaceRouteMode::Tor);
        assert_eq!(tor.isolation_key, "ws-research");
        assert!(tor.block_lan_ssrf);
        assert!(tor.disable_non_proxied_udp);
        assert!(tor.fail_closed);
        assert_eq!(tor.tor_exit_country.as_deref(), Some("FI"));

        let custom = parse_workspace_lane_arg(&[json!({
            "workspaceId": "ws-dev",
            "mode": "custom-proxy",
            "customProxyUrl": "socks5h://proxy.example.net:1080"
        })])
        .unwrap();
        assert_eq!(custom.mode, WorkspaceRouteMode::CustomProxy);
        assert_eq!(
            custom.custom_proxy_url.as_deref(),
            Some("socks5h://proxy.example.net:1080")
        );

        let custom_fallback = parse_workspace_lane_arg_with_fallback(
            &[json!({
                "workspaceId": "ws-dev",
                "mode": "custom-proxy"
            })],
            Some("socks5h://fallback.example.net:1080"),
        )
        .unwrap();
        assert_eq!(
            custom_fallback.custom_proxy_url.as_deref(),
            Some("socks5h://fallback.example.net:1080")
        );

        let custom_override = parse_workspace_lane_arg_with_fallback(
            &[json!({
                "workspaceId": "ws-dev",
                "mode": "custom-proxy",
                "customProxyUrl": "socks5h://explicit.example.net:1080"
            })],
            Some("socks5h://fallback.example.net:1080"),
        )
        .unwrap();
        assert_eq!(
            custom_override.custom_proxy_url.as_deref(),
            Some("socks5h://explicit.example.net:1080")
        );

        assert!(parse_workspace_lane_arg_with_fallback(
            &[json!({
                "workspaceId": "ws-dev",
                "mode": "custom-proxy"
            })],
            Some("   "),
        )
        .is_err());

        assert!(
            parse_workspace_lane_arg(&[json!({ "workspaceId": "a", "mode": "tor-bad" })]).is_err()
        );
        assert!(parse_workspace_lane_arg(&[json!({ "mode": "direct" })]).is_err());
        assert!(parse_workspace_lane_arg(&[json!({
            "workspaceId": "dev",
            "mode": "custom-proxy",
            "customProxyUrl": "socks5://127.0.0.1:1080"
        })])
        .is_err());

        assert_eq!(
            parse_workspace_id_arg(&[json!("ws-work")]).unwrap(),
            "ws-work"
        );
        assert_eq!(
            parse_workspace_id_arg(&[json!({ "workspaceId": "research" })]).unwrap(),
            "research"
        );
        assert!(parse_workspace_id_arg(&[json!("   ")]).is_err());
    }

    #[test]
    fn workspace_lane_ipc_rejects_wireguard_and_falls_back_on_redacted_proxy_credentials() {
        for wg in ["wire-guard", "wireguard", "wg", "WG"] {
            let err = parse_workspace_lane_arg(&[json!({
                "workspaceId": "ws-work",
                "mode": wg
            })])
            .unwrap_err();
            assert!(
                err.contains("WireGuard"),
                "expected WireGuard rejection for '{wg}', got: {err}"
            );
        }

        let real_stored = "socks5h://alice:real-secret@proxy.example.net:1080";
        for redacted in [
            "socks5h://***:***@proxy.example.net:1080",
            "socks5h://***@proxy.example.net:1080",
            "http://user:***@proxy.example.net:8080",
            "http://***:pass@proxy.example.net:8080",
        ] {
            assert!(custom_proxy_url_has_redacted_credentials(redacted));
            let pol = parse_workspace_lane_arg_with_fallback(
                &[json!({
                    "workspaceId": "ws-dev",
                    "mode": "custom-proxy",
                    "customProxyUrl": redacted
                })],
                Some(real_stored),
            )
            .expect("redacted IPC URL must fall back to unredacted stored proxy URL");
            assert_eq!(pol.custom_proxy_url.as_deref(), Some(real_stored));
        }

        // If IPC sends redacted credentials and fallback is also empty/redacted, fail closed.
        assert!(parse_workspace_lane_arg_with_fallback(
            &[json!({
                "workspaceId": "ws-dev",
                "mode": "custom-proxy",
                "customProxyUrl": "socks5h://***:***@proxy.example.net:1080"
            })],
            Some("socks5h://***:***@proxy.example.net:1080"),
        )
        .is_err());

        // Reconciliation trigger matrix
        assert!(should_reconcile_workspace_lane_change(
            false,
            true,
            None,
            Some(WorkspaceRouteMode::Tor)
        ));
        assert!(should_reconcile_workspace_lane_change(
            true,
            false,
            Some(WorkspaceRouteMode::Tor),
            None
        ));
        assert!(should_reconcile_workspace_lane_change(
            true,
            true,
            Some(WorkspaceRouteMode::Doh3Only),
            Some(WorkspaceRouteMode::Tor)
        ));
        assert!(!should_reconcile_workspace_lane_change(
            true,
            true,
            Some(WorkspaceRouteMode::Tor),
            Some(WorkspaceRouteMode::Tor)
        ));
    }

    #[test]
    fn tunnel_config_and_workspace_lane_json_redact_proxy_credentials() {
        assert_eq!(
            redact_proxy_url_credentials("socks5h://alice:s3cr3t@proxy.example.net:1080"),
            "socks5h://***:***@proxy.example.net:1080"
        );
        assert_eq!(
            redact_proxy_url_credentials("http://onlyuser@proxy.example.net:8080/path"),
            "http://***:***@proxy.example.net:8080/path"
        );
        assert_eq!(
            redact_proxy_url_credentials("https://p:a@ss@proxy.example.net:8443"),
            "https://***:***@proxy.example.net:8443"
        );
        assert_eq!(
            redact_proxy_url_credentials("socks5h://proxy.example.net:1080"),
            "socks5h://proxy.example.net:1080"
        );
        assert_eq!(redact_proxy_url_credentials("   "), "");

        let cfg = TunnelConfig {
            custom_proxy_url: "socks5h://bob:topsecret@proxy.example.net:1080".into(),
            ..TunnelConfig::default()
        };
        let cfg_val = enrich_tunnel_config_json(&cfg, TunnelMode::Proxy);
        let cfg_proxy = cfg_val["customProxyUrl"].as_str().unwrap();
        assert_eq!(cfg_proxy, "socks5h://***:***@proxy.example.net:1080");
        assert!(!cfg_proxy.contains("bob"));
        assert!(!cfg_proxy.contains("topsecret"));
        assert!(custom_proxy_url_has_redacted_credentials(cfg_proxy));

        let mut lane =
            WorkspaceRoutePolicy::new("ws-secret", WorkspaceRouteMode::CustomProxy).unwrap();
        lane.custom_proxy_url = Some("http://user:pw@proxy.example.net:8080".into());
        let lane_val = redact_workspace_lane_json(&lane);
        let lane_proxy = lane_val["customProxyUrl"].as_str().unwrap();
        assert_eq!(lane_proxy, "http://***:***@proxy.example.net:8080");
        assert!(!lane_proxy.contains("user"));
        assert!(!lane_proxy.contains("pw"));
        assert!(custom_proxy_url_has_redacted_credentials(lane_proxy));
    }
}
