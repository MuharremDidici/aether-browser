use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};

use crate::proxy::ProxySharedState;
use crate::tor::TOR_ENGINE_ID;
use crate::upstream::{parse_upstream_proxy_url, sanitize_upstream_proxy_url};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TunnelMode {
    #[default]
    Off,
    Doh,
    FastDpi,
    Tor,
    Proxy,
}

impl TunnelMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Doh => "doh",
            Self::FastDpi => "fast-dpi",
            Self::Tor => "tor",
            Self::Proxy => "proxy",
        }
    }

    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" => Some(Self::Off),
            "doh" => Some(Self::Doh),
            "fast-dpi" | "fastdpi" => Some(Self::FastDpi),
            "tor" => Some(Self::Tor),
            "proxy" | "custom-proxy" | "socks5" => Some(Self::Proxy),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TunnelConnectionState {
    #[default]
    Off,
    Connecting,
    Connected,
    Error,
}

fn default_mode_string() -> String {
    "off".into()
}

fn default_true() -> bool {
    true
}

fn default_chunk_size() -> u16 {
    2
}

fn default_tor_engine() -> String {
    TOR_ENGINE_ID.to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TunnelRuntimeConfig {
    #[serde(default = "default_mode_string")]
    pub mode: String,
    #[serde(default)]
    pub auto_connect_on_start: bool,
    #[serde(default = "default_true")]
    pub dpi_split_sni: bool,
    #[serde(default = "default_chunk_size")]
    pub dpi_chunk_size: u16,
    #[serde(default = "default_true")]
    pub block_lan_in_tor: bool,
    #[serde(default)]
    pub tor_exit_country: String,
    #[serde(default)]
    pub tor_bridges: Vec<String>,
    #[serde(default)]
    pub custom_proxy_url: String,
}

impl Default for TunnelRuntimeConfig {
    fn default() -> Self {
        Self {
            mode: default_mode_string(),
            auto_connect_on_start: false,
            dpi_split_sni: true,
            dpi_chunk_size: 2,
            block_lan_in_tor: true,
            tor_exit_country: String::new(),
            tor_bridges: Vec::new(),
            custom_proxy_url: String::new(),
        }
    }
}

impl TunnelRuntimeConfig {
    pub fn sanitized(mut self) -> Self {
        self.dpi_chunk_size = self.dpi_chunk_size.clamp(1, 32);
        self.mode = TunnelMode::parse_str(&self.mode)
            .unwrap_or(TunnelMode::Off)
            .as_str()
            .to_string();
        self.tor_exit_country =
            crate::tor::parse_exit_country(&self.tor_exit_country).unwrap_or_default();
        self.tor_bridges = crate::tor::sanitize_bridge_lines(&self.tor_bridges);
        self.custom_proxy_url = sanitize_upstream_proxy_url(&self.custom_proxy_url);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelStatus {
    pub mode: TunnelMode,
    pub state: TunnelConnectionState,
    pub proxy_port: u16,
    pub tor_bootstrap_percent: u8,
    pub tor_status_text: String,
    pub active_connections: u32,
    pub bytes_proxied: u64,
    pub doh_provider: String,
    pub last_error: Option<String>,
    #[serde(default = "default_true")]
    pub doh_enabled: bool,
    #[serde(default)]
    pub doh_custom_url: String,
    #[serde(default)]
    pub doh_queries_total: u64,
    #[serde(default)]
    pub doh_cache_hits: u64,
    #[serde(default)]
    pub doh_last_latency_ms: Option<u64>,
    #[serde(default)]
    pub blocked_leaks: u64,
    #[serde(default)]
    pub tor_circuit_generation: u64,
    #[serde(default = "default_tor_engine")]
    pub tor_engine: String,
    #[serde(default)]
    pub dpi_active: bool,
    #[serde(default)]
    pub tor_exit_country: String,
    #[serde(default)]
    pub custom_proxy_display: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelTestResult {
    pub ok: bool,
    pub mode: TunnelMode,
    pub latency_ms: Option<u64>,
    pub doh_ok: bool,
    pub message: String,
    #[serde(default)]
    pub doh_latency_ms: Option<u64>,
    #[serde(default)]
    pub doh_provider: String,
    #[serde(default)]
    pub proxy_reachable: bool,
}

pub type StatusCallback = Arc<dyn Fn(TunnelStatus) + Send + Sync>;

pub(crate) fn build_status(
    state: &ProxySharedState,
    proxy_port: &AtomicU16,
    last_error_lock: &RwLock<Option<String>>,
) -> TunnelStatus {
    let mode = state.current_mode();
    let cfg = state.current_config();
    let tor_snap = state.tor.snapshot();
    let doh_stats = state.doh.stats_snapshot();
    let mgr_err = last_error_lock.read().ok().and_then(|g| g.clone());

    let custom_proxy_display = parse_upstream_proxy_url(&cfg.custom_proxy_url)
        .map(|p| p.redacted_display())
        .unwrap_or_default();

    let (conn_state, last_error) = match mode {
        TunnelMode::Off => (TunnelConnectionState::Off, mgr_err),
        TunnelMode::Doh | TunnelMode::FastDpi => {
            if let Some(err) = mgr_err {
                (TunnelConnectionState::Error, Some(err))
            } else {
                (TunnelConnectionState::Connected, None)
            }
        }
        TunnelMode::Tor => {
            if let Some(tor_err) = tor_snap.last_error.clone() {
                (TunnelConnectionState::Error, Some(tor_err))
            } else if tor_snap.ready {
                (TunnelConnectionState::Connected, None)
            } else {
                (TunnelConnectionState::Connecting, mgr_err)
            }
        }
        TunnelMode::Proxy => {
            if let Some(err) = mgr_err {
                (TunnelConnectionState::Error, Some(err))
            } else if let Some(cfg_err) = state.current_proxy_config_error() {
                (TunnelConnectionState::Error, Some(cfg_err))
            } else if let Err(err) = parse_upstream_proxy_url(&cfg.custom_proxy_url) {
                (TunnelConnectionState::Error, Some(err))
            } else {
                (TunnelConnectionState::Connected, None)
            }
        }
    };

    TunnelStatus {
        mode,
        state: conn_state,
        proxy_port: proxy_port.load(Ordering::Acquire),
        tor_bootstrap_percent: tor_snap.bootstrap_percent,
        tor_status_text: tor_snap.status_text,
        active_connections: state.active_connections.load(Ordering::Relaxed),
        bytes_proxied: state.bytes_proxied.load(Ordering::Relaxed),
        doh_provider: state.doh.provider_id(),
        last_error,
        doh_enabled: state.doh.is_enabled(),
        doh_custom_url: state.doh.custom_url(),
        doh_queries_total: doh_stats.queries_total,
        doh_cache_hits: doh_stats.cache_hits,
        doh_last_latency_ms: doh_stats.last_latency_ms,
        blocked_leaks: state.blocked_leaks.load(Ordering::Relaxed),
        tor_circuit_generation: tor_snap.circuit_generation,
        tor_engine: TOR_ENGINE_ID.to_string(),
        dpi_active: mode == TunnelMode::FastDpi && cfg.dpi_split_sni,
        tor_exit_country: state.tor.exit_country(),
        custom_proxy_display,
    }
}

pub(crate) fn validate_custom_proxy_url_error(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        parse_upstream_proxy_url(trimmed).err()
    }
}
