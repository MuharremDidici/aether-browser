use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use arti_client::config::{BoolOrAuto, TorClientConfigBuilder};
use arti_client::{BootstrapBehavior, DataStream, IsolationToken, StreamPrefs, TorClient};
use futures::StreamExt;
use tor_rtcompat::PreferredRuntime;

use crate::security::{prepare_tor_dirs, validate_tor_target, SecurityError};

const TOR_CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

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
}

/// Manages the embedded Arti Tor client with lazy bootstrap, strict fail-closed behavior,
/// SSRF/LAN blocking, remote Tor DNS resolution, and `IsolationToken` circuit rotation.
pub struct TorEngine {
    data_dir: PathBuf,
    client: RwLock<Option<Arc<TorClient<PreferredRuntime>>>>,
    isolation_token: RwLock<IsolationToken>,
    bootstrap_percent: AtomicU8,
    ready: AtomicBool,
    bootstrapping: AtomicBool,
    shutdown_flag: AtomicBool,
    generation: AtomicU64,
    status_text: RwLock<String>,
    last_error: RwLock<Option<String>>,
}

impl TorEngine {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            client: RwLock::new(None),
            isolation_token: RwLock::new(IsolationToken::new()),
            bootstrap_percent: AtomicU8::new(0),
            ready: AtomicBool::new(false),
            bootstrapping: AtomicBool::new(false),
            shutdown_flag: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            status_text: RwLock::new("Tor idle".into()),
            last_error: RwLock::new(None),
        }
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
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
        }
    }

    /// Rotates the `IsolationToken` so all subsequent streams use a fresh Tor circuit.
    pub fn rotate_circuit(&self) {
        if let Ok(mut guard) = self.isolation_token.write() {
            *guard = IsolationToken::new();
        }
    }

    /// Lazily initializes and bootstraps Arti on the provided Tokio runtime handle.
    /// Safe to call multiple times; avoids starting duplicate bootstrap tasks.
    pub fn ensure_bootstrap(
        self: &Arc<Self>,
        handle: &tokio::runtime::Handle,
        on_change: Arc<dyn Fn() + Send + Sync>,
    ) {
        if self.shutdown_flag.load(Ordering::Acquire) {
            return;
        }
        if self.ready.load(Ordering::Acquire) || self.bootstrapping.swap(true, Ordering::AcqRel) {
            return;
        }

        let gen = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        if let Ok(mut err) = self.last_error.write() {
            *err = None;
        }
        if let Ok(mut txt) = self.status_text.write() {
            *txt = "Starting Tor client...".into();
        }
        on_change();

        let engine = Arc::clone(self);
        handle.spawn(async move {
            engine.run_bootstrap(gen, on_change).await;
        });
    }

    async fn run_bootstrap(&self, gen: u64, on_change: Arc<dyn Fn() + Send + Sync>) {
        if self.is_stale_or_shutdown(gen) {
            self.bootstrapping.store(false, Ordering::Release);
            return;
        }

        let existing_client = self.client.read().ok().and_then(|g| g.clone());
        let client = match existing_client {
            Some(c) => c,
            None => match self.create_unbootstrapped_client() {
                Ok(arc_c) => {
                    if let Ok(mut guard) = self.client.write() {
                        *guard = Some(Arc::clone(&arc_c));
                    }
                    arc_c
                }
                Err(err_msg) => {
                    self.record_error(gen, err_msg, &on_change);
                    return;
                }
            },
        };

        let mut events = client.bootstrap_events();
        let client_for_boot = Arc::clone(&client);
        let bootstrap_fut = tokio::spawn(async move { client_for_boot.bootstrap().await });

        // Drain bootstrap status updates while bootstrap runs
        tokio::pin!(bootstrap_fut);
        let boot_result: Option<Result<(), String>>;

        loop {
            if self.is_stale_or_shutdown(gen) {
                self.bootstrapping.store(false, Ordering::Release);
                return;
            }

            tokio::select! {
                res = &mut bootstrap_fut => {
                    boot_result = Some(match res {
                        Ok(Ok(())) => Ok(()),
                        Ok(Err(e)) => Err(format!("Tor bootstrap failed: {e}")),
                        Err(e) => Err(format!("Tor bootstrap task failed: {e}")),
                    });
                    break;
                }
                maybe_status = events.next() => {
                    if let Some(bs) = maybe_status {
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
                            *txt = format!("Bootstrapping Tor ({pct}%)");
                        }
                        on_change();
                    }
                }
            }
        }

        if self.is_stale_or_shutdown(gen) {
            self.bootstrapping.store(false, Ordering::Release);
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

    fn create_unbootstrapped_client(&self) -> Result<Arc<TorClient<PreferredRuntime>>, String> {
        let (state_dir, cache_dir) =
            prepare_tor_dirs(&self.data_dir).map_err(|e| e.to_string())?;

        let mut cfg_builder = TorClientConfigBuilder::from_directories(state_dir, cache_dir);
        // Never allow local address connections or local DNS resolution in Arti config.
        cfg_builder
            .address_filter()
            .allow_local_addrs(false)
            .allow_resolving_local_addrs(false);

        let tor_config = cfg_builder
            .build()
            .map_err(|e| format!("failed to build Tor configuration: {e}"))?;

        TorClient::builder()
            .config(tor_config)
            .bootstrap_behavior(BootstrapBehavior::Manual)
            .create_unbootstrapped()
            .map_err(|e| format!("failed to initialize Tor client: {e}"))
    }

    fn record_error(&self, gen: u64, err_msg: String, on_change: &Arc<dyn Fn() + Send + Sync>) {
        if self.is_stale_or_shutdown(gen) {
            self.bootstrapping.store(false, Ordering::Release);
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
        self.shutdown_flag.load(Ordering::Acquire)
            || self.generation.load(Ordering::Acquire) != gen
    }

    /// Connects strictly over Tor (`(host, port)` passed directly to Arti for remote DNS).
    /// Fails closed if Tor is not bootstrapped or if the target violates SSRF/LAN policy.
    pub async fn connect(
        &self,
        host: &str,
        port: u16,
        block_lan_in_tor: bool,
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

        let token = self
            .isolation_token
            .read()
            .map(|g| *g)
            .unwrap_or_else(|_| IsolationToken::new());

        let mut prefs = StreamPrefs::new();
        prefs.set_isolation(token);
        if block_lan_in_tor {
            prefs.connect_to_local_addrs(BoolOrAuto::Explicit(false));
            prefs.resolve_local_addrs(BoolOrAuto::Explicit(false));
        }

        // 3. Pass `(host, port)` directly to Arti so DNS resolution happens remotely on exit node.
        tokio::time::timeout(TOR_CONNECT_TIMEOUT, client.connect_with_prefs((host, port), &prefs))
            .await
            .map_err(|_| TorConnectError::ConnectFailed("Tor stream connect timeout".into()))?
            .map_err(|e| TorConnectError::ConnectFailed(format!("Tor connect failed: {e}")))
    }

    /// Transitions Tor engine to dormant/paused state when leaving Tor mode (without erasing cache).
    pub fn pause(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.bootstrapping.store(false, Ordering::Release);
        if let Ok(mut txt) = self.status_text.write() {
            if self.ready.load(Ordering::Acquire) {
                *txt = "Tor standby".into();
            } else {
                *txt = "Tor idle".into();
            }
        }
    }

    /// Permanently shuts down Tor engine and drops any Arti client handle.
    pub fn shutdown(&self) {
        self.shutdown_flag.store(true, Ordering::Release);
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.ready.store(false, Ordering::Release);
        self.bootstrapping.store(false, Ordering::Release);
        self.bootstrap_percent.store(0, Ordering::Release);
        if let Ok(mut guard) = self.client.write() {
            *guard = None;
        }
    }
}
