mod bootstrap;
mod bridges;
mod isolation;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use arti_client::config::pt::TransportConfigBuilder;
use arti_client::config::{
    BoolOrAuto, CfgPath, PtTransportName, TorClientConfig, TorClientConfigBuilder,
};
use arti_client::{
    BootstrapBehavior, CountryCode, DataStream, IsolationToken, StreamPrefs, TorClient,
};
use tokio::sync::watch;
use tokio::task::AbortHandle;
use tor_rtcompat::PreferredRuntime;

pub(crate) use self::bridges::sanitize_bridge_lines;
pub use self::bridges::{
    classify_bridge_transport, parse_tor_bridge_lines, resolve_pt_binary_path,
    resolve_pt_binary_path_with_verifier, sha256_file_hex, verify_pt_binary_file,
    verify_pt_binary_with_policy, BridgeDiscoveryState, BridgeLineError, CachedBridgeRecord,
    ParsedBridges, TorBridgeCacheEnvelope, TorBridgeDiscovery, TorBridgeTransport,
    BRIDGE_CACHE_VERSION, DEFAULT_BRIDGE_CACHE_TTL_MS, DEFAULT_DIRECT_PROBE_TIMEOUT_MS,
    DEFAULT_STALL_BOOTSTRAP_PCT,
};
pub(crate) use self::isolation::parse_exit_country;
use self::isolation::{
    composite_isolation_key, normalize_isolation_host, resolve_exit_country, sanitize_exit_country,
};
pub use crate::security::is_onion_supported;
use crate::security::{is_onion_host, prepare_tor_dirs, validate_tor_target, SecurityError};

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

/// Manages the pure-Rust embedded Arti Tor client with lazy bootstrap, strict fail-closed behavior,
/// SSRF/LAN blocking, 100% remote exit-node DNS resolution, `.onion` v3 hidden services,
/// pluggable bridges, per-origin `IsolationToken` circuit isolation, and epoch-broadcast circuit
/// rotation that drops stale pooled Tor tunnels.
pub struct TorEngine {
    data_dir: PathBuf,
    client: RwLock<Option<Arc<TorClient<PreferredRuntime>>>>,
    isolation_tokens: RwLock<HashMap<(Option<String>, String), IsolationToken>>,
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
    pinned_pt_handles: Mutex<Vec<std::fs::File>>,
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
            pinned_pt_handles: Mutex::new(Vec::new()),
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
            if let Ok(mut handles) = self.pinned_pt_handles.lock() {
                handles.clear();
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
        let key = (None, normalize_isolation_host(host));
        if let Ok(mut guard) = self.isolation_tokens.write() {
            guard.remove(&key);
        }
    }

    /// Invalidates the cached `IsolationToken` for `(host, first_party)` using first-party
    /// isolation when `first_party` is valid, falling back to `host`'s registrable domain.
    pub fn invalidate_isolation_request(&self, host: &str, first_party: Option<&str>) {
        self.invalidate_isolation_request_for_workspace(host, first_party, None);
    }

    /// Invalidates the cached `IsolationToken` scoped to `(workspace_key, site_host)`.
    pub fn invalidate_isolation_request_for_workspace(
        &self,
        host: &str,
        first_party: Option<&str>,
        workspace_key: Option<&str>,
    ) {
        let key = composite_isolation_key(workspace_key, host, first_party);
        if let Ok(mut guard) = self.isolation_tokens.write() {
            guard.remove(&key);
        }
    }

    /// Returns the deterministic per-origin `IsolationToken` for `host`, allocating one if absent.
    pub fn isolation_token_for(&self, host: &str) -> IsolationToken {
        self.isolation_token_for_key((None, normalize_isolation_host(host)))
    }

    /// Returns the `IsolationToken` scoped to `first_party` eTLD+1 when provided and valid,
    /// falling back to destination `host` eTLD+1 otherwise.
    pub fn isolation_token_for_request(
        &self,
        host: &str,
        first_party: Option<&str>,
    ) -> IsolationToken {
        self.isolation_token_for_request_in_workspace(host, first_party, None)
    }

    /// Returns the `IsolationToken` scoped jointly to `(workspace_key, first_party_or_host)`
    /// without mutating the hostname string passed into URL parsing or `registrable_domain()`.
    pub fn isolation_token_for_request_in_workspace(
        &self,
        host: &str,
        first_party: Option<&str>,
        workspace_key: Option<&str>,
    ) -> IsolationToken {
        self.isolation_token_for_key(composite_isolation_key(workspace_key, host, first_party))
    }

    fn isolation_token_for_key(&self, key: (Option<String>, String)) -> IsolationToken {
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
                // Evict a bounded quarter of entries rather than wiping all active circuit tokens.
                let evict_count = (MAX_ISOLATION_ENTRIES / 4).max(1);
                let to_remove: Vec<(Option<String>, String)> =
                    guard.keys().take(evict_count).cloned().collect();
                for k in to_remove {
                    guard.remove(&k);
                }
            }
            let token = IsolationToken::new();
            guard.insert(key, token);
            return token;
        }
        IsolationToken::new()
    }

    /// Connects strictly over Tor (`(host, port)` passed directly to Arti for 100% remote DNS).
    /// Fails closed if Tor is not bootstrapped or if the target violates SSRF/LAN policy.
    pub async fn connect(
        &self,
        host: &str,
        port: u16,
        block_lan_in_tor: bool,
    ) -> Result<DataStream, TorConnectError> {
        self.connect_with_first_party_and_workspace(host, port, block_lan_in_tor, None, None, None)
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
        self.connect_with_first_party_and_workspace(
            host,
            port,
            block_lan_in_tor,
            first_party,
            None,
            None,
        )
        .await
    }

    /// Connects strictly over Tor, isolating circuits jointly by `(workspace_key, site_host)`
    /// and honoring a non-empty per-workspace `exit_country_override` over the global country.
    pub async fn connect_with_first_party_and_workspace(
        &self,
        host: &str,
        port: u16,
        block_lan_in_tor: bool,
        first_party: Option<&str>,
        workspace_key: Option<&str>,
        exit_country_override: Option<&str>,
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

        let country_code = resolve_exit_country(&self.exit_country(), exit_country_override)
            .map_err(TorConnectError::ConnectFailed)?;
        let is_onion = is_onion_host(host);

        // 3. Pass `(host, port)` directly to Arti so DNS resolution happens remotely on exit node
        // (or over v3 onion rendezvous circuit for `.onion` hosts).
        // If an exit relay fails or times out on the first try, invalidate this site's cached
        // IsolationToken and retry once on a fresh Tor circuit.
        let mut last_err = None;
        for attempt in 0..2u8 {
            let token =
                self.isolation_token_for_request_in_workspace(host, first_party, workspace_key);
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
                        self.invalidate_isolation_request_for_workspace(
                            host,
                            first_party,
                            workspace_key,
                        );
                    }
                }
                Err(_) => {
                    last_err = Some(TorConnectError::ConnectFailed(
                        "Tor stream connect timeout".into(),
                    ));
                    if attempt == 0 {
                        self.invalidate_isolation_request_for_workspace(
                            host,
                            first_party,
                            workspace_key,
                        );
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
        if let Ok(mut handles) = self.pinned_pt_handles.lock() {
            handles.clear();
        }
    }
}

/// Builds an Arti `TorClientConfig` with strict local-address blocking, `.onion` v3 client
/// support enabled, and validated bridge / pluggable-transport entries wired in.
pub fn build_tor_client_config(
    data_dir: &Path,
    bridge_lines: &[String],
) -> Result<(TorClientConfig, ParsedBridges), String> {
    build_tor_client_config_pinned(data_dir, bridge_lines)
        .map(|(cfg, parsed, _handles)| (cfg, parsed))
}

fn build_tor_client_config_pinned(
    data_dir: &Path,
    bridge_lines: &[String],
) -> Result<(TorClientConfig, ParsedBridges, Vec<std::fs::File>), String> {
    let (state_dir, cache_dir) = prepare_tor_dirs(data_dir).map_err(|e| e.to_string())?;

    let mut cfg_builder = TorClientConfigBuilder::from_directories(state_dir, cache_dir);
    cfg_builder
        .address_filter()
        .allow_local_addrs(false)
        .allow_resolving_local_addrs(false)
        .allow_onion_addrs(true);

    let parsed_bridges = parse_tor_bridge_lines(bridge_lines);
    let mut pinned_handles = Vec::new();
    if !parsed_bridges.builders.is_empty() {
        cfg_builder.bridges().enabled(BoolOrAuto::Explicit(true));
        for bridge_builder in &parsed_bridges.builders {
            cfg_builder.bridges().bridges().push(bridge_builder.clone());
        }
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf));
        for proto in &parsed_bridges.transports {
            let pt_name = proto
                .parse::<PtTransportName>()
                .map_err(|e| format!("invalid Tor pluggable transport '{proto}': {e}"))?;
            let verified = bridges::resolve_pt_binary_path_pinned_with_verifier(
                data_dir,
                exe_dir.as_deref(),
                proto,
                |path, file| bridges::verify_pt_binary_with_policy_handle(file, path, proto),
            )?;
            let (pt_path, handle) = verified.into_parts();
            pinned_handles.push(handle);
            let mut tc = TransportConfigBuilder::default();
            tc.protocols(vec![pt_name])
                .path(CfgPath::new_literal(pt_path))
                .run_on_startup(true);
            cfg_builder.bridges().transports().push(tc);
        }
    } else {
        cfg_builder.bridges().enabled(BoolOrAuto::Auto);
    }

    let tor_config = cfg_builder
        .build()
        .map_err(|e| format!("failed to build Tor configuration: {e}"))?;

    Ok((tor_config, parsed_bridges, pinned_handles))
}

/// Variant of [`build_tor_client_config`] accepting a caller-supplied pluggable-transport
/// binary verifier hook (pinned SHA-256, Authenticode, or platform policy).
pub fn build_tor_client_config_with_verifier<F>(
    data_dir: &Path,
    bridge_lines: &[String],
    verifier: F,
) -> Result<(TorClientConfig, ParsedBridges), String>
where
    F: Fn(&Path, &str) -> Result<(), String>,
{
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
    let mut pinned_handles = Vec::new();
    if !parsed_bridges.builders.is_empty() {
        cfg_builder.bridges().enabled(BoolOrAuto::Explicit(true));
        for bridge_builder in &parsed_bridges.builders {
            cfg_builder.bridges().bridges().push(bridge_builder.clone());
        }
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf));
        for proto in &parsed_bridges.transports {
            let pt_name = proto
                .parse::<PtTransportName>()
                .map_err(|e| format!("invalid Tor pluggable transport '{proto}': {e}"))?;
            let verified = bridges::resolve_pt_binary_path_pinned_with_verifier(
                data_dir,
                exe_dir.as_deref(),
                proto,
                |path, _file| verifier(path, proto),
            )?;
            let (pt_path, handle) = verified.into_parts();
            pinned_handles.push(handle);
            let mut tc = TransportConfigBuilder::default();
            tc.protocols(vec![pt_name])
                .path(CfgPath::new_literal(pt_path))
                .run_on_startup(true);
            cfg_builder.bridges().transports().push(tc);
        }
    } else {
        cfg_builder.bridges().enabled(BoolOrAuto::Auto);
    }

    let tor_config = cfg_builder
        .build()
        .map_err(|e| format!("failed to build Tor configuration: {e}"))?;
    drop(pinned_handles);

    Ok((tor_config, parsed_bridges))
}

fn create_unbootstrapped_client_for(
    data_dir: &Path,
    bridge_lines: &[String],
) -> Result<(Arc<TorClient<PreferredRuntime>>, Vec<std::fs::File>), String> {
    let (tor_config, _, pinned_handles) = build_tor_client_config_pinned(data_dir, bridge_lines)?;

    let client = TorClient::builder()
        .config(tor_config)
        .bootstrap_behavior(BootstrapBehavior::Manual)
        .create_unbootstrapped()
        .map_err(|e| format!("failed to initialize Tor client: {e}"))?;
    Ok((client, pinned_handles))
}
