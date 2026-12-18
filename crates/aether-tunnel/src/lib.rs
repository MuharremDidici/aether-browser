pub mod doh;
pub mod dpi;
pub mod lanes;
pub mod proxy;
pub mod security;
pub mod tor;
pub mod upstream;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;
use tokio::sync::watch;

use crate::doh::{
    build_strict_tls_connector, decode_chunked_body, ensure_rustls_ring_provider, DohResolver,
    IncrementalChunkedTracker,
};
use crate::proxy::{
    bind_std_loopback_listener, spawn_listener_accept_loop, spawn_standby_port_adoption,
    ProxySharedState,
};
use crate::tor::{TorEngine, TOR_ENGINE_ID};
use crate::upstream::{
    connect_via_upstream, parse_upstream_proxy_url, sanitize_upstream_proxy_url,
};

pub use crate::lanes::{
    WebRtcIpPolicy, WorkspaceLaneRouter, WorkspaceRouteMode, WorkspaceRoutePolicy,
};
pub use crate::proxy::DEFAULT_PREFERRED_PROXY_PORT;
pub use crate::security::is_onion_supported;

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

fn build_status(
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

struct TunnelRuntimeSlot {
    runtime: Mutex<Option<tokio::runtime::Runtime>>,
    rt_handle: OnceLock<tokio::runtime::Handle>,
    pending_listener: Mutex<Option<std::net::TcpListener>>,
    preferred_port: Option<u16>,
    proxy_port: Arc<AtomicU16>,
    lazy_dormant: AtomicBool,
    boot_lock: Mutex<()>,
    state: Arc<ProxySharedState>,
    shutdown_tx: watch::Sender<bool>,
    shutdown_called: Arc<AtomicBool>,
    last_error: Arc<RwLock<Option<String>>>,
}

impl TunnelRuntimeSlot {
    /// Lazily binds the loopback listener (if not yet bound) and builds the 4-worker Tokio runtime.
    fn ensure_runtime_handle(&self) -> Result<tokio::runtime::Handle, String> {
        if self.shutdown_called.load(Ordering::Acquire) {
            return Err("tunnel manager has been shut down".into());
        }
        if let Some(handle) = self.rt_handle.get() {
            return Ok(handle.clone());
        }
        let _boot_guard = self.boot_lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.shutdown_called.load(Ordering::Acquire) {
            return Err("tunnel manager has been shut down".into());
        }
        if let Some(handle) = self.rt_handle.get() {
            return Ok(handle.clone());
        }

        let std_listener = {
            let mut guard = self
                .pending_listener
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            match guard.take() {
                Some(l) => l,
                None => {
                    let (listener, bound_port) = bind_std_loopback_listener(self.preferred_port)?;
                    self.proxy_port.store(bound_port, Ordering::Release);
                    self.state
                        .local_proxy_port
                        .store(bound_port, Ordering::Release);
                    self.state.add_bound_proxy_port(bound_port);
                    listener
                }
            }
        };

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("aether-tunnel")
            .enable_all()
            .build()
            .map_err(|e| format!("failed to build tunnel async runtime: {e}"))?;

        let handle = runtime.handle().clone();
        {
            let _enter = handle.enter();
            match tokio::net::TcpListener::from_std(std_listener) {
                Ok(listener) => {
                    spawn_listener_accept_loop(
                        listener,
                        Arc::clone(&self.state),
                        self.shutdown_tx.subscribe(),
                    );
                }
                Err(err) => {
                    if let Ok(mut e) = self.last_error.write() {
                        *e = Some(format!("failed to adopt loopback proxy listener: {err}"));
                    }
                }
            }
        }

        let _ = self.rt_handle.set(handle.clone());
        self.lazy_dormant.store(false, Ordering::Release);
        *self.runtime.lock().unwrap_or_else(|e| e.into_inner()) = Some(runtime);
        Ok(handle)
    }

    fn shutdown(&self) {
        let _boot_guard = self.boot_lock.lock().unwrap_or_else(|e| e.into_inner());
        let _ = self
            .pending_listener
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(rt) = self
            .runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            rt.shutdown_timeout(Duration::from_millis(300));
        }
    }
}

struct StartOptions {
    data_dir: std::path::PathBuf,
    initial_mode: TunnelMode,
    initial_config: TunnelRuntimeConfig,
    doh_provider: String,
    doh_custom_url: String,
    on_status_cb: StatusCallback,
    preferred_port: Option<u16>,
    lazy_off: bool,
}

/// Owns the local loopback HTTP/1.1 switchboard proxy runtime, Bootstrapped DoH resolver,
/// DPI engine, and embedded Arti Tor engine.
pub struct TunnelManager {
    slot: Arc<TunnelRuntimeSlot>,
    state: Arc<ProxySharedState>,
    lane_router: Arc<WorkspaceLaneRouter>,
    proxy_port: Arc<AtomicU16>,
    shutdown_tx: watch::Sender<bool>,
    shutdown_called: Arc<AtomicBool>,
    on_status_cb: StatusCallback,
    last_error: Arc<RwLock<Option<String>>>,
}

impl TunnelManager {
    /// Starts the local loopback proxy on `127.0.0.1:0` and initializes the tunnel engine.
    /// Tor is bootstrapped lazily only when `initial_mode == TunnelMode::Tor` or when `set_mode(Tor)` is called.
    pub fn start(
        data_dir: impl AsRef<Path>,
        initial_mode: TunnelMode,
        initial_config: TunnelRuntimeConfig,
        doh_provider: impl Into<String>,
        doh_custom_url: impl Into<String>,
        on_status_cb: StatusCallback,
    ) -> Result<Self, String> {
        Self::start_with_preferred_port(
            data_dir,
            initial_mode,
            initial_config,
            doh_provider,
            doh_custom_url,
            on_status_cb,
            None,
        )
    }

    /// Initializes the tunnel manager strictly in `TunnelMode::Off` with **0** background
    /// Tokio runtime threads, **0** Tor tasks, and **0** DoH loops until a non-Off tunnel mode
    /// (`Doh`, `FastDpi`, `Tor`, or `Proxy`) is activated.
    pub fn start_lazy_off(
        data_dir: impl AsRef<Path>,
        initial_config: TunnelRuntimeConfig,
        doh_provider: impl Into<String>,
        doh_custom_url: impl Into<String>,
        on_status_cb: StatusCallback,
    ) -> Result<Self, String> {
        Self::start_lazy_off_with_preferred_port(
            data_dir,
            initial_config,
            doh_provider,
            doh_custom_url,
            on_status_cb,
            None,
        )
    }

    /// Variant of `start_lazy_off` that reserves `preferred_port` once a non-Off mode activates.
    pub fn start_lazy_off_with_preferred_port(
        data_dir: impl AsRef<Path>,
        initial_config: TunnelRuntimeConfig,
        doh_provider: impl Into<String>,
        doh_custom_url: impl Into<String>,
        on_status_cb: StatusCallback,
        preferred_port: Option<u16>,
    ) -> Result<Self, String> {
        Self::start_internal(StartOptions {
            data_dir: data_dir.as_ref().to_path_buf(),
            initial_mode: TunnelMode::Off,
            initial_config,
            doh_provider: doh_provider.into(),
            doh_custom_url: doh_custom_url.into(),
            on_status_cb,
            preferred_port,
            lazy_off: true,
        })
    }

    /// Starts the local loopback proxy strictly on `127.0.0.1`, preferring `preferred_port`
    /// when supplied and falling back to an ephemeral port (`0`) if already bound.
    /// When `initial_mode == TunnelMode::Off`, the local TCP port is reserved synchronously
    /// while Tokio runtime creation and proxy accept loop startup run off the critical path.
    pub fn start_with_preferred_port(
        data_dir: impl AsRef<Path>,
        initial_mode: TunnelMode,
        initial_config: TunnelRuntimeConfig,
        doh_provider: impl Into<String>,
        doh_custom_url: impl Into<String>,
        on_status_cb: StatusCallback,
        preferred_port: Option<u16>,
    ) -> Result<Self, String> {
        Self::start_internal(StartOptions {
            data_dir: data_dir.as_ref().to_path_buf(),
            initial_mode,
            initial_config,
            doh_provider: doh_provider.into(),
            doh_custom_url: doh_custom_url.into(),
            on_status_cb,
            preferred_port,
            lazy_off: false,
        })
    }

    fn start_internal(opts: StartOptions) -> Result<Self, String> {
        let StartOptions {
            data_dir: data_dir_buf,
            initial_mode,
            initial_config,
            doh_provider: doh_provider_str,
            doh_custom_url: doh_custom_str,
            on_status_cb,
            preferred_port,
            lazy_off,
        } = opts;
        ensure_rustls_ring_provider();

        if data_dir_buf.as_os_str().is_empty() {
            return Err("tunnel data_dir cannot be empty".into());
        }

        let (pending_listener, bound_port) = if lazy_off && initial_mode == TunnelMode::Off {
            (None, 0)
        } else {
            let (listener, port) = bind_std_loopback_listener(preferred_port)?;
            (Some(listener), port)
        };

        let doh = Arc::new(DohResolver::new(&doh_provider_str, &doh_custom_str));
        let tor = Arc::new(TorEngine::new(data_dir_buf));
        let proxy_config_err = validate_custom_proxy_url_error(&initial_config.custom_proxy_url);
        let raw_bridges = initial_config.tor_bridges.clone();
        let mut clean_cfg = initial_config.sanitized();
        clean_cfg.mode = initial_mode.as_str().to_string();
        tor.set_exit_country(&clean_cfg.tor_exit_country);
        let _ = tor.set_bridges(&raw_bridges);

        let (mode_epoch_tx, _) = watch::channel(1u64);
        let state = Arc::new(ProxySharedState {
            mode: RwLock::new(initial_mode),
            config: RwLock::new(clean_cfg),
            doh,
            tor,
            active_connections: AtomicU32::new(0),
            bytes_proxied: AtomicU64::new(0),
            blocked_leaks: AtomicU64::new(0),
            shutting_down: AtomicBool::new(false),
            mode_epoch: AtomicU64::new(1),
            mode_epoch_tx,
            local_proxy_port: AtomicU16::new(bound_port),
            bound_proxy_ports: RwLock::new(if bound_port != 0 {
                vec![bound_port]
            } else {
                Vec::new()
            }),
            proxy_auth_token: RwLock::new(None),
            proxy_auth_realm: RwLock::new(None),
            proxy_config_error: RwLock::new(proxy_config_err),
            auth_failures: Mutex::new(HashMap::new()),
        });

        let (shutdown_tx, _) = watch::channel(false);
        let shutdown_called = Arc::new(AtomicBool::new(false));
        let last_error = Arc::new(RwLock::new(None));
        let proxy_port = Arc::new(AtomicU16::new(bound_port));
        let slot = Arc::new(TunnelRuntimeSlot {
            runtime: Mutex::new(None),
            rt_handle: OnceLock::new(),
            pending_listener: Mutex::new(pending_listener),
            preferred_port,
            proxy_port: Arc::clone(&proxy_port),
            lazy_dormant: AtomicBool::new(lazy_off && initial_mode == TunnelMode::Off),
            boot_lock: Mutex::new(()),
            state: Arc::clone(&state),
            shutdown_tx: shutdown_tx.clone(),
            shutdown_called: Arc::clone(&shutdown_called),
            last_error: Arc::clone(&last_error),
        });

        let manager = Self {
            slot: Arc::clone(&slot),
            state,
            lane_router: Arc::new(WorkspaceLaneRouter::new()),
            proxy_port,
            shutdown_tx,
            shutdown_called,
            on_status_cb,
            last_error,
        };

        if initial_mode == TunnelMode::Off {
            if !lazy_off {
                let boot_slot = Arc::clone(&slot);
                if std::thread::Builder::new()
                    .name("aether-tunnel-boot".into())
                    .spawn(move || {
                        let _ = boot_slot.ensure_runtime_handle();
                    })
                    .is_err()
                {
                    slot.ensure_runtime_handle()?;
                }
            }
        } else {
            slot.ensure_runtime_handle()?;
            if initial_mode == TunnelMode::Tor {
                manager.trigger_tor_bootstrap();
            }
        }

        manager.emit_status();
        Ok(manager)
    }

    /// Returns `true` once the background Tokio runtime and loopback proxy accept loop have started.
    pub fn is_runtime_active(&self) -> bool {
        self.slot.rt_handle.get().is_some()
    }

    /// Returns structured parse warnings for any invalid entries in `tor_bridges`.
    pub fn tor_bridge_warnings(&self) -> Vec<crate::tor::BridgeLineError> {
        self.state.tor.bridge_warnings()
    }

    /// Watches `port` on `127.0.0.1` and binds it once freed by a prior owner process.
    pub fn adopt_port_when_free(&self, port: u16, on_adopted: Arc<dyn Fn(u16) + Send + Sync>) {
        if self.shutdown_called.load(Ordering::Acquire)
            || port == 0
            || port == self.proxy_port()
            || self.slot.lazy_dormant.load(Ordering::Acquire)
        {
            return;
        }
        let Ok(handle) = self.slot.ensure_runtime_handle() else {
            return;
        };
        let proxy_port_ref = Arc::clone(&self.proxy_port);
        let state = Arc::clone(&self.state);
        let state_cb = Arc::clone(&self.state);
        let shutdown_rx = self.shutdown_tx.subscribe();
        let _guard = handle.enter();
        spawn_standby_port_adoption(
            port,
            state,
            shutdown_rx,
            Arc::new(move |adopted_port| {
                state_cb.add_bound_proxy_port(adopted_port);
                state_cb
                    .local_proxy_port
                    .store(adopted_port, Ordering::Release);
                proxy_port_ref.store(adopted_port, Ordering::Release);
                on_adopted(adopted_port);
            }),
        );
    }

    /// Returns the per-workspace multi-lane router managing route bindings,
    /// `ws-<id>` circuit isolation keys, and SSRF/WebRTC fail-closed flags.
    pub fn lane_router(&self) -> &Arc<WorkspaceLaneRouter> {
        &self.lane_router
    }

    pub fn proxy_port(&self) -> u16 {
        self.proxy_port.load(Ordering::Acquire)
    }

    /// Configures an optional loopback proxy authentication token (`Basic <b64>`).
    /// Defaults to `None` so `--proxy-server=http://127.0.0.1:PORT` works without credentials.
    pub fn set_proxy_auth_token(&self, token: Option<String>) {
        self.state.set_proxy_auth_token(token);
    }

    /// Configures optional loopback proxy authentication credentials and custom `Basic realm`.
    pub fn set_proxy_auth_credentials(&self, token: Option<String>, realm: Option<String>) {
        self.state.set_proxy_auth_credentials(token, realm);
    }

    pub fn proxy_auth_token(&self) -> Option<String> {
        self.state.current_proxy_auth_token()
    }

    pub fn config(&self) -> TunnelRuntimeConfig {
        self.state.current_config()
    }

    pub fn status(&self) -> TunnelStatus {
        build_status(&self.state, &self.proxy_port, &self.last_error)
    }

    pub fn set_mode(&self, mode: TunnelMode) -> Result<TunnelStatus, String> {
        if self.shutdown_called.load(Ordering::Acquire) {
            return Err("tunnel manager has been shut down".into());
        }

        let prev_mode = self.state.current_mode();
        if let Ok(mut guard) = self.state.mode.write() {
            *guard = mode;
        }
        if let Ok(mut cfg) = self.state.config.write() {
            cfg.mode = mode.as_str().to_string();
        }
        if let Ok(mut err) = self.last_error.write() {
            *err = None;
        }

        // Close stale pooled tunnels immediately whenever switching privacy boundaries.
        if prev_mode != mode {
            self.state.bump_mode_epoch();
        }

        match mode {
            TunnelMode::Tor => self.trigger_tor_bootstrap(),
            TunnelMode::Doh | TunnelMode::FastDpi | TunnelMode::Proxy => {
                self.state.tor.pause();
                self.slot.ensure_runtime_handle()?;
            }
            TunnelMode::Off => {
                self.state.tor.pause();
            }
        }

        let status = self.status();
        (self.on_status_cb)(status.clone());
        Ok(status)
    }

    pub fn update_config(&self, config: TunnelRuntimeConfig) -> TunnelStatus {
        self.state
            .set_proxy_config_error(validate_custom_proxy_url_error(&config.custom_proxy_url));
        let exit_country_err = crate::tor::parse_exit_country(&config.tor_exit_country).err();
        let raw_bridges = config.tor_bridges.clone();
        let mut sanitized = config.sanitized();
        // Preserve active mode in config unless caller explicitly uses `set_mode` / `update_config_and_mode`.
        sanitized.mode = self.state.current_mode().as_str().to_string();
        if let Some(ref err_msg) = exit_country_err {
            if let Ok(mut err) = self.last_error.write() {
                *err = Some(err_msg.clone());
            }
        } else {
            let _ = self
                .state
                .tor
                .try_set_exit_country(&sanitized.tor_exit_country);
        }
        let (bridges_changed, _) = self.state.tor.set_bridges(&raw_bridges);
        let proxy_changed = if let Ok(mut guard) = self.state.config.write() {
            let changed = guard.custom_proxy_url != sanitized.custom_proxy_url;
            *guard = sanitized;
            changed
        } else {
            false
        };
        if proxy_changed && self.state.current_mode() == TunnelMode::Proxy {
            self.state.bump_mode_epoch();
        }
        if bridges_changed && self.state.current_mode() == TunnelMode::Tor {
            self.state.bump_mode_epoch();
            self.trigger_tor_bootstrap();
        }
        let status = self.status();
        (self.on_status_cb)(status.clone());
        status
    }

    /// Atomically updates runtime config and optionally switches mode with a single status emission.
    pub fn update_config_and_mode(
        &self,
        config: TunnelRuntimeConfig,
        next_mode: Option<TunnelMode>,
    ) -> Result<TunnelStatus, String> {
        if self.shutdown_called.load(Ordering::Acquire) {
            return Err("tunnel manager has been shut down".into());
        }

        let validated_country = crate::tor::parse_exit_country(&config.tor_exit_country)?;
        let prev_mode = self.state.current_mode();
        let target_mode = next_mode.unwrap_or(prev_mode);
        self.state
            .set_proxy_config_error(validate_custom_proxy_url_error(&config.custom_proxy_url));
        let raw_bridges = config.tor_bridges.clone();
        let mut sanitized = config.sanitized();
        sanitized.mode = target_mode.as_str().to_string();
        sanitized.tor_exit_country = validated_country;
        self.state
            .tor
            .try_set_exit_country(&sanitized.tor_exit_country)?;
        let (bridges_changed, _) = self.state.tor.set_bridges(&raw_bridges);

        let proxy_changed = if let Ok(mut guard) = self.state.config.write() {
            let changed = guard.custom_proxy_url != sanitized.custom_proxy_url;
            *guard = sanitized;
            changed
        } else {
            false
        };
        if let Ok(mut guard) = self.state.mode.write() {
            *guard = target_mode;
        }
        if next_mode.is_some() {
            if let Ok(mut err) = self.last_error.write() {
                *err = None;
            }
        }

        if prev_mode != target_mode
            || (proxy_changed && target_mode == TunnelMode::Proxy)
            || (bridges_changed && target_mode == TunnelMode::Tor)
        {
            self.state.bump_mode_epoch();
        }
        if prev_mode != target_mode {
            match target_mode {
                TunnelMode::Tor => self.trigger_tor_bootstrap(),
                TunnelMode::Doh | TunnelMode::FastDpi | TunnelMode::Proxy => {
                    self.state.tor.pause();
                    self.slot.ensure_runtime_handle()?;
                }
                TunnelMode::Off => {
                    self.state.tor.pause();
                }
            }
        } else if (next_mode == Some(TunnelMode::Tor) || bridges_changed)
            && target_mode == TunnelMode::Tor
            && !self.state.tor.is_ready()
        {
            self.trigger_tor_bootstrap();
        } else if target_mode != TunnelMode::Off {
            self.slot.ensure_runtime_handle()?;
        }

        let status = self.status();
        (self.on_status_cb)(status.clone());
        Ok(status)
    }

    pub fn update_doh(
        &self,
        provider: impl Into<String>,
        custom_url: impl Into<String>,
    ) -> Result<(), String> {
        let provider_s = provider.into();
        let custom_s = custom_url.into();
        let res = self
            .state
            .doh
            .update_provider(&provider_s, &custom_s)
            .map_err(|e| e.to_string());

        if let Err(ref msg) = res {
            if let Ok(mut err) = self.last_error.write() {
                *err = Some(msg.clone());
            }
        } else if let Ok(mut err) = self.last_error.write() {
            *err = None;
        }
        self.emit_status();
        res
    }

    pub fn set_doh_enabled(&self, enabled: bool) {
        self.state.doh.set_enabled(enabled);
        self.emit_status();
    }

    pub fn flush_dns_cache(&self) {
        self.state.doh.flush_cache();
        self.emit_status();
    }

    /// Rotates Tor isolation tokens & closes stale pooled Tor tunnels.
    /// Returns `Ok(new_circuit_generation)` when in Tor mode, or `Ok(0)` if Tor mode is not active.
    pub fn rotate_tor_circuit(&self) -> Result<u64, String> {
        if self.shutdown_called.load(Ordering::Acquire) {
            return Err("tunnel manager has been shut down".into());
        }
        if self.state.current_mode() != TunnelMode::Tor {
            return Ok(0);
        }
        let next_gen = self.state.tor.rotate_circuit();
        if !self.state.tor.is_ready() {
            self.trigger_tor_bootstrap();
        }
        self.emit_status();
        Ok(next_gen)
    }

    pub fn new_tor_circuit(&self) -> Result<(), String> {
        let _ = self.rotate_tor_circuit()?;
        Ok(())
    }

    /// Runs a connectivity & exit probe test synchronously, safely spawning a helper OS thread
    /// if invoked from inside an active Tokio runtime thread.
    pub fn test_connection(&self) -> TunnelTestResult {
        let mode = self.state.current_mode();
        let doh_provider = self.state.doh.provider_id();
        if self.shutdown_called.load(Ordering::Acquire) {
            return TunnelTestResult {
                ok: false,
                mode,
                latency_ms: None,
                doh_ok: false,
                message: "Tunnel manager has been shut down".into(),
                doh_latency_ms: None,
                doh_provider,
                proxy_reachable: false,
            };
        }
        if mode == TunnelMode::Off && self.slot.lazy_dormant.load(Ordering::Acquire) {
            return TunnelTestResult {
                ok: true,
                mode,
                latency_ms: None,
                doh_ok: false,
                message: "Tunnel idle (lazy Off, 0 background threads)".into(),
                doh_latency_ms: None,
                doh_provider,
                proxy_reachable: false,
            };
        }
        let rt_handle = match self.slot.ensure_runtime_handle() {
            Ok(h) => h,
            Err(err) => {
                return TunnelTestResult {
                    ok: false,
                    mode,
                    latency_ms: None,
                    doh_ok: false,
                    message: err,
                    doh_latency_ms: None,
                    doh_provider,
                    proxy_reachable: false,
                };
            }
        };

        let port = self.proxy_port();
        let state = Arc::clone(&self.state);
        let shutdown_called = Arc::clone(&self.shutdown_called);

        if tokio::runtime::Handle::try_current().is_ok() {
            match std::thread::Builder::new()
                .name("aether-tunnel-test".into())
                .spawn(move || {
                    rt_handle.block_on(Self::run_test_connection(state, shutdown_called, port))
                }) {
                Ok(join) => match join.join() {
                    Ok(res) => res,
                    Err(_) => TunnelTestResult {
                        ok: false,
                        mode,
                        latency_ms: None,
                        doh_ok: false,
                        message: "Connection test thread panicked".into(),
                        doh_latency_ms: None,
                        doh_provider,
                        proxy_reachable: false,
                    },
                },
                Err(err) => TunnelTestResult {
                    ok: false,
                    mode,
                    latency_ms: None,
                    doh_ok: false,
                    message: format!("Failed to spawn connection test thread: {err}"),
                    doh_latency_ms: None,
                    doh_provider,
                    proxy_reachable: false,
                },
            }
        } else {
            rt_handle.block_on(Self::run_test_connection(state, shutdown_called, port))
        }
    }

    /// Async variant of `test_connection` for callers already executing inside a Tokio runtime.
    pub async fn test_connection_async(&self) -> TunnelTestResult {
        let mode = self.state.current_mode();
        let doh_provider = self.state.doh.provider_id();
        if self.shutdown_called.load(Ordering::Acquire) {
            return TunnelTestResult {
                ok: false,
                mode,
                latency_ms: None,
                doh_ok: false,
                message: "Tunnel manager has been shut down".into(),
                doh_latency_ms: None,
                doh_provider,
                proxy_reachable: false,
            };
        }
        if mode == TunnelMode::Off && self.slot.lazy_dormant.load(Ordering::Acquire) {
            return TunnelTestResult {
                ok: true,
                mode,
                latency_ms: None,
                doh_ok: false,
                message: "Tunnel idle (lazy Off, 0 background threads)".into(),
                doh_latency_ms: None,
                doh_provider,
                proxy_reachable: false,
            };
        }
        if let Err(err) = self.slot.ensure_runtime_handle() {
            return TunnelTestResult {
                ok: false,
                mode,
                latency_ms: None,
                doh_ok: false,
                message: err,
                doh_latency_ms: None,
                doh_provider,
                proxy_reachable: false,
            };
        }
        Self::run_test_connection(
            Arc::clone(&self.state),
            Arc::clone(&self.shutdown_called),
            self.proxy_port(),
        )
        .await
    }

    async fn run_test_connection(
        state: Arc<ProxySharedState>,
        shutdown_called: Arc<AtomicBool>,
        port: u16,
    ) -> TunnelTestResult {
        let mode = state.current_mode();
        let doh_provider = state.doh.provider_id();
        if shutdown_called.load(Ordering::Acquire) {
            return TunnelTestResult {
                ok: false,
                mode,
                latency_ms: None,
                doh_ok: false,
                message: "Tunnel manager has been shut down".into(),
                doh_latency_ms: None,
                doh_provider,
                proxy_reachable: false,
            };
        }

        let started_proxy = Instant::now();
        let proxy_reachable = tokio::time::timeout(
            Duration::from_secs(2),
            TcpStream::connect(("127.0.0.1", port)),
        )
        .await
        .map(|r| r.is_ok())
        .unwrap_or(false);
        let proxy_latency = started_proxy.elapsed().as_millis() as u64;

        match mode {
            TunnelMode::Off => {
                let doh_res = state.doh.health_check().await;
                let (doh_ok, doh_latency_ms) = match doh_res {
                    Ok(ms) => (true, Some(ms)),
                    Err(_) => (false, None),
                };
                TunnelTestResult {
                    ok: proxy_reachable,
                    mode,
                    latency_ms: if proxy_reachable {
                        Some(proxy_latency)
                    } else {
                        None
                    },
                    doh_ok,
                    message: if proxy_reachable {
                        "Direct loopback proxy ready".into()
                    } else {
                        "Local proxy unreachable".into()
                    },
                    doh_latency_ms,
                    doh_provider,
                    proxy_reachable,
                }
            }
            TunnelMode::Doh => match state.doh.health_check().await {
                Ok(ms) => TunnelTestResult {
                    ok: proxy_reachable,
                    mode,
                    latency_ms: Some(ms),
                    doh_ok: true,
                    message: if proxy_reachable {
                        format!("Secure DNS ({doh_provider}) healthy")
                    } else {
                        "Local proxy unreachable".into()
                    },
                    doh_latency_ms: Some(ms),
                    doh_provider,
                    proxy_reachable,
                },
                Err(e) => TunnelTestResult {
                    ok: false,
                    mode,
                    latency_ms: None,
                    doh_ok: false,
                    message: format!("DoH check failed: {e}"),
                    doh_latency_ms: None,
                    doh_provider,
                    proxy_reachable,
                },
            },
            TunnelMode::FastDpi => match state.doh.health_check().await {
                Ok(ms) => TunnelTestResult {
                    ok: proxy_reachable,
                    mode,
                    latency_ms: Some(ms),
                    doh_ok: true,
                    message: if proxy_reachable {
                        "Fast DPI + Bootstrapped DoH healthy".into()
                    } else {
                        "Local proxy unreachable".into()
                    },
                    doh_latency_ms: Some(ms),
                    doh_provider,
                    proxy_reachable,
                },
                Err(e) => TunnelTestResult {
                    ok: false,
                    mode,
                    latency_ms: None,
                    doh_ok: false,
                    message: format!("DoH check failed: {e}"),
                    doh_latency_ms: None,
                    doh_provider,
                    proxy_reachable,
                },
            },
            TunnelMode::Tor => {
                if !state.tor.is_ready() {
                    return TunnelTestResult {
                        ok: false,
                        mode,
                        latency_ms: None,
                        doh_ok: false,
                        message: "Tor is still bootstrapping (fail-closed)".into(),
                        doh_latency_ms: None,
                        doh_provider,
                        proxy_reachable,
                    };
                }
                let block_lan = state.current_config().block_lan_in_tor;
                let started = Instant::now();
                if let Some((ip, cc, name)) = probe_tor_exit_info(&state.tor, block_lan).await {
                    let ms = started.elapsed().as_millis() as u64;
                    let msg = match (cc, name) {
                        (Some(c), Some(n)) => format!("Tor exit: {ip} ({c} · {n})"),
                        (Some(c), None) => format!("Tor exit: {ip} ({c})"),
                        _ => format!("Tor exit IP: {ip}"),
                    };
                    return TunnelTestResult {
                        ok: proxy_reachable,
                        mode,
                        latency_ms: Some(ms),
                        doh_ok: true,
                        message: if proxy_reachable {
                            msg
                        } else {
                            "Local proxy unreachable".into()
                        },
                        doh_latency_ms: None,
                        doh_provider,
                        proxy_reachable,
                    };
                }
                if let Some(ip) = probe_tor_exit_ip(&state.tor, block_lan).await {
                    let ms = started.elapsed().as_millis() as u64;
                    return TunnelTestResult {
                        ok: proxy_reachable,
                        mode,
                        latency_ms: Some(ms),
                        doh_ok: true,
                        message: if proxy_reachable {
                            format!("Tor exit IP: {ip}")
                        } else {
                            "Local proxy unreachable".into()
                        },
                        doh_latency_ms: None,
                        doh_provider,
                        proxy_reachable,
                    };
                }
                match state.tor.connect("example.com", 443, block_lan).await {
                    Ok(_) => {
                        let ms = started.elapsed().as_millis() as u64;
                        TunnelTestResult {
                            ok: proxy_reachable,
                            mode,
                            latency_ms: Some(ms),
                            doh_ok: true,
                            message: if proxy_reachable {
                                "Tor circuit and remote DNS healthy".into()
                            } else {
                                "Local proxy unreachable".into()
                            },
                            doh_latency_ms: None,
                            doh_provider,
                            proxy_reachable,
                        }
                    }
                    Err(e) => TunnelTestResult {
                        ok: false,
                        mode,
                        latency_ms: None,
                        doh_ok: false,
                        message: format!("Tor connection check failed: {e}"),
                        doh_latency_ms: None,
                        doh_provider,
                        proxy_reachable,
                    },
                }
            }
            TunnelMode::Proxy => {
                let raw_proxy = state.current_config().custom_proxy_url;
                let upstream_cfg = match parse_upstream_proxy_url(&raw_proxy) {
                    Ok(c) => c,
                    Err(e) => {
                        return TunnelTestResult {
                            ok: false,
                            mode,
                            latency_ms: None,
                            doh_ok: false,
                            message: e,
                            doh_latency_ms: None,
                            doh_provider,
                            proxy_reachable,
                        };
                    }
                };
                let started = Instant::now();
                let local_port = state.local_proxy_port.load(Ordering::Acquire);
                if let Ok(stream) =
                    connect_via_upstream(&upstream_cfg, "ipwho.is", 443, &state.doh, local_port)
                        .await
                {
                    if let Some(tls) = connect_tls_probe(stream, "ipwho.is").await {
                        if let Some((ip, cc, name)) = probe_geo_stream(tls, "ipwho.is", "/").await {
                            let ms = started.elapsed().as_millis() as u64;
                            let msg = match (cc, name) {
                                (Some(c), Some(n)) => format!("Proxy exit: {ip} ({c} · {n})"),
                                (Some(c), None) => format!("Proxy exit: {ip} ({c})"),
                                _ => format!("Proxy exit IP: {ip}"),
                            };
                            return TunnelTestResult {
                                ok: proxy_reachable,
                                mode,
                                latency_ms: Some(ms),
                                doh_ok: true,
                                message: if proxy_reachable {
                                    msg
                                } else {
                                    "Local proxy unreachable".into()
                                },
                                doh_latency_ms: None,
                                doh_provider,
                                proxy_reachable,
                            };
                        }
                    }
                }
                if let Ok(stream) = connect_via_upstream(
                    &upstream_cfg,
                    "api.ipify.org",
                    443,
                    &state.doh,
                    local_port,
                )
                .await
                {
                    if let Some(tls) = connect_tls_probe(stream, "api.ipify.org").await {
                        if let Some(ip) = probe_ipify_stream(tls, "api.ipify.org").await {
                            let ms = started.elapsed().as_millis() as u64;
                            return TunnelTestResult {
                                ok: proxy_reachable,
                                mode,
                                latency_ms: Some(ms),
                                doh_ok: true,
                                message: if proxy_reachable {
                                    format!("Proxy exit IP: {ip}")
                                } else {
                                    "Local proxy unreachable".into()
                                },
                                doh_latency_ms: None,
                                doh_provider,
                                proxy_reachable,
                            };
                        }
                    }
                }
                match connect_via_upstream(
                    &upstream_cfg,
                    "example.com",
                    443,
                    &state.doh,
                    local_port,
                )
                .await
                {
                    Ok(_) => {
                        let ms = started.elapsed().as_millis() as u64;
                        TunnelTestResult {
                            ok: proxy_reachable,
                            mode,
                            latency_ms: Some(ms),
                            doh_ok: true,
                            message: if proxy_reachable {
                                format!(
                                    "Upstream proxy healthy ({})",
                                    upstream_cfg.redacted_display()
                                )
                            } else {
                                "Local proxy unreachable".into()
                            },
                            doh_latency_ms: None,
                            doh_provider,
                            proxy_reachable,
                        }
                    }
                    Err(e) => TunnelTestResult {
                        ok: false,
                        mode,
                        latency_ms: None,
                        doh_ok: false,
                        message: format!("Upstream proxy check failed: {e}"),
                        doh_latency_ms: None,
                        doh_provider,
                        proxy_reachable,
                    },
                }
            }
        }
    }

    pub fn shutdown(&self) {
        if self.shutdown_called.swap(true, Ordering::AcqRel) {
            return;
        }
        self.state.shutting_down.store(true, Ordering::Release);
        let _ = self.shutdown_tx.send(true);
        self.state.bump_mode_epoch();
        self.state.tor.shutdown();
        if let Ok(mut mode) = self.state.mode.write() {
            *mode = TunnelMode::Off;
        }
        self.emit_status();
        self.slot.shutdown();
    }

    fn trigger_tor_bootstrap(&self) {
        if self.shutdown_called.load(Ordering::Acquire) {
            return;
        }
        let Ok(rt_handle) = self.slot.ensure_runtime_handle() else {
            return;
        };
        let state = Arc::clone(&self.state);
        let cb = Arc::clone(&self.on_status_cb);
        let port_ref = Arc::clone(&self.proxy_port);
        let last_error = Arc::clone(&self.last_error);
        let notify_fn: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            cb(build_status(&state, &port_ref, &last_error));
        });

        self.state.tor.ensure_bootstrap(&rt_handle, notify_fn);
    }

    fn emit_status(&self) {
        (self.on_status_cb)(self.status());
    }
}

impl Drop for TunnelManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

async fn connect_tls_probe<S>(stream: S, host: &str) -> Option<tokio_rustls::client::TlsStream<S>>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let connector = build_strict_tls_connector();
    let server_name = ServerName::try_from(host.to_string()).ok()?;
    tokio::time::timeout(
        Duration::from_secs(8),
        connector.connect(server_name, stream),
    )
    .await
    .ok()?
    .ok()
}

async fn read_https_200_body<S>(
    stream: &mut S,
    host: &str,
    path: &str,
    accept: &str,
    max_bytes: usize,
) -> Option<String>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: AetherBrowser\r\nAccept: {accept}\r\nConnection: close\r\n\r\n"
    );
    tokio::time::timeout(Duration::from_secs(8), async {
        stream.write_all(req.as_bytes()).await?;
        stream.flush().await
    })
    .await
    .ok()?
    .ok()?;

    let mut buf = Vec::with_capacity(max_bytes.min(4096));
    let mut chunk = [0u8; 1024];
    let _ = tokio::time::timeout(Duration::from_secs(8), async {
        let mut header_end_opt: Option<usize> = None;
        let mut content_len_opt: Option<usize> = None;
        let mut is_chunked = false;
        let mut chunked_tracker = IncrementalChunkedTracker::new(max_bytes);
        while buf.len() < max_bytes {
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            let take = n.min(max_bytes - buf.len());
            buf.extend_from_slice(&chunk[..take]);
            if header_end_opt.is_none() {
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end_opt = Some(pos);
                    if let Ok(head) = std::str::from_utf8(&buf[..pos]) {
                        for line in head.split("\r\n").skip(1) {
                            if let Some((name, val)) = line.split_once(':') {
                                let name_lc = name.trim().to_ascii_lowercase();
                                if name_lc == "content-length" {
                                    if let Ok(len) = val.trim().parse::<usize>() {
                                        content_len_opt = Some(len);
                                    }
                                } else if name_lc == "transfer-encoding"
                                    && val.to_ascii_lowercase().contains("chunked")
                                {
                                    is_chunked = true;
                                }
                            }
                        }
                    }
                }
            }
            if let Some(header_end) = header_end_opt {
                let body_start = header_end + 4;
                if let Some(len) = content_len_opt {
                    if buf.len().saturating_sub(body_start) >= len {
                        break;
                    }
                } else if is_chunked {
                    match chunked_tracker.advance(&buf[body_start..]) {
                        Ok(true) | Err(_) => break,
                        Ok(false) => {}
                    }
                }
            }
        }
        Ok::<(), std::io::Error>(())
    })
    .await;

    parse_http_200_body(&buf)
}

fn validate_custom_proxy_url_error(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        parse_upstream_proxy_url(trimmed).err()
    }
}

fn parse_http_200_body(raw: &[u8]) -> Option<String> {
    let header_end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..header_end]).ok()?;
    let status_line = head.split("\r\n").next()?;
    let mut parts = status_line.split_whitespace();
    let proto = parts.next()?;
    if !proto.starts_with("HTTP/1.") {
        return None;
    }
    let code: u16 = parts.next()?.parse().ok()?;
    if code != 200 {
        return None;
    }

    let is_chunked = head.split("\r\n").skip(1).any(|line| {
        line.split_once(':').is_some_and(|(name, val)| {
            name.trim().eq_ignore_ascii_case("transfer-encoding")
                && val.to_ascii_lowercase().contains("chunked")
        })
    });
    let body_raw = &raw[header_end + 4..];
    if is_chunked {
        let decoded = decode_chunked_body(body_raw).ok()?;
        String::from_utf8(decoded).ok()
    } else {
        std::str::from_utf8(body_raw).ok().map(str::to_string)
    }
}

async fn probe_tor_exit_info(
    tor: &TorEngine,
    block_lan: bool,
) -> Option<(String, Option<String>, Option<String>)> {
    let stream = tor.connect("ipwho.is", 443, block_lan).await.ok()?;
    let tls = connect_tls_probe(stream, "ipwho.is").await?;
    probe_geo_stream(tls, "ipwho.is", "/").await
}

async fn probe_geo_stream<S>(
    mut stream: S,
    host: &str,
    path: &str,
) -> Option<(String, Option<String>, Option<String>)>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let body = read_https_200_body(&mut stream, host, path, "application/json", 4096).await?;
    parse_geo_probe_json(&body)
}

fn parse_geo_probe_json(body: &str) -> Option<(String, Option<String>, Option<String>)> {
    use std::net::IpAddr;

    let json_start = body.find('{')?;
    let json_end = body.rfind('}')?;
    if json_end < json_start {
        return None;
    }
    let val: serde_json::Value = serde_json::from_str(&body[json_start..=json_end]).ok()?;
    if val.get("success").and_then(|v| v.as_bool()) == Some(false) {
        return None;
    }
    let query = val.get("ip").or_else(|| val.get("query"))?.as_str()?.trim();
    let ip = query.parse::<IpAddr>().ok()?.to_string();
    let cc = val
        .get("country_code")
        .or_else(|| val.get("countryCode"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| !s.is_empty());
    let country = val
        .get("country")
        .or_else(|| val.get("country_name"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Some((ip, cc, country))
}

async fn probe_tor_exit_ip(tor: &TorEngine, block_lan: bool) -> Option<String> {
    let stream = tor.connect("api.ipify.org", 443, block_lan).await.ok()?;
    let tls = connect_tls_probe(stream, "api.ipify.org").await?;
    probe_ipify_stream(tls, "api.ipify.org").await
}

async fn probe_ipify_stream<S>(mut stream: S, host: &str) -> Option<String>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use std::net::IpAddr;

    let body = read_https_200_body(&mut stream, host, "/", "text/plain", 1024).await?;
    let candidate = body.trim();
    candidate.parse::<IpAddr>().ok().map(|ip| ip.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_probe_parsers_require_http_200_and_handle_chunked() {
        // Non-200 HTTP responses must be rejected
        assert!(parse_http_200_body(b"HTTP/1.1 403 Forbidden\r\n\r\n1.2.3.4").is_none());
        assert!(
            parse_http_200_body(b"HTTP/1.1 502 Bad Gateway\r\n\r\n{\"ip\":\"1.2.3.4\"}").is_none()
        );

        // Chunked 200 OK response decodes cleanly
        let chunked =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n7\r\n1.2.3.4\r\n0\r\n\r\n";
        let body = parse_http_200_body(chunked).unwrap();
        assert_eq!(body, "1.2.3.4");

        // Geo JSON parser handles ipwho.is & ip-api schemas and rejects success:false
        assert_eq!(
            parse_geo_probe_json(
                r#"{"ip":"93.184.216.34","success":true,"country_code":"us","country":"United States"}"#
            ),
            Some((
                "93.184.216.34".to_string(),
                Some("US".to_string()),
                Some("United States".to_string()),
            ))
        );
        assert!(parse_geo_probe_json(r#"{"ip":"93.184.216.34","success":false}"#).is_none());

        // Invalid custom_proxy_url preserves specific validation error message before sanitized() clears it
        assert!(validate_custom_proxy_url_error("").is_none());
        let err = validate_custom_proxy_url_error("ftp://proxy.example:21").unwrap();
        assert!(err.contains("Unsupported proxy scheme"));
    }

    #[test]
    fn set_proxy_auth_credentials_emits_custom_realm_and_invalid_exit_country_errors() {
        use std::io::{Read, Write};

        let dir = std::env::temp_dir().join(format!("aether-tunnel-realm-{}", std::process::id()));
        let mgr = TunnelManager::start(
            &dir,
            TunnelMode::Doh,
            TunnelRuntimeConfig::default(),
            "cloudflare",
            "",
            Arc::new(|_| {}),
        )
        .unwrap();

        mgr.set_proxy_auth_credentials(
            Some("tok-123".into()),
            Some("Custom \"Realm\"\r\nInjected".into()),
        );
        let port = mgr.proxy_port();
        let mut conn = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        conn.write_all(b"CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n")
            .unwrap();
        conn.flush().unwrap();
        let mut resp = String::new();
        let _ = conn.read_to_string(&mut resp);
        assert!(resp.starts_with("HTTP/1.1 407 "));
        assert!(resp.contains("Proxy-Authenticate: Basic realm=\"Custom RealmInjected\"\r\n"));

        let bad_cfg = TunnelRuntimeConfig {
            tor_exit_country: "INVALID".into(),
            ..TunnelRuntimeConfig::default()
        };
        assert!(mgr.update_config_and_mode(bad_cfg, None).is_err());

        mgr.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
