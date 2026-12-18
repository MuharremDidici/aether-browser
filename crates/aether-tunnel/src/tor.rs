use std::collections::HashMap;
use std::fmt;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use arti_client::config::pt::TransportConfigBuilder;
use arti_client::config::{
    BoolOrAuto, BridgeConfigBuilder, CfgPath, PtTransportName, TorClientConfig,
    TorClientConfigBuilder,
};
use arti_client::{
    BootstrapBehavior, CountryCode, DataStream, IsolationToken, StreamPrefs, TorClient,
};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio::task::AbortHandle;
use tor_rtcompat::PreferredRuntime;

pub use crate::security::is_onion_supported;
use crate::security::{
    is_onion_host, is_valid_hostname, prepare_tor_dirs, validate_tor_target, SecurityError,
};

const TOR_CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_ISOLATION_ENTRIES: usize = 2048;

pub const TOR_ENGINE_ID: &str = "arti-embedded";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TorConnectError {
    BlockedTarget(String),
    NotReady(String),
    ConnectFailed(String),
}

impl fmt::Display for TorConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BlockedTarget(m) => write!(f, "target blocked in Tor mode: {m}"),
            Self::NotReady(m) => write!(f, "Tor not ready (fail-closed): {m}"),
            Self::ConnectFailed(m) => write!(f, "Tor stream connect failed: {m}"),
        }
    }
}

impl std::error::Error for TorConnectError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorStateSnapshot {
    pub ready: bool,
    pub bootstrapping: bool,
    pub bootstrap_percent: u8,
    pub status_text: String,
    pub last_error: Option<String>,
    pub circuit_generation: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeLineError {
    pub index: usize,
    pub line: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default)]
pub struct ParsedBridges {
    pub valid_lines: Vec<String>,
    pub builders: Vec<BridgeConfigBuilder>,
    pub transports: Vec<String>,
    pub warnings: Vec<BridgeLineError>,
}

fn default_pt_binary_for(transport: &str) -> &'static str {
    match transport.to_ascii_lowercase().as_str() {
        "obfs4" | "meek_lite" => "obfs4proxy",
        "snowflake" => "snowflake-client",
        "webtunnel" => "webtunnel-client",
        "conjure" => "conjure-client",
        _ => "obfs4proxy",
    }
}

/// Parses Tor bridge / pluggable transport lines using Arti's `BridgeConfigBuilder`.
/// Blank lines and `#` comments are skipped; malformed lines are ignored gracefully and
/// returned as structured `BridgeLineError` warnings.
pub fn parse_tor_bridge_lines(lines: &[String]) -> ParsedBridges {
    let mut out = ParsedBridges::default();
    for (idx, raw) in lines.iter().enumerate() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.chars().any(|c| c.is_control() && c != '\t') {
            out.warnings.push(BridgeLineError {
                index: idx,
                line: trimmed.chars().take(120).collect(),
                reason: "bridge line contains disallowed control characters".into(),
            });
            continue;
        }
        let builder = match BridgeConfigBuilder::from_str(trimmed) {
            Ok(b) => b,
            Err(err) => {
                out.warnings.push(BridgeLineError {
                    index: idx,
                    line: trimmed.chars().take(120).collect(),
                    reason: format!("invalid bridge line: {err}"),
                });
                continue;
            }
        };
        let built = match builder.build() {
            Ok(cfg) => cfg,
            Err(err) => {
                out.warnings.push(BridgeLineError {
                    index: idx,
                    line: trimmed.chars().take(120).collect(),
                    reason: format!("invalid bridge configuration: {err}"),
                });
                continue;
            }
        };
        let canonical = built.to_string();
        if out
            .valid_lines
            .iter()
            .any(|existing| existing == &canonical)
        {
            continue;
        }
        if let Some(tp) = builder.get_transport() {
            let tp_clean = tp.trim();
            if !tp_clean.is_empty()
                && tp_clean != "-"
                && !tp_clean.eq_ignore_ascii_case("bridge")
                && !out
                    .transports
                    .iter()
                    .any(|t| t.eq_ignore_ascii_case(tp_clean))
            {
                out.transports.push(tp_clean.to_string());
            }
        }
        out.valid_lines.push(canonical);
        out.builders.push(builder);
    }
    out
}

pub(crate) fn sanitize_bridge_lines(lines: &[String]) -> Vec<String> {
    parse_tor_bridge_lines(lines).valid_lines
}

pub const DEFAULT_DIRECT_PROBE_TIMEOUT_MS: u64 = 10_000;
pub const DEFAULT_STALL_BOOTSTRAP_PCT: u8 = 25;
pub const DEFAULT_BRIDGE_CACHE_TTL_MS: u64 = 7 * 24 * 60 * 60 * 1000;
pub const BRIDGE_CACHE_VERSION: u32 = 1;
const MAX_CACHED_BRIDGES: usize = 64;

/// Supported Tor pluggable transport families for censored-region bridge discovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TorBridgeTransport {
    #[serde(rename = "obfs4")]
    Obfs4,
    #[serde(rename = "webtunnel")]
    WebTunnel,
    #[serde(rename = "snowflake")]
    Snowflake,
    #[serde(rename = "meek_lite")]
    MeekLite,
    #[serde(rename = "conjure")]
    Conjure,
    #[serde(rename = "direct")]
    Direct,
}

impl TorBridgeTransport {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Obfs4 => "obfs4",
            Self::WebTunnel => "webtunnel",
            Self::Snowflake => "snowflake",
            Self::MeekLite => "meek_lite",
            Self::Conjure => "conjure",
            Self::Direct => "direct",
        }
    }

    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "obfs4" => Some(Self::Obfs4),
            "webtunnel" | "web-tunnel" => Some(Self::WebTunnel),
            "snowflake" => Some(Self::Snowflake),
            "meek_lite" | "meek-lite" | "meek" => Some(Self::MeekLite),
            "conjure" => Some(Self::Conjure),
            "direct" | "vanilla" | "bridge" => Some(Self::Direct),
            _ => None,
        }
    }

    pub const fn pt_binary_name(&self) -> Option<&'static str> {
        match self {
            Self::Obfs4 | Self::MeekLite => Some("obfs4proxy"),
            Self::WebTunnel => Some("webtunnel-client"),
            Self::Snowflake => Some("snowflake-client"),
            Self::Conjure => Some("conjure-client"),
            Self::Direct => None,
        }
    }
}

/// Validates and classifies a single Tor bridge line into its canonical string and
/// `TorBridgeTransport` (`obfs4`, `webtunnel`, `snowflake`, `meek_lite`, `conjure`, or `direct`).
pub fn classify_bridge_transport(raw_line: &str) -> Result<(String, TorBridgeTransport), String> {
    let trimmed = raw_line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return Err("bridge line is empty or a comment".into());
    }
    if trimmed.chars().any(|c| c.is_control() && c != '\t') {
        return Err("bridge line contains disallowed control characters".into());
    }
    let builder = BridgeConfigBuilder::from_str(trimmed)
        .map_err(|e| format!("invalid bridge line syntax: {e}"))?;
    let built = builder
        .build()
        .map_err(|e| format!("invalid bridge configuration: {e}"))?;
    let canonical = built.to_string();

    let transport = match builder.get_transport().map(str::trim) {
        None | Some("") | Some("-") => TorBridgeTransport::Direct,
        Some(tp) if tp.eq_ignore_ascii_case("bridge") => TorBridgeTransport::Direct,
        Some(tp) => TorBridgeTransport::parse_str(tp)
            .ok_or_else(|| format!("unsupported Tor pluggable transport '{tp}'"))?,
    };
    Ok((canonical, transport))
}

/// State machine phases for automated Tor bridge discovery in censored networks.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BridgeDiscoveryState {
    #[default]
    Idle,
    ProbingDirect {
        started_at_ms: u64,
    },
    DirectConnected,
    CensoredFallback {
        reason: String,
        triggered_at_ms: u64,
    },
    FetchingBridges {
        transport: TorBridgeTransport,
        attempt: u32,
    },
    BridgesReady {
        active_transport: TorBridgeTransport,
        bridge_count: usize,
    },
    Failed {
        error: String,
    },
}

/// Validated cached bridge record stored locally for fast subsequent reconnects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedBridgeRecord {
    pub line: String,
    pub transport: TorBridgeTransport,
    pub added_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_success_ms: Option<u64>,
}

/// Versioned serialized envelope for locally cached discovered Tor bridges.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorBridgeCacheEnvelope {
    pub version: u32,
    pub updated_at_ms: u64,
    pub expires_at_ms: u64,
    pub bridges: Vec<CachedBridgeRecord>,
}

/// State machine driving direct-guard probing -> censored fallback -> pluggable transport
/// classification (`obfs4`/`webtunnel`/`snowflake`/`meek_lite`/`conjure`) -> local bridge cache
/// serialization & validation.
#[derive(Debug, Clone)]
pub struct TorBridgeDiscovery {
    state: BridgeDiscoveryState,
    probe_timeout_ms: u64,
    stall_threshold_pct: u8,
    cache_ttl_ms: u64,
    preferred_transports: Vec<TorBridgeTransport>,
    cached_bridges: Vec<CachedBridgeRecord>,
    cache_updated_at_ms: u64,
}

impl Default for TorBridgeDiscovery {
    fn default() -> Self {
        Self::new()
    }
}

impl TorBridgeDiscovery {
    pub fn new() -> Self {
        Self {
            state: BridgeDiscoveryState::Idle,
            probe_timeout_ms: DEFAULT_DIRECT_PROBE_TIMEOUT_MS,
            stall_threshold_pct: DEFAULT_STALL_BOOTSTRAP_PCT,
            cache_ttl_ms: DEFAULT_BRIDGE_CACHE_TTL_MS,
            preferred_transports: vec![
                TorBridgeTransport::WebTunnel,
                TorBridgeTransport::Snowflake,
                TorBridgeTransport::Obfs4,
                TorBridgeTransport::MeekLite,
                TorBridgeTransport::Conjure,
            ],
            cached_bridges: Vec::new(),
            cache_updated_at_ms: 0,
        }
    }

    pub fn with_probe_thresholds(
        mut self,
        probe_timeout_ms: u64,
        stall_threshold_pct: u8,
        cache_ttl_ms: u64,
    ) -> Self {
        self.probe_timeout_ms = probe_timeout_ms.max(100);
        self.stall_threshold_pct = stall_threshold_pct.clamp(1, 99);
        self.cache_ttl_ms = cache_ttl_ms.max(1_000);
        self
    }

    pub fn state(&self) -> &BridgeDiscoveryState {
        &self.state
    }

    pub fn cached_bridges(&self) -> &[CachedBridgeRecord] {
        &self.cached_bridges
    }

    pub fn cached_bridge_lines(&self) -> Vec<String> {
        self.cached_bridges.iter().map(|b| b.line.clone()).collect()
    }

    pub fn cached_bridges_for(&self, transport: TorBridgeTransport) -> Vec<String> {
        self.cached_bridges
            .iter()
            .filter(|b| b.transport == transport)
            .map(|b| b.line.clone())
            .collect()
    }

    /// Enters the initial direct Tor guard probe phase.
    pub fn start_probe(&mut self, now_ms: u64) -> &BridgeDiscoveryState {
        self.state = BridgeDiscoveryState::ProbingDirect {
            started_at_ms: now_ms,
        };
        &self.state
    }

    /// Updates probe state from Arti bootstrap progress; triggers `CensoredFallback` if direct
    /// bootstrap stalls below `stall_threshold_pct` past `probe_timeout_ms`.
    pub fn record_probe_progress(
        &mut self,
        bootstrap_pct: u8,
        now_ms: u64,
    ) -> &BridgeDiscoveryState {
        if bootstrap_pct >= 100 {
            self.state = BridgeDiscoveryState::DirectConnected;
            return &self.state;
        }
        if let BridgeDiscoveryState::ProbingDirect { started_at_ms } = self.state {
            let elapsed = now_ms.saturating_sub(started_at_ms);
            if elapsed >= self.probe_timeout_ms && bootstrap_pct < self.stall_threshold_pct {
                self.state = BridgeDiscoveryState::CensoredFallback {
                    reason: format!(
                        "direct Tor guard probe stalled at {bootstrap_pct}% after {elapsed}ms"
                    ),
                    triggered_at_ms: now_ms,
                };
            }
        }
        &self.state
    }

    /// Immediately transitions from probing into `CensoredFallback` on explicit guard failure
    /// (e.g. TCP RST, TLS block, or unreachable directory guards).
    pub fn record_probe_failure(
        &mut self,
        reason: impl Into<String>,
        now_ms: u64,
    ) -> &BridgeDiscoveryState {
        let msg = reason.into();
        let clean_reason = if msg.trim().is_empty() {
            "direct Tor guards blocked or unreachable".to_string()
        } else {
            msg
        };
        self.state = BridgeDiscoveryState::CensoredFallback {
            reason: clean_reason,
            triggered_at_ms: now_ms,
        };
        &self.state
    }

    /// Advances from `CensoredFallback` (or retries from `FetchingBridges`) to fetch bridges for
    /// `transport_hint` or the next prioritized transport (`webtunnel` -> `snowflake` -> `obfs4`
    /// -> `meek_lite` -> `conjure`).
    pub fn begin_bridge_fetch(
        &mut self,
        transport_hint: Option<TorBridgeTransport>,
    ) -> Result<TorBridgeTransport, String> {
        let (transport, attempt) = match &self.state {
            BridgeDiscoveryState::CensoredFallback { .. }
            | BridgeDiscoveryState::Idle
            | BridgeDiscoveryState::Failed { .. } => {
                let tp = transport_hint
                    .or_else(|| self.preferred_transports.first().copied())
                    .unwrap_or(TorBridgeTransport::WebTunnel);
                (tp, 1)
            }
            BridgeDiscoveryState::FetchingBridges { transport, attempt } => {
                let next_tp = transport_hint.unwrap_or_else(|| {
                    let pos = self
                        .preferred_transports
                        .iter()
                        .position(|t| t == transport)
                        .unwrap_or(0);
                    self.preferred_transports[(pos + 1) % self.preferred_transports.len()]
                });
                (next_tp, attempt.saturating_add(1))
            }
            BridgeDiscoveryState::ProbingDirect { .. } => {
                return Err("cannot fetch bridges while direct probe is still running".into());
            }
            BridgeDiscoveryState::DirectConnected => {
                return Err("direct Tor connection already succeeded".into());
            }
            BridgeDiscoveryState::BridgesReady { .. } => {
                let tp = transport_hint
                    .or_else(|| self.preferred_transports.first().copied())
                    .unwrap_or(TorBridgeTransport::WebTunnel);
                (tp, 1)
            }
        };

        self.state = BridgeDiscoveryState::FetchingBridges { transport, attempt };
        Ok(transport)
    }

    /// Validates, classifies, deduplicates, and caches discovered bridge lines, transitioning to
    /// `BridgesReady` (or `Failed` if no valid bridge lines were supplied).
    pub fn install_discovered_bridges(
        &mut self,
        raw_lines: &[String],
        now_ms: u64,
    ) -> Result<Vec<CachedBridgeRecord>, String> {
        let mut installed = Vec::new();
        let mut seen = Vec::new();
        for raw in raw_lines {
            if let Ok((canonical, transport)) = classify_bridge_transport(raw) {
                if !seen.contains(&canonical) {
                    seen.push(canonical.clone());
                    installed.push(CachedBridgeRecord {
                        line: canonical,
                        transport,
                        added_at_ms: now_ms,
                        last_success_ms: None,
                    });
                    if installed.len() >= MAX_CACHED_BRIDGES {
                        break;
                    }
                }
            }
        }

        if installed.is_empty() {
            self.state = BridgeDiscoveryState::Failed {
                error: "no valid Tor bridge lines discovered".into(),
            };
            return Err("no valid Tor bridge lines discovered".into());
        }

        let active_transport = installed[0].transport;
        let bridge_count = installed.len();
        self.cached_bridges = installed.clone();
        self.cache_updated_at_ms = now_ms;
        self.state = BridgeDiscoveryState::BridgesReady {
            active_transport,
            bridge_count,
        };
        Ok(installed)
    }

    /// Records a successful connection using `line` so cached bridge freshness is preserved.
    pub fn mark_bridge_success(&mut self, line: &str, now_ms: u64) -> bool {
        let Ok((canonical, _)) = classify_bridge_transport(line) else {
            return false;
        };
        if let Some(rec) = self.cached_bridges.iter_mut().find(|b| b.line == canonical) {
            rec.last_success_ms = Some(now_ms);
            self.cache_updated_at_ms = now_ms;
            true
        } else {
            false
        }
    }

    /// Serializes the validated local bridge cache into a versioned JSON envelope.
    pub fn serialize_cache(&self, now_ms: u64) -> Result<String, String> {
        let updated_at_ms = if self.cache_updated_at_ms > 0 {
            self.cache_updated_at_ms
        } else {
            now_ms
        };
        let envelope = TorBridgeCacheEnvelope {
            version: BRIDGE_CACHE_VERSION,
            updated_at_ms,
            expires_at_ms: updated_at_ms.saturating_add(self.cache_ttl_ms),
            bridges: self.cached_bridges.clone(),
        };
        serde_json::to_string_pretty(&envelope)
            .map_err(|e| format!("failed to serialize Tor bridge cache: {e}"))
    }

    /// Parses, validates, and loads a serialized local bridge cache envelope.
    /// Rejects unsupported schema versions, expired caches, malformed bridge lines, and
    /// transport classification mismatches.
    pub fn load_and_validate_cache(
        &mut self,
        json_raw: &str,
        now_ms: u64,
    ) -> Result<usize, String> {
        let envelope: TorBridgeCacheEnvelope = serde_json::from_str(json_raw)
            .map_err(|e| format!("invalid Tor bridge cache JSON: {e}"))?;
        if envelope.version != BRIDGE_CACHE_VERSION {
            return Err(format!(
                "unsupported Tor bridge cache version {}",
                envelope.version
            ));
        }
        if envelope.updated_at_ms > envelope.expires_at_ms {
            return Err("invalid Tor bridge cache timestamps".into());
        }
        if envelope.expires_at_ms <= now_ms {
            return Err("Tor bridge cache has expired".into());
        }

        let mut validated = Vec::new();
        let mut seen = Vec::new();
        for rec in envelope.bridges {
            let (canonical, classified) = classify_bridge_transport(&rec.line)?;
            if classified != rec.transport {
                return Err(format!(
                    "bridge transport mismatch for '{}': declared {:?}, classified {:?}",
                    canonical, rec.transport, classified
                ));
            }
            if !seen.contains(&canonical) {
                seen.push(canonical.clone());
                validated.push(CachedBridgeRecord {
                    line: canonical,
                    transport: classified,
                    added_at_ms: rec.added_at_ms,
                    last_success_ms: rec.last_success_ms,
                });
                if validated.len() >= MAX_CACHED_BRIDGES {
                    break;
                }
            }
        }

        if validated.is_empty() {
            return Err("Tor bridge cache contains no valid bridges".into());
        }

        let active_transport = validated[0].transport;
        let count = validated.len();
        self.cached_bridges = validated;
        self.cache_updated_at_ms = envelope.updated_at_ms;
        self.state = BridgeDiscoveryState::BridgesReady {
            active_transport,
            bridge_count: count,
        };
        Ok(count)
    }

    pub fn save_cache_to_path(&self, path: &Path, now_ms: u64) -> Result<(), String> {
        let payload = self.serialize_cache(now_ms)?;
        aether_core::storage::write_bytes_atomic(path, payload.as_bytes())
            .map_err(|e| format!("failed to persist Tor bridge cache: {e}"))
    }

    pub fn load_cache_from_path(&mut self, path: &Path, now_ms: u64) -> Result<usize, String> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("failed to read Tor bridge cache: {e}"))?;
        self.load_and_validate_cache(&raw, now_ms)
    }
}

/// Manages the pure-Rust embedded Arti Tor client with lazy bootstrap, strict fail-closed behavior,
/// SSRF/LAN blocking, 100% remote exit-node DNS resolution, `.onion` v3 hidden services,
/// pluggable bridges, per-origin `IsolationToken` circuit isolation, and epoch-broadcast circuit
/// rotation that drops stale pooled Tor tunnels.
pub struct TorEngine {
    data_dir: PathBuf,
    client: RwLock<Option<Arc<TorClient<PreferredRuntime>>>>,
    isolation_tokens: RwLock<HashMap<String, IsolationToken>>,
    bootstrap_abort: Mutex<Option<(u64, AbortHandle)>>,
    cancel_tx: watch::Sender<u64>,
    circuit_epoch_tx: watch::Sender<u64>,
    circuit_generation: AtomicU64,
    bootstrap_percent: AtomicU8,
    ready: AtomicBool,
    bootstrapping: AtomicBool,
    shutdown_flag: AtomicBool,
    generation: AtomicU64,
    status_text: RwLock<String>,
    last_error: RwLock<Option<String>>,
    exit_country: RwLock<String>,
    bridges: RwLock<Vec<String>>,
    bridge_warnings: RwLock<Vec<BridgeLineError>>,
}

impl TorEngine {
    pub fn new(data_dir: PathBuf) -> Self {
        let (cancel_tx, _) = watch::channel(0u64);
        let (circuit_epoch_tx, _) = watch::channel(1u64);
        Self {
            data_dir,
            client: RwLock::new(None),
            isolation_tokens: RwLock::new(HashMap::new()),
            bootstrap_abort: Mutex::new(None),
            cancel_tx,
            circuit_epoch_tx,
            circuit_generation: AtomicU64::new(1),
            bootstrap_percent: AtomicU8::new(0),
            ready: AtomicBool::new(false),
            bootstrapping: AtomicBool::new(false),
            shutdown_flag: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            status_text: RwLock::new("Tor idle".into()),
            last_error: RwLock::new(None),
            exit_country: RwLock::new(String::new()),
            bridges: RwLock::new(Vec::new()),
            bridge_warnings: RwLock::new(Vec::new()),
        }
    }

    pub fn bridges(&self) -> Vec<String> {
        self.bridges.read().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn bridge_warnings(&self) -> Vec<BridgeLineError> {
        self.bridge_warnings
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    /// Parses and applies Tor bridge / pluggable transport lines, ignoring invalid lines
    /// gracefully and recording structured `BridgeLineError` warnings.
    /// Returns `(bridges_changed, warnings)`.
    pub fn set_bridges(&self, raw_lines: &[String]) -> (bool, Vec<BridgeLineError>) {
        let parsed = parse_tor_bridge_lines(raw_lines);
        if let Ok(mut warn_guard) = self.bridge_warnings.write() {
            *warn_guard = parsed.warnings.clone();
        }
        let changed = if let Ok(mut guard) = self.bridges.write() {
            if *guard == parsed.valid_lines {
                false
            } else {
                *guard = parsed.valid_lines;
                true
            }
        } else {
            false
        };
        if changed {
            self.abort_active_bootstrap();
            self.ready.store(false, Ordering::Release);
            self.bootstrapping.store(false, Ordering::Release);
            self.bootstrap_percent.store(0, Ordering::Release);
            if let Ok(mut client_guard) = self.client.write() {
                *client_guard = None;
            }
            self.rotate_circuit();
        }
        (changed, parsed.warnings)
    }

    pub fn exit_country(&self) -> String {
        self.exit_country
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    /// Validates and sets the preferred Tor exit node ISO 3166-1 alpha-2 country code (`""` = automatic).
    /// Returns an error if `raw` is non-empty and not a valid ISO country code.
    pub fn try_set_exit_country(&self, raw: &str) -> Result<bool, String> {
        let next = parse_exit_country(raw)?;
        let changed = if let Ok(mut guard) = self.exit_country.write() {
            if *guard == next {
                false
            } else {
                *guard = next;
                true
            }
        } else {
            false
        };
        if changed {
            self.rotate_circuit();
        }
        Ok(changed)
    }

    /// Sets the preferred Tor exit node ISO 3166-1 alpha-2 country code (`""` = automatic),
    /// clearing invalid inputs to `""` for backward compatibility.
    pub fn set_exit_country(&self, raw: &str) -> bool {
        let next = sanitize_exit_country(raw);
        let changed = if let Ok(mut guard) = self.exit_country.write() {
            if *guard == next {
                false
            } else {
                *guard = next;
                true
            }
        } else {
            false
        };
        if changed {
            self.rotate_circuit();
        }
        changed
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    pub fn circuit_generation(&self) -> u64 {
        self.circuit_generation.load(Ordering::Acquire)
    }

    pub fn subscribe_circuit_epoch(&self) -> watch::Receiver<u64> {
        self.circuit_epoch_tx.subscribe()
    }

    pub fn snapshot(&self) -> TorStateSnapshot {
        TorStateSnapshot {
            ready: self.ready.load(Ordering::Acquire),
            bootstrapping: self.bootstrapping.load(Ordering::Acquire),
            bootstrap_percent: self.bootstrap_percent.load(Ordering::Acquire),
            status_text: self
                .status_text
                .read()
                .map(|s| s.clone())
                .unwrap_or_else(|_| "Tor".into()),
            last_error: self.last_error.read().ok().and_then(|e| e.clone()),
            circuit_generation: self.circuit_generation.load(Ordering::Acquire),
        }
    }

    /// Rotates all per-origin `IsolationToken`s and broadcasts a new circuit epoch so active
    /// pooled Tor tunnels close immediately and subsequent requests build fresh Tor circuits.
    pub fn rotate_circuit(&self) -> u64 {
        if let Ok(mut guard) = self.isolation_tokens.write() {
            guard.clear();
        }
        let next = self.circuit_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.circuit_epoch_tx.send(next);
        next
    }

    /// Invalidates the cached `IsolationToken` for `host`'s registrable site domain so the
    /// next stream attempt builds a fresh Tor circuit instead of reusing a stalled or blocked exit.
    pub fn invalidate_isolation_host(&self, host: &str) {
        let key = normalize_isolation_host(host);
        if let Ok(mut guard) = self.isolation_tokens.write() {
            guard.remove(&key);
        }
    }

    /// Invalidates the cached `IsolationToken` for `(host, first_party)` using first-party
    /// isolation when `first_party` is valid, falling back to `host`'s registrable domain.
    pub fn invalidate_isolation_request(&self, host: &str, first_party: Option<&str>) {
        let key = effective_isolation_key(host, first_party);
        if let Ok(mut guard) = self.isolation_tokens.write() {
            guard.remove(&key);
        }
    }

    /// Returns the deterministic per-origin `IsolationToken` for `host`, allocating one if absent.
    pub fn isolation_token_for(&self, host: &str) -> IsolationToken {
        self.isolation_token_for_key(normalize_isolation_host(host))
    }

    /// Returns the `IsolationToken` scoped to `first_party` eTLD+1 when provided and valid,
    /// falling back to destination `host` eTLD+1 otherwise.
    pub fn isolation_token_for_request(
        &self,
        host: &str,
        first_party: Option<&str>,
    ) -> IsolationToken {
        self.isolation_token_for_key(effective_isolation_key(host, first_party))
    }

    fn isolation_token_for_key(&self, key: String) -> IsolationToken {
        if let Ok(guard) = self.isolation_tokens.read() {
            if let Some(&token) = guard.get(&key) {
                return token;
            }
        }
        if let Ok(mut guard) = self.isolation_tokens.write() {
            if let Some(&token) = guard.get(&key) {
                return token;
            }
            if guard.len() >= MAX_ISOLATION_ENTRIES {
                guard.clear();
            }
            let token = IsolationToken::new();
            guard.insert(key, token);
            return token;
        }
        IsolationToken::new()
    }

    /// Lazily initializes and bootstraps Arti on the provided Tokio runtime handle.
    /// - If already bootstrapped (e.g. waking from standby), restores `"Tor connected"` immediately.
    /// - If recovering from an earlier bootstrap error, drops any broken unready client first.
    /// - Safe to call multiple times; avoids starting duplicate bootstrap tasks.
    pub fn ensure_bootstrap(
        self: &Arc<Self>,
        handle: &tokio::runtime::Handle,
        on_change: Arc<dyn Fn() + Send + Sync>,
    ) {
        if self.shutdown_flag.load(Ordering::Acquire) {
            return;
        }
        if self.ready.load(Ordering::Acquire) {
            self.bootstrap_percent.store(100, Ordering::Release);
            if let Ok(mut err) = self.last_error.write() {
                *err = None;
            }
            if let Ok(mut txt) = self.status_text.write() {
                *txt = "Tor connected".into();
            }
            on_change();
            return;
        }
        if self.bootstrapping.swap(true, Ordering::AcqRel) {
            return;
        }

        // If a previous attempt ended in error while unready, discard the failed client instance
        // so Arti starts with a clean handle.
        let had_error = self
            .last_error
            .read()
            .ok()
            .and_then(|e| e.clone())
            .is_some();
        if had_error {
            if let Ok(mut guard) = self.client.write() {
                *guard = None;
            }
            self.bootstrap_percent.store(0, Ordering::Release);
        }

        let gen = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        if let Ok(mut err) = self.last_error.write() {
            *err = None;
        }
        if let Ok(mut txt) = self.status_text.write() {
            *txt = "Starting embedded Tor client...".into();
        }
        on_change();

        let engine = Arc::clone(self);
        handle.spawn(async move {
            let _boot_guard = BootstrappingGuard {
                engine: Arc::clone(&engine),
                gen,
            };
            engine.run_bootstrap(gen, on_change).await;
        });
    }

    async fn run_bootstrap(&self, gen: u64, on_change: Arc<dyn Fn() + Send + Sync>) {
        if self.is_stale_or_shutdown(gen) {
            return;
        }

        let existing_client = self.client.read().ok().and_then(|g| g.clone());
        let client = match existing_client {
            Some(c) => c,
            None => {
                let data_dir = self.data_dir.clone();
                let bridge_lines = self.bridges();
                let init_res = tokio::task::spawn_blocking(move || {
                    create_unbootstrapped_client_for(&data_dir, &bridge_lines)
                })
                .await
                .map_err(|e| format!("Tor initialization task panicked: {e}"))
                .and_then(|r| r);
                match init_res {
                    Ok(arc_c) => {
                        if self.is_stale_or_shutdown(gen) {
                            return;
                        }
                        if let Ok(mut guard) = self.client.write() {
                            if self.is_stale_or_shutdown(gen) {
                                return;
                            }
                            *guard = Some(Arc::clone(&arc_c));
                        }
                        arc_c
                    }
                    Err(err_msg) => {
                        self.record_error(gen, err_msg, &on_change);
                        return;
                    }
                }
            }
        };

        let mut events = client.bootstrap_events();
        let mut events_done = false;
        let client_for_boot = Arc::clone(&client);
        let bootstrap_fut = tokio::spawn(async move { client_for_boot.bootstrap().await });
        if let Ok(mut guard) = self.bootstrap_abort.lock() {
            *guard = Some((gen, bootstrap_fut.abort_handle()));
        }
        let mut cancel_rx = self.cancel_tx.subscribe();

        // Drain bootstrap status updates while bootstrap runs
        tokio::pin!(bootstrap_fut);
        let boot_result: Option<Result<(), String>>;

        loop {
            if self.is_stale_or_shutdown(gen) {
                bootstrap_fut.abort();
                self.clear_bootstrap_abort(gen);
                if self.shutdown_flag.load(Ordering::Acquire) {
                    self.bootstrapping.store(false, Ordering::Release);
                }
                return;
            }

            tokio::select! {
                res = &mut bootstrap_fut => {
                    self.clear_bootstrap_abort(gen);
                    boot_result = Some(match res {
                        Ok(Ok(())) => Ok(()),
                        Ok(Err(e)) => Err(format!("Tor bootstrap failed: {e}")),
                        Err(e) => Err(format!("Tor bootstrap task failed: {e}")),
                    });
                    break;
                }
                _ = wait_for_generation_cancel(&mut cancel_rx, gen) => {
                    bootstrap_fut.abort();
                    self.clear_bootstrap_abort(gen);
                    if self.shutdown_flag.load(Ordering::Acquire) {
                        self.bootstrapping.store(false, Ordering::Release);
                    }
                    return;
                }
                maybe_status = events.next(), if !events_done => {
                    match maybe_status {
                        Some(bs) => {
                            let raw_pct = (bs.as_frac().clamp(0.0, 1.0) * 100.0).round() as u8;
                            let pct = if bs.ready_for_traffic() { 100 } else { raw_pct.min(99) };
                            self.bootstrap_percent.store(pct, Ordering::Release);

                            if bs.ready_for_traffic() {
                                self.ready.store(true, Ordering::Release);
                                if let Ok(mut txt) = self.status_text.write() {
                                    *txt = "Tor connected".into();
                                }
                            } else if let Some(blockage) = bs.blocked() {
                                if let Ok(mut txt) = self.status_text.write() {
                                    *txt = format!("Connecting to Tor ({}%): {}", pct, blockage.kind());
                                }
                            } else if let Ok(mut txt) = self.status_text.write() {
                                let detail = bs.to_string();
                                let clean_detail = detail.trim();
                                if clean_detail.is_empty() {
                                    *txt = format!("Bootstrapping Tor ({pct}%)");
                                } else {
                                    *txt = format!("Bootstrapping Tor ({pct}%): {clean_detail}");
                                }
                            }
                            on_change();
                        }
                        None => {
                            events_done = true;
                        }
                    }
                }
            }
        }

        if self.is_stale_or_shutdown(gen) {
            return;
        }

        match boot_result {
            Some(Ok(())) => {
                self.bootstrap_percent.store(100, Ordering::Release);
                self.ready.store(true, Ordering::Release);
                self.bootstrapping.store(false, Ordering::Release);
                if let Ok(mut err) = self.last_error.write() {
                    *err = None;
                }
                if let Ok(mut txt) = self.status_text.write() {
                    *txt = "Tor connected".into();
                }
                on_change();
            }
            Some(Err(err_msg)) => {
                self.record_error(gen, err_msg, &on_change);
            }
            None => {
                self.bootstrapping.store(false, Ordering::Release);
            }
        }
    }

    fn record_error(&self, gen: u64, err_msg: String, on_change: &Arc<dyn Fn() + Send + Sync>) {
        if self.is_stale_or_shutdown(gen) {
            return;
        }
        self.ready.store(false, Ordering::Release);
        self.bootstrapping.store(false, Ordering::Release);
        if let Ok(mut err) = self.last_error.write() {
            *err = Some(err_msg);
        }
        if let Ok(mut txt) = self.status_text.write() {
            *txt = "Tor connection error".into();
        }
        on_change();
    }

    fn is_stale_or_shutdown(&self, gen: u64) -> bool {
        self.shutdown_flag.load(Ordering::Acquire) || self.generation.load(Ordering::Acquire) != gen
    }

    /// Connects strictly over Tor (`(host, port)` passed directly to Arti for 100% remote DNS).
    /// Fails closed if Tor is not bootstrapped or if the target violates SSRF/LAN policy.
    pub async fn connect(
        &self,
        host: &str,
        port: u16,
        block_lan_in_tor: bool,
    ) -> Result<DataStream, TorConnectError> {
        self.connect_with_first_party(host, port, block_lan_in_tor, None)
            .await
    }

    /// Connects strictly over Tor, isolating circuits by `first_party` eTLD+1 when supplied
    /// (e.g. from `X-Aether-First-Party`) and falling back to destination `host` eTLD+1.
    pub async fn connect_with_first_party(
        &self,
        host: &str,
        port: u16,
        block_lan_in_tor: bool,
        first_party: Option<&str>,
    ) -> Result<DataStream, TorConnectError> {
        // 1. Strict SSRF & target validation BEFORE touching Tor or network.
        if let Err(err) = validate_tor_target(host, port, block_lan_in_tor) {
            return match err {
                SecurityError::BlockedTarget(m) => Err(TorConnectError::BlockedTarget(m)),
                other => Err(TorConnectError::BlockedTarget(other.to_string())),
            };
        }

        // 2. Fail closed if Tor is not fully bootstrapped.
        if !self.ready.load(Ordering::Acquire) {
            return Err(TorConnectError::NotReady(
                "Tor circuit is not ready yet".into(),
            ));
        }

        let client = self
            .client
            .read()
            .ok()
            .and_then(|g| g.clone())
            .ok_or_else(|| TorConnectError::NotReady("Tor client unavailable".into()))?;

        let country_code = self.exit_country();
        let is_onion = is_onion_host(host);

        // 3. Pass `(host, port)` directly to Arti so DNS resolution happens remotely on exit node
        // (or over v3 onion rendezvous circuit for `.onion` hosts).
        // If an exit relay fails or times out on the first try, invalidate this site's cached
        // IsolationToken and retry once on a fresh Tor circuit.
        let mut last_err = None;
        for attempt in 0..2u8 {
            let token = self.isolation_token_for_request(host, first_party);
            let mut prefs = StreamPrefs::new();
            prefs.set_isolation(token);
            prefs.connect_to_onion_services(BoolOrAuto::Explicit(true));
            if !is_onion && !country_code.is_empty() {
                let cc = CountryCode::from_str(&country_code).map_err(|e| {
                    TorConnectError::ConnectFailed(format!(
                        "invalid Tor exit country code '{country_code}': {e}"
                    ))
                })?;
                prefs.exit_country(cc);
            }
            let allow_local = !block_lan_in_tor;
            prefs.connect_to_local_addrs(BoolOrAuto::Explicit(allow_local));
            prefs.resolve_local_addrs(BoolOrAuto::Explicit(allow_local));

            let per_attempt_timeout = if attempt == 0 {
                Duration::from_secs(15)
            } else {
                TOR_CONNECT_TIMEOUT
            };

            match tokio::time::timeout(
                per_attempt_timeout,
                client.connect_with_prefs((host, port), &prefs),
            )
            .await
            {
                Ok(Ok(stream)) => return Ok(stream),
                Ok(Err(e)) => {
                    last_err = Some(TorConnectError::ConnectFailed(format!(
                        "Tor connect failed: {e}"
                    )));
                    if attempt == 0 {
                        self.invalidate_isolation_request(host, first_party);
                    }
                }
                Err(_) => {
                    last_err = Some(TorConnectError::ConnectFailed(
                        "Tor stream connect timeout".into(),
                    ));
                    if attempt == 0 {
                        self.invalidate_isolation_request(host, first_party);
                    }
                }
            }
        }

        Err(last_err
            .unwrap_or_else(|| TorConnectError::ConnectFailed("Tor stream connect failed".into())))
    }

    fn clear_bootstrap_abort(&self, gen: u64) {
        if let Ok(mut guard) = self.bootstrap_abort.lock() {
            if matches!(guard.as_ref(), Some((g, _)) if *g == gen) {
                *guard = None;
            }
        }
    }

    fn abort_active_bootstrap(&self) {
        if let Ok(mut guard) = self.bootstrap_abort.lock() {
            if let Some((_, handle)) = guard.take() {
                handle.abort();
            }
        }
    }

    /// Transitions Tor engine to dormant/paused state when leaving Tor mode (without erasing cache).
    /// Immediately aborts any in-flight bootstrap task.
    pub fn pause(&self) {
        let next_gen = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.cancel_tx.send(next_gen);
        self.abort_active_bootstrap();
        self.bootstrapping.store(false, Ordering::Release);
        if let Ok(mut txt) = self.status_text.write() {
            if self.ready.load(Ordering::Acquire) {
                *txt = "Tor standby".into();
            } else {
                *txt = "Tor idle".into();
            }
        }
    }

    /// Permanently shuts down Tor engine, aborts any active bootstrap task, and drops any Arti client handle.
    pub fn shutdown(&self) {
        self.shutdown_flag.store(true, Ordering::Release);
        let next_gen = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.cancel_tx.send(next_gen);
        let next_circuit = self.circuit_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.circuit_epoch_tx.send(next_circuit);
        self.abort_active_bootstrap();
        self.ready.store(false, Ordering::Release);
        self.bootstrapping.store(false, Ordering::Release);
        self.bootstrap_percent.store(0, Ordering::Release);
        if let Ok(mut guard) = self.client.write() {
            *guard = None;
        }
    }
}

/// Builds an Arti `TorClientConfig` with strict local-address blocking, `.onion` v3 client
/// support enabled, and validated bridge / pluggable-transport entries wired in.
pub fn build_tor_client_config(
    data_dir: &Path,
    bridge_lines: &[String],
) -> Result<(TorClientConfig, ParsedBridges), String> {
    let (state_dir, cache_dir) = prepare_tor_dirs(data_dir).map_err(|e| e.to_string())?;

    let mut cfg_builder = TorClientConfigBuilder::from_directories(state_dir, cache_dir);
    // Default-deny local address connections & local DNS resolution in Arti config
    // (per-stream `StreamPrefs` overrides explicitly when `block_lan_in_tor == false`).
    cfg_builder
        .address_filter()
        .allow_local_addrs(false)
        .allow_resolving_local_addrs(false)
        .allow_onion_addrs(true);

    let parsed_bridges = parse_tor_bridge_lines(bridge_lines);
    if !parsed_bridges.builders.is_empty() {
        cfg_builder.bridges().enabled(BoolOrAuto::Explicit(true));
        for bridge_builder in &parsed_bridges.builders {
            cfg_builder.bridges().bridges().push(bridge_builder.clone());
        }
        for proto in &parsed_bridges.transports {
            if let Ok(pt_name) = proto.parse::<PtTransportName>() {
                let mut tc = TransportConfigBuilder::default();
                tc.protocols(vec![pt_name])
                    .path(CfgPath::new(default_pt_binary_for(proto).into()))
                    .run_on_startup(true);
                cfg_builder.bridges().transports().push(tc);
            }
        }
    } else {
        cfg_builder.bridges().enabled(BoolOrAuto::Auto);
    }

    let tor_config = cfg_builder
        .build()
        .map_err(|e| format!("failed to build Tor configuration: {e}"))?;

    Ok((tor_config, parsed_bridges))
}

fn create_unbootstrapped_client_for(
    data_dir: &Path,
    bridge_lines: &[String],
) -> Result<Arc<TorClient<PreferredRuntime>>, String> {
    let (tor_config, _) = build_tor_client_config(data_dir, bridge_lines)?;

    TorClient::builder()
        .config(tor_config)
        .bootstrap_behavior(BootstrapBehavior::Manual)
        .create_unbootstrapped()
        .map_err(|e| format!("failed to initialize Tor client: {e}"))
}

struct BootstrappingGuard {
    engine: Arc<TorEngine>,
    gen: u64,
}

impl Drop for BootstrappingGuard {
    fn drop(&mut self) {
        if self.engine.shutdown_flag.load(Ordering::Acquire)
            || self.engine.generation.load(Ordering::Acquire) == self.gen
        {
            self.engine.bootstrapping.store(false, Ordering::Release);
        }
    }
}

pub(crate) fn parse_exit_country(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let upper = trimmed.to_ascii_uppercase();
    if upper.len() != 2 || !upper.bytes().all(|b| b.is_ascii_alphabetic()) {
        return Err(format!(
            "Invalid Tor exit country code '{trimmed}': expected ISO 3166-1 alpha-2 code"
        ));
    }
    CountryCode::from_str(&upper)
        .map(|cc| cc.to_string())
        .map_err(|e| format!("Invalid Tor exit country code '{trimmed}': {e}"))
}

fn sanitize_exit_country(raw: &str) -> String {
    parse_exit_country(raw).unwrap_or_default()
}

/// Normalizes a hostname (or URL / `host:port`) to its registrable site domain (eTLD+1) so
/// subdomains belonging to the same site share the SAME Tor circuit and exit IP.
fn normalize_isolation_host(host: &str) -> String {
    let trimmed = host.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let host_part = if trimmed.contains("://") {
        match url::Url::parse(trimmed) {
            Ok(u) => u.host_str().unwrap_or("").to_string(),
            Err(_) => return String::new(),
        }
    } else if let Some(rest) = trimmed.strip_prefix('[') {
        match rest.find(']') {
            Some(end) => rest[..end].to_string(),
            None => trimmed.to_string(),
        }
    } else if let Some((h, p)) = trimmed.rsplit_once(':') {
        if !h.contains(':') && !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) {
            h.to_string()
        } else {
            trimmed.to_string()
        }
    } else {
        trimmed.to_string()
    };
    let cleaned = host_part
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if cleaned.is_empty() || cleaned.parse::<IpAddr>().is_ok() {
        return cleaned;
    }
    aether_core::net::registrable_domain(&cleaned).unwrap_or(cleaned)
}

fn effective_isolation_key(dest_host: &str, first_party: Option<&str>) -> String {
    if let Some(fp_raw) = first_party {
        let norm_fp = normalize_isolation_host(fp_raw);
        if !norm_fp.is_empty() && (norm_fp.parse::<IpAddr>().is_ok() || is_valid_hostname(&norm_fp))
        {
            return norm_fp;
        }
    }
    normalize_isolation_host(dest_host)
}

async fn wait_for_generation_cancel(rx: &mut watch::Receiver<u64>, current_gen: u64) {
    while *rx.borrow() <= current_gen {
        if rx.changed().await.is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_origin_isolation_tokens_isolate_sites_and_rotate_with_epoch_broadcast() {
        let dir = std::env::temp_dir().join(format!("aether-tor-iso-{}", std::process::id()));
        let engine = TorEngine::new(dir);
        let rx = engine.subscribe_circuit_epoch();
        assert_eq!(*rx.borrow(), 1);
        assert_eq!(engine.circuit_generation(), 1);

        let tok_a1 = engine.isolation_token_for("alpha.example");
        let tok_a2 = engine.isolation_token_for("ALPHA.EXAMPLE.");
        let tok_sub = engine.isolation_token_for("api.kick.com");
        let tok_root = engine.isolation_token_for("kick.com");
        let tok_files = engine.isolation_token_for("files.kick.com");
        let tok_b = engine.isolation_token_for("beta.example");

        assert_eq!(tok_a1, tok_a2);
        assert_eq!(tok_root, tok_sub);
        assert_eq!(tok_root, tok_files);
        assert_ne!(tok_a1, tok_b);
        assert_ne!(tok_root, tok_b);

        let next_gen = engine.rotate_circuit();
        assert_eq!(next_gen, 2);
        assert_eq!(engine.circuit_generation(), 2);
        assert_eq!(*rx.borrow(), 2);
        let tok_a_after = engine.isolation_token_for("alpha.example");
        assert_ne!(tok_a1, tok_a_after);

        // Invalidating one host rotates only its eTLD+1 site circuit, leaving others intact.
        let tok_kick_before = engine.isolation_token_for("kick.com");
        let tok_other_before = engine.isolation_token_for("example.com");
        engine.invalidate_isolation_host("api.kick.com");
        assert_ne!(engine.isolation_token_for("kick.com"), tok_kick_before);
        assert_eq!(engine.isolation_token_for("example.com"), tok_other_before);

        assert!(engine.set_exit_country("ca"));
        assert_eq!(engine.exit_country(), "CA");
        assert_eq!(engine.circuit_generation(), 3);
        assert!(!engine.set_exit_country("CA"));
        assert!(engine.set_exit_country("invalid-country"));
        assert_eq!(engine.exit_country(), "");
        assert_eq!(engine.circuit_generation(), 4);

        // Multi-tenant PaaS suffixes must isolate distinct tenants onto separate Tor circuits
        let gh_alice = engine.isolation_token_for("alice.github.io");
        let gh_bob = engine.isolation_token_for("bob.github.io");
        assert_ne!(gh_alice, gh_bob);
        let s3_a = engine.isolation_token_for("bucket1.s3.amazonaws.com");
        let s3_b = engine.isolation_token_for("bucket2.s3.amazonaws.com");
        assert_ne!(s3_a, s3_b);
    }

    #[tokio::test]
    async fn pause_and_shutdown_abort_active_bootstrap_handle() {
        let dir = std::env::temp_dir().join(format!("aether-tor-abort-{}", std::process::id()));
        let engine = TorEngine::new(dir);

        let handle = tokio::spawn(async {
            tokio::time::sleep(Duration::from_secs(60)).await;
        });
        {
            let mut guard = engine.bootstrap_abort.lock().unwrap();
            *guard = Some((0, handle.abort_handle()));
        }
        engine.pause();
        let res = handle.await;
        assert!(res.is_err() && res.unwrap_err().is_cancelled());

        let handle2 = tokio::spawn(async {
            tokio::time::sleep(Duration::from_secs(60)).await;
        });
        {
            let mut guard = engine.bootstrap_abort.lock().unwrap();
            *guard = Some((0, handle2.abort_handle()));
        }
        engine.shutdown();
        let res2 = handle2.await;
        assert!(res2.is_err() && res2.unwrap_err().is_cancelled());
    }

    #[tokio::test]
    async fn standby_tor_restores_connected_status_when_resumed() {
        let dir = std::env::temp_dir().join(format!("aether-tor-standby-{}", std::process::id()));
        let engine = Arc::new(TorEngine::new(dir));
        engine.ready.store(true, Ordering::Release);
        engine.bootstrap_percent.store(100, Ordering::Release);
        engine.pause();
        assert_eq!(engine.snapshot().status_text, "Tor standby");

        let notified = Arc::new(AtomicBool::new(false));
        let notified_cb = Arc::clone(&notified);
        engine.ensure_bootstrap(
            &tokio::runtime::Handle::current(),
            Arc::new(move || {
                notified_cb.store(true, Ordering::Release);
            }),
        );
        assert!(notified.load(Ordering::Acquire));
        assert_eq!(engine.snapshot().status_text, "Tor connected");
        assert_eq!(engine.snapshot().bootstrap_percent, 100);
    }

    #[test]
    fn exit_country_rejects_invalid_iso_codes_and_bootstrapping_guard_resets_on_drop() {
        let dir = std::env::temp_dir().join(format!("aether-tor-cc-{}", std::process::id()));
        let engine = Arc::new(TorEngine::new(dir));

        assert!(engine.try_set_exit_country("de").unwrap());
        assert_eq!(engine.exit_country(), "DE");
        assert!(engine.try_set_exit_country("USA").is_err());
        assert!(engine.try_set_exit_country("12").is_err());
        assert!(engine.try_set_exit_country("invalid").is_err());
        // Invalid call must not clobber existing valid exit country
        assert_eq!(engine.exit_country(), "DE");
        assert!(engine.try_set_exit_country("").unwrap());
        assert_eq!(engine.exit_country(), "");

        let gen = engine.generation.load(Ordering::Acquire);
        engine.bootstrapping.store(true, Ordering::Release);
        {
            let _guard = BootstrappingGuard {
                engine: Arc::clone(&engine),
                gen,
            };
            assert!(engine.bootstrapping.load(Ordering::Acquire));
        }
        assert!(!engine.bootstrapping.load(Ordering::Acquire));
    }

    #[test]
    fn first_party_isolation_scopes_circuits_by_top_site_with_dest_fallback() {
        let dir = std::env::temp_dir().join(format!("aether-tor-fpi-{}", std::process::id()));
        let engine = TorEngine::new(dir);

        // Same third-party CDN under two different first-party sites gets distinct Tor circuits
        let tok_site_a =
            engine.isolation_token_for_request("cdn.jsdelivr.net", Some("https://site-a.com/app"));
        let tok_site_b = engine.isolation_token_for_request("cdn.jsdelivr.net", Some("site-b.com"));
        assert_ne!(tok_site_a, tok_site_b);

        // Different third-party hosts under the same first-party site share one Tor circuit
        let tok_api_on_a =
            engine.isolation_token_for_request("api.metrics.org", Some("sub.site-a.com:8443"));
        assert_eq!(tok_site_a, tok_api_on_a);

        // Missing or invalid first-party header falls back cleanly to destination eTLD+1
        let tok_dest_only = engine.isolation_token_for_request("api.example.org", None);
        let tok_dest_empty = engine.isolation_token_for_request("www.example.org", Some("   "));
        let tok_dest_invalid =
            engine.isolation_token_for_request("static.example.org", Some("not a host!"));
        assert_eq!(tok_dest_only, tok_dest_empty);
        assert_eq!(tok_dest_only, tok_dest_invalid);
    }

    #[test]
    fn bridge_discovery_classifies_all_transports_and_validates_cache() {
        let obfs4 = "Bridge obfs4 192.0.2.10:443 AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA cert=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA iat-mode=0";
        let webtunnel = "Bridge webtunnel 192.0.2.11:443 BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB url=https://bridge.example.net/secret";
        let snowflake = "Bridge snowflake 192.0.2.3:80 CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC fingerprint=CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC url=https://snowflake-broker.torproject.net.global.prod.fastly.net/ front=cdn.sstatic.net ice=stun:stun.l.google.com:19302";
        let meek = "Bridge meek_lite 192.0.2.4:443 DDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDD url=https://meek.azureedge.net/ front=ajax.aspnetcdn.com";
        let conjure = "Bridge conjure 192.0.2.5:443 EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE fronts=cdn.example.com";

        assert_eq!(
            classify_bridge_transport(obfs4).unwrap().1,
            TorBridgeTransport::Obfs4
        );
        assert_eq!(
            classify_bridge_transport(webtunnel).unwrap().1,
            TorBridgeTransport::WebTunnel
        );
        assert_eq!(
            classify_bridge_transport(snowflake).unwrap().1,
            TorBridgeTransport::Snowflake
        );
        assert_eq!(
            classify_bridge_transport(meek).unwrap().1,
            TorBridgeTransport::MeekLite
        );
        assert_eq!(
            classify_bridge_transport(conjure).unwrap().1,
            TorBridgeTransport::Conjure
        );
        assert!(classify_bridge_transport("Bridge obfs4 bad\x07line").is_err());

        // State machine: probe -> stall -> censored fallback -> fetch -> install -> cache roundtrip
        let mut discovery = TorBridgeDiscovery::new().with_probe_thresholds(5_000, 25, 60_000);
        assert!(matches!(
            discovery.start_probe(1_000),
            BridgeDiscoveryState::ProbingDirect {
                started_at_ms: 1_000
            }
        ));
        // Before timeout: stays probing
        assert!(matches!(
            discovery.record_probe_progress(10, 4_000),
            BridgeDiscoveryState::ProbingDirect { .. }
        ));
        // Past 5s timeout with <25% progress: triggers CensoredFallback
        assert!(matches!(
            discovery.record_probe_progress(10, 6_500),
            BridgeDiscoveryState::CensoredFallback { .. }
        ));

        let next_tp = discovery.begin_bridge_fetch(None).unwrap();
        assert_eq!(next_tp, TorBridgeTransport::WebTunnel);
        let fallback_tp = discovery.begin_bridge_fetch(None).unwrap();
        assert_eq!(fallback_tp, TorBridgeTransport::Snowflake);

        let installed = discovery
            .install_discovered_bridges(
                &[
                    webtunnel.into(),
                    obfs4.into(),
                    snowflake.into(),
                    "invalid-garbage-line".into(),
                ],
                7_000,
            )
            .unwrap();
        assert_eq!(installed.len(), 3);
        assert!(matches!(
            discovery.state(),
            BridgeDiscoveryState::BridgesReady {
                active_transport: TorBridgeTransport::WebTunnel,
                bridge_count: 3
            }
        ));
        assert!(discovery.mark_bridge_success(obfs4, 7_500));

        let serialized = discovery.serialize_cache(7_500).unwrap();
        let mut reloaded = TorBridgeDiscovery::new();
        assert_eq!(
            reloaded
                .load_and_validate_cache(&serialized, 8_000)
                .unwrap(),
            3
        );
        assert_eq!(
            reloaded.cached_bridges_for(TorBridgeTransport::Obfs4).len(),
            1
        );

        // Expired cache rejected
        let mut expired = TorBridgeDiscovery::new();
        assert!(expired
            .load_and_validate_cache(&serialized, 100_000)
            .is_err());

        // Tampered transport classification rejected
        let mut tampered_val: serde_json::Value = serde_json::from_str(&serialized).unwrap();
        tampered_val["bridges"][0]["transport"] = serde_json::json!("conjure");
        let mut mismatched = TorBridgeDiscovery::new();
        assert!(mismatched
            .load_and_validate_cache(&tampered_val.to_string(), 8_000)
            .is_err());
    }
}
