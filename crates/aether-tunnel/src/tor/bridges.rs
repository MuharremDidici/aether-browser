use std::path::Path;
use std::str::FromStr;

use arti_client::config::BridgeConfigBuilder;
use serde::{Deserialize, Serialize};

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

pub(super) fn default_pt_binary_for(transport: &str) -> &'static str {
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
