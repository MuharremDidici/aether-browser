pub mod doh;
pub mod dpi;
pub mod lanes;
pub mod proxy;
pub mod security;
#[cfg(feature = "tor")]
pub mod tor;
#[cfg(not(feature = "tor"))]
#[path = "tor_stub.rs"]
pub mod tor;
pub mod upstream;

mod config;
mod connection_test;
mod http_probe;
#[cfg(test)]
mod lib_tests;
mod runtime;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use tokio::sync::watch;

use crate::config::{build_status, validate_custom_proxy_url_error};
use crate::doh::{ensure_rustls_ring_provider, DohResolver};
use crate::proxy::{bind_std_loopback_listener, spawn_standby_port_adoption, ProxySharedState};
use crate::runtime::TunnelRuntimeSlot;
use crate::tor::TorEngine;

pub use crate::config::{
    StatusCallback, TunnelConnectionState, TunnelMode, TunnelRuntimeConfig, TunnelStatus,
    TunnelTestResult,
};
pub use crate::lanes::{
    validate_supported_route_mode, WebRtcIpPolicy, WorkspaceLaneRouter, WorkspaceRouteMode,
    WorkspaceRoutePolicy, WIREGUARD_UNIMPLEMENTED_ERR,
};
pub use crate::proxy::DEFAULT_PREFERRED_PROXY_PORT;
pub use crate::security::is_onion_supported;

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

        let doh = Arc::new(
            DohResolver::try_new(&doh_provider_str, &doh_custom_str)
                .map_err(|e| format!("invalid DoH configuration: {e}"))?,
        );
        let tor = Arc::new(TorEngine::new(data_dir_buf));
        let proxy_config_err = validate_custom_proxy_url_error(&initial_config.custom_proxy_url);
        let raw_bridges = initial_config.tor_bridges.clone();
        let mut clean_cfg = initial_config.sanitized();
        clean_cfg.mode = initial_mode.as_str().to_string();
        tor.set_exit_country(&clean_cfg.tor_exit_country);
        let _ = tor.set_bridges(&raw_bridges);

        let (mode_epoch_tx, _) = watch::channel(1u64);
        let lane_router = Arc::new(WorkspaceLaneRouter::new());
        let state = Arc::new(ProxySharedState {
            mode: RwLock::new(initial_mode),
            config: RwLock::new(clean_cfg),
            doh,
            tor,
            lane_router: Arc::clone(&lane_router),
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
            workspace_proxy_passwords: RwLock::new(HashMap::new()),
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
            lane_router,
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

    /// Binds or updates a validated per-workspace `WorkspaceRoutePolicy`.
    /// When a non-`Direct` lane is configured on a lazy-dormant manager, starts the
    /// loopback proxy runtime so the workspace receives a live lane port.
    pub fn set_workspace_lane(
        &self,
        policy: WorkspaceRoutePolicy,
    ) -> Result<WorkspaceRoutePolicy, String> {
        if self.shutdown_called.load(Ordering::Acquire) {
            return Err("tunnel manager has been shut down".into());
        }
        let prev_policy = self.lane_router.get_policy(&policy.workspace_id);
        let prev_port = self.proxy_port();
        let mut bound = self.lane_router.bind_workspace(policy)?;
        if bound.mode != WorkspaceRouteMode::Direct {
            self.slot.ensure_runtime_handle()?;
            let port = self.proxy_port();
            if port != 0 && bound.lane_port.is_none() {
                self.lane_router.bind_lane_port(bound.mode, port);
                bound.lane_port = Some(port);
            }
            if bound.mode == WorkspaceRouteMode::Tor {
                self.trigger_tor_bootstrap();
            }
        } else if self.state.current_mode() != TunnelMode::Tor
            && !self.lane_router.has_active_mode(WorkspaceRouteMode::Tor)
        {
            self.state.tor.pause();
        }
        let policy_changed = prev_policy
            .as_ref()
            .map(|p| (&p.mode, &p.custom_proxy_url, &p.tor_exit_country))
            != Some((
                &bound.mode,
                &bound.custom_proxy_url,
                &bound.tor_exit_country,
            ));
        if policy_changed {
            self.state.bump_mode_epoch();
        }
        if prev_port != self.proxy_port() {
            self.emit_status();
        }
        Ok(bound)
    }

    /// Returns `true` when at least one workspace has an active non-`Direct` lane bound.
    pub fn has_active_workspace_lanes(&self) -> bool {
        self.lane_router.has_active_non_direct_lane()
    }

    /// Returns `true` when at least one workspace has an active `Tor` or `CustomProxy` lane bound.
    pub fn has_active_tor_or_proxy_workspace_lane(&self) -> bool {
        self.lane_router.has_active_tor_or_proxy_lane()
    }

    /// Convenience helper binding `workspace_id` to `mode` with fail-closed defaults.
    pub fn set_workspace_lane_mode(
        &self,
        workspace_id: &str,
        mode: WorkspaceRouteMode,
    ) -> Result<WorkspaceRoutePolicy, String> {
        let policy = WorkspaceRoutePolicy::new(workspace_id, mode)?;
        self.set_workspace_lane(policy)
    }

    /// Returns the explicit `WorkspaceRoutePolicy` registered for `workspace_id`, if any.
    pub fn get_workspace_lane(&self, workspace_id: &str) -> Option<WorkspaceRoutePolicy> {
        self.lane_router.get_policy(workspace_id)
    }

    /// Returns the effective `WorkspaceRoutePolicy` for `workspace_id` (defaults to `Direct`).
    pub fn resolve_workspace_route(&self, workspace_id: &str) -> WorkspaceRoutePolicy {
        self.lane_router.policy_for(workspace_id)
    }

    /// Lists all explicitly bound per-workspace route policies sorted by `workspace_id`.
    pub fn list_workspace_lanes(&self) -> Vec<WorkspaceRoutePolicy> {
        self.lane_router.list_bindings()
    }

    /// Removes a workspace route binding and clears its cached circuit isolation tokens.
    pub fn remove_workspace_lane(&self, workspace_id: &str) -> bool {
        let removed = self.lane_router.unbind_workspace(workspace_id);
        if removed {
            self.state.bump_mode_epoch();
            if self.state.current_mode() != TunnelMode::Tor
                && !self.lane_router.has_active_mode(WorkspaceRouteMode::Tor)
            {
                self.state.tor.pause();
            }
        }
        removed
    }

    /// Marks `workspace_id` fail-closed blocked (never falling back to `Direct` clearnet)
    /// and ensures the loopback proxy runtime is started so requests receive HTTP 503.
    pub fn mark_workspace_fail_closed(
        &self,
        workspace_id: &str,
        reason: impl Into<String>,
    ) -> Result<(), String> {
        if self.shutdown_called.load(Ordering::Acquire) {
            return Err("tunnel manager has been shut down".into());
        }
        self.lane_router
            .bind_blocked_workspace(workspace_id, reason)?;
        self.slot.ensure_runtime_handle()?;
        self.state.bump_mode_epoch();
        self.emit_status();
        Ok(())
    }

    /// Returns the fail-closed block reason for `workspace_id`, if currently blocked.
    pub fn workspace_fail_closed_reason(&self, workspace_id: &str) -> Option<String> {
        self.lane_router.blocked_reason_for(workspace_id)
    }

    /// Issues and binds a dedicated 256-bit `OsRng` proxy password for `ws-<workspace_id>`.
    pub fn issue_workspace_proxy_password(&self, workspace_id: &str) -> Result<String, String> {
        self.state.issue_workspace_proxy_password(workspace_id)
    }

    /// Binds a caller-supplied proxy password to `ws-<workspace_id>`.
    pub fn set_workspace_proxy_password(
        &self,
        workspace_id: &str,
        password: String,
    ) -> Result<(), String> {
        self.state
            .set_workspace_proxy_password(workspace_id, password)
    }

    /// Returns the dedicated proxy password bound to `ws-<workspace_id>`, if any.
    pub fn workspace_proxy_password(&self, workspace_id: &str) -> Option<String> {
        self.state.workspace_proxy_password(workspace_id)
    }

    /// Removes any dedicated proxy password bound to `ws-<workspace_id>`.
    pub fn remove_workspace_proxy_password(&self, workspace_id: &str) {
        self.state.remove_workspace_proxy_password(workspace_id);
    }

    /// Returns the canonical `ws-<id>` circuit/proxy isolation key for `workspace_id`.
    pub fn workspace_isolation_key(&self, workspace_id: &str) -> String {
        self.lane_router.isolation_key_for(workspace_id)
    }

    /// Validates `(host, port)` against the workspace's SSRF, LAN, and `.onion` fail-closed policy.
    pub fn check_workspace_target(
        &self,
        workspace_id: &str,
        host: &str,
        port: u16,
    ) -> Result<(), crate::security::SecurityError> {
        self.lane_router
            .check_target_allowed(workspace_id, host, port)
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
                if !self.lane_router.has_active_mode(WorkspaceRouteMode::Tor) {
                    self.state.tor.pause();
                }
                self.slot.ensure_runtime_handle()?;
            }
            TunnelMode::Off => {
                if !self.lane_router.has_active_mode(WorkspaceRouteMode::Tor) {
                    self.state.tor.pause();
                }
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
                    if !self.lane_router.has_active_mode(WorkspaceRouteMode::Tor) {
                        self.state.tor.pause();
                    }
                    self.slot.ensure_runtime_handle()?;
                }
                TunnelMode::Off => {
                    if !self.lane_router.has_active_mode(WorkspaceRouteMode::Tor) {
                        self.state.tor.pause();
                    }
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
        let tor_active = self.state.current_mode() == TunnelMode::Tor
            || self.lane_router.has_active_mode(WorkspaceRouteMode::Tor);
        if !tor_active {
            return Ok(0);
        }
        let next_gen = self.state.tor.rotate_circuit();
        self.lane_router.rotate_all_circuits();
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
        connection_test::test_connection_sync(
            &self.slot,
            &self.state,
            &self.shutdown_called,
            &self.proxy_port,
        )
    }

    /// Async variant of `test_connection` for callers already executing inside a Tokio runtime.
    pub async fn test_connection_async(&self) -> TunnelTestResult {
        connection_test::test_connection_async(
            &self.slot,
            &self.state,
            &self.shutdown_called,
            &self.proxy_port,
        )
        .await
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
