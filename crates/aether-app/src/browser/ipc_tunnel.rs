use super::{arg_str, merge_json_object_patch, BrowserEngine, IpcMessage, IpcReply};
use crate::events::UserEvent;
use aether_core::models::TunnelConfig;
use aether_tunnel::{TunnelConnectionState, TunnelMode, TunnelRuntimeConfig, TunnelStatus};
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

    pub(super) fn handle_ipc_tunnel(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "tunnel:get-status" => {
                let cfg = self.storage_lock().settings_ref().tunnel.clone();
                if let Some(ref tunnel) = self.tunnel {
                    Ok(enrich_tunnel_status_with_config(&tunnel.status(), &cfg))
                } else {
                    let shield = self.storage_lock().settings_ref().shield.clone();
                    Ok(enrich_tunnel_status_with_config(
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
                    ))
                }
            }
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
        assert!(enrich_tunnel_status_json(&status)["quicDirect"] == json!(true));
    }
}
