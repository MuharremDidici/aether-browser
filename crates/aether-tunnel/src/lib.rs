pub mod doh;
pub mod dpi;
pub mod proxy;
pub mod security;
pub mod tor;

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;
use tokio::sync::watch;

use crate::doh::{ensure_rustls_ring_provider, DohResolver};
use crate::proxy::{
    spawn_standby_port_adoption, start_loopback_proxy_with_preferred_port, ProxySharedState,
};
use crate::tor::TorEngine;

pub use crate::proxy::DEFAULT_PREFERRED_PROXY_PORT;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TunnelMode {
    #[default]
    Off,
    FastDpi,
    Tor,
}

impl TunnelMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::FastDpi => "fast-dpi",
            Self::Tor => "tor",
        }
    }

    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" => Some(Self::Off),
            "fast-dpi" | "fastdpi" => Some(Self::FastDpi),
            "tor" => Some(Self::Tor),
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
}

impl Default for TunnelRuntimeConfig {
    fn default() -> Self {
        Self {
            mode: default_mode_string(),
            auto_connect_on_start: false,
            dpi_split_sni: true,
            dpi_chunk_size: 2,
            block_lan_in_tor: true,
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelTestResult {
    pub ok: bool,
    pub mode: TunnelMode,
    pub latency_ms: Option<u64>,
    pub doh_ok: bool,
    pub message: String,
}

pub type StatusCallback = Arc<dyn Fn(TunnelStatus) + Send + Sync>;

/// Owns the local loopback HTTP/1.1 proxy runtime, DoH resolver, DPI engine, and embedded Tor engine.
pub struct TunnelManager {
    runtime: Mutex<Option<tokio::runtime::Runtime>>,
    rt_handle: tokio::runtime::Handle,
    state: Arc<ProxySharedState>,
    proxy_port: Arc<AtomicU16>,
    shutdown_tx: watch::Sender<bool>,
    shutdown_called: AtomicBool,
    on_status_cb: StatusCallback,
    last_error: RwLock<Option<String>>,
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

    /// Starts the local loopback proxy strictly on `127.0.0.1`, preferring `preferred_port`
    /// when supplied and falling back to an ephemeral port (`0`) if already bound.
    pub fn start_with_preferred_port(
        data_dir: impl AsRef<Path>,
        initial_mode: TunnelMode,
        initial_config: TunnelRuntimeConfig,
        doh_provider: impl Into<String>,
        doh_custom_url: impl Into<String>,
        on_status_cb: StatusCallback,
        preferred_port: Option<u16>,
    ) -> Result<Self, String> {
        ensure_rustls_ring_provider();

        let data_dir_buf = data_dir.as_ref().to_path_buf();
        if data_dir_buf.as_os_str().is_empty() {
            return Err("tunnel data_dir cannot be empty".into());
        }

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("aether-tunnel")
            .enable_all()
            .build()
            .map_err(|e| format!("failed to build tunnel async runtime: {e}"))?;

        let rt_handle = runtime.handle().clone();
        let doh_provider_str = doh_provider.into();
        let doh_custom_str = doh_custom_url.into();
        let doh = Arc::new(DohResolver::new(&doh_provider_str, &doh_custom_str));
        let tor = Arc::new(TorEngine::new(data_dir_buf));
        let mut clean_cfg = initial_config.sanitized();
        clean_cfg.mode = initial_mode.as_str().to_string();

        let state = Arc::new(ProxySharedState {
            mode: RwLock::new(initial_mode),
            config: RwLock::new(clean_cfg),
            doh,
            tor,
            active_connections: std::sync::atomic::AtomicU32::new(0),
            bytes_proxied: std::sync::atomic::AtomicU64::new(0),
            shutting_down: AtomicBool::new(false),
        });

        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let bound_port = runtime.block_on(start_loopback_proxy_with_preferred_port(
            Arc::clone(&state),
            shutdown_rx,
            preferred_port,
        ))?;

        let manager = Self {
            runtime: Mutex::new(Some(runtime)),
            rt_handle,
            state,
            proxy_port: Arc::new(AtomicU16::new(bound_port)),
            shutdown_tx,
            shutdown_called: AtomicBool::new(false),
            on_status_cb,
            last_error: RwLock::new(None),
        };

        if initial_mode == TunnelMode::Tor {
            manager.trigger_tor_bootstrap();
        }
        manager.emit_status();
        Ok(manager)
    }

    /// Watches `port` on `127.0.0.1` and binds it once freed by a prior owner process.
    pub fn adopt_port_when_free(&self, port: u16, on_adopted: Arc<dyn Fn(u16) + Send + Sync>) {
        if self.shutdown_called.load(Ordering::Acquire) || port == 0 || port == self.proxy_port() {
            return;
        }
        let proxy_port_ref = Arc::clone(&self.proxy_port);
        let state = Arc::clone(&self.state);
        let shutdown_rx = self.shutdown_tx.subscribe();
        let _guard = self.rt_handle.enter();
        spawn_standby_port_adoption(
            port,
            state,
            shutdown_rx,
            Arc::new(move |adopted_port| {
                proxy_port_ref.store(adopted_port, Ordering::Release);
                on_adopted(adopted_port);
            }),
        );
    }

    pub fn proxy_port(&self) -> u16 {
        self.proxy_port.load(Ordering::Acquire)
    }

    pub fn config(&self) -> TunnelRuntimeConfig {
        self.state.current_config()
    }

    pub fn status(&self) -> TunnelStatus {
        let mode = self.state.current_mode();
        let tor_snap = self.state.tor.snapshot();
        let mgr_err = self.last_error.read().ok().and_then(|g| g.clone());

        let (state, last_error) = match mode {
            TunnelMode::Off => (TunnelConnectionState::Off, mgr_err),
            TunnelMode::FastDpi => (TunnelConnectionState::Connected, mgr_err),
            TunnelMode::Tor => {
                if let Some(tor_err) = tor_snap.last_error.clone() {
                    (TunnelConnectionState::Error, Some(tor_err))
                } else if tor_snap.ready {
                    (TunnelConnectionState::Connected, None)
                } else {
                    (TunnelConnectionState::Connecting, mgr_err)
                }
            }
        };

        TunnelStatus {
            mode,
            state,
            proxy_port: self.proxy_port(),
            tor_bootstrap_percent: tor_snap.bootstrap_percent,
            tor_status_text: tor_snap.status_text,
            active_connections: self.state.active_connections.load(Ordering::Relaxed),
            bytes_proxied: self.state.bytes_proxied.load(Ordering::Relaxed),
            doh_provider: self.state.doh.provider_id(),
            last_error,
        }
    }

    pub fn set_mode(&self, mode: TunnelMode) -> Result<TunnelStatus, String> {
        if self.shutdown_called.load(Ordering::Acquire) {
            return Err("tunnel manager has been shut down".into());
        }

        if let Ok(mut guard) = self.state.mode.write() {
            *guard = mode;
        }
        if let Ok(mut cfg) = self.state.config.write() {
            cfg.mode = mode.as_str().to_string();
        }
        if let Ok(mut err) = self.last_error.write() {
            *err = None;
        }

        match mode {
            TunnelMode::Tor => self.trigger_tor_bootstrap(),
            TunnelMode::Off | TunnelMode::FastDpi => self.state.tor.pause(),
        }

        let status = self.status();
        (self.on_status_cb)(status.clone());
        Ok(status)
    }

    pub fn update_config(&self, config: TunnelRuntimeConfig) -> TunnelStatus {
        let sanitized = config.sanitized();
        if let Ok(mut guard) = self.state.config.write() {
            *guard = sanitized;
        }
        let status = self.status();
        (self.on_status_cb)(status.clone());
        status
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

    pub fn new_tor_circuit(&self) -> Result<(), String> {
        if self.shutdown_called.load(Ordering::Acquire) {
            return Err("tunnel manager has been shut down".into());
        }
        self.state.tor.rotate_circuit();
        if self.state.current_mode() == TunnelMode::Tor && !self.state.tor.is_ready() {
            self.trigger_tor_bootstrap();
        }
        self.emit_status();
        Ok(())
    }

    pub fn test_connection(&self) -> TunnelTestResult {
        let mode = self.state.current_mode();
        if self.shutdown_called.load(Ordering::Acquire) {
            return TunnelTestResult {
                ok: false,
                mode,
                latency_ms: None,
                doh_ok: false,
                message: "Tunnel manager has been shut down".into(),
            };
        }
        let port = self.proxy_port();
        let state = Arc::clone(&self.state);

        self.rt_handle.block_on(async move {
            match mode {
                TunnelMode::Off => {
                    let started = Instant::now();
                    let proxy_ok = tokio::time::timeout(
                        Duration::from_secs(2),
                        TcpStream::connect(("127.0.0.1", port)),
                    )
                    .await
                    .map(|r| r.is_ok())
                    .unwrap_or(false);
                    let latency = started.elapsed().as_millis() as u64;
                    let doh_ok = state.doh.health_check().await.is_ok();
                    TunnelTestResult {
                        ok: proxy_ok,
                        mode,
                        latency_ms: if proxy_ok { Some(latency) } else { None },
                        doh_ok,
                        message: if proxy_ok {
                            "Direct loopback proxy ready".into()
                        } else {
                            "Local proxy unreachable".into()
                        },
                    }
                }
                TunnelMode::FastDpi => match state.doh.health_check().await {
                    Ok(ms) => TunnelTestResult {
                        ok: true,
                        mode,
                        latency_ms: Some(ms),
                        doh_ok: true,
                        message: "Fast DPI + Bootstrapped DoH healthy".into(),
                    },
                    Err(e) => TunnelTestResult {
                        ok: false,
                        mode,
                        latency_ms: None,
                        doh_ok: false,
                        message: format!("DoH check failed: {e}"),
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
                        };
                    }
                    let block_lan = state.current_config().block_lan_in_tor;
                    let started = Instant::now();
                    match state.tor.connect("example.com", 80, block_lan).await {
                        Ok(_) => TunnelTestResult {
                            ok: true,
                            mode,
                            latency_ms: Some(started.elapsed().as_millis() as u64),
                            doh_ok: true,
                            message: "Tor circuit and remote DNS healthy".into(),
                        },
                        Err(e) => TunnelTestResult {
                            ok: false,
                            mode,
                            latency_ms: None,
                            doh_ok: false,
                            message: format!("Tor connection check failed: {e}"),
                        },
                    }
                }
            }
        })
    }

    pub fn shutdown(&self) {
        if self.shutdown_called.swap(true, Ordering::AcqRel) {
            return;
        }
        self.state.shutting_down.store(true, Ordering::Release);
        let _ = self.shutdown_tx.send(true);
        self.state.tor.shutdown();
        if let Ok(mut mode) = self.state.mode.write() {
            *mode = TunnelMode::Off;
        }
        self.emit_status();
        if let Ok(mut guard) = self.runtime.lock() {
            if let Some(rt) = guard.take() {
                rt.shutdown_timeout(Duration::from_millis(300));
            }
        }
    }

    fn trigger_tor_bootstrap(&self) {
        if self.shutdown_called.load(Ordering::Acquire) {
            return;
        }
        let state = Arc::clone(&self.state);
        let cb = Arc::clone(&self.on_status_cb);
        let port_ref = Arc::clone(&self.proxy_port);
        let last_error = Arc::new(self.last_error.read().ok().and_then(|g| g.clone()));
        let notify_fn: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let mode = state.current_mode();
            let tor_snap = state.tor.snapshot();
            let (conn_state, err_val) = match mode {
                TunnelMode::Off => (TunnelConnectionState::Off, (*last_error).clone()),
                TunnelMode::FastDpi => (TunnelConnectionState::Connected, (*last_error).clone()),
                TunnelMode::Tor => {
                    if let Some(e) = tor_snap.last_error.clone() {
                        (TunnelConnectionState::Error, Some(e))
                    } else if tor_snap.ready {
                        (TunnelConnectionState::Connected, None)
                    } else {
                        (TunnelConnectionState::Connecting, (*last_error).clone())
                    }
                }
            };
            cb(TunnelStatus {
                mode,
                state: conn_state,
                proxy_port: port_ref.load(Ordering::Acquire),
                tor_bootstrap_percent: tor_snap.bootstrap_percent,
                tor_status_text: tor_snap.status_text,
                active_connections: state.active_connections.load(Ordering::Relaxed),
                bytes_proxied: state.bytes_proxied.load(Ordering::Relaxed),
                doh_provider: state.doh.provider_id(),
                last_error: err_val,
            });
        });

        self.state.tor.ensure_bootstrap(&self.rt_handle, notify_fn);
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
