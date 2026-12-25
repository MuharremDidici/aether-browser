//! Stub Tor module compiled when the `tor` Cargo feature is disabled, allowing
//! `aether-tunnel` to build without pulling in `arti-client` or `tor-rtcompat`.

use std::fmt;
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::task::{Context, Poll};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::watch;

pub use crate::security::is_onion_supported;

pub const TOR_ENGINE_ID: &str = "tor-disabled";
const TOR_DISABLED_MSG: &str =
    "Tor support is disabled in this build (compiled without the `tor` feature)";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IsolationToken(u64);

impl IsolationToken {
    pub fn new() -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        Self(NEXT_ID.fetch_add(1, Ordering::Relaxed))
    }
}

impl Default for IsolationToken {
    fn default() -> Self {
        Self::new()
    }
}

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

/// Unreachable stream placeholder returned only by the disabled Tor stub.
pub struct DataStream;

impl AsyncRead for DataStream {
    fn poll_read(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        _buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Poll::Ready(Err(io::Error::new(
            io::ErrorKind::Unsupported,
            TOR_DISABLED_MSG,
        )))
    }
}

impl AsyncWrite for DataStream {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        _buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Poll::Ready(Err(io::Error::new(
            io::ErrorKind::Unsupported,
            TOR_DISABLED_MSG,
        )))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Err(io::Error::new(
            io::ErrorKind::Unsupported,
            TOR_DISABLED_MSG,
        )))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

pub(crate) fn sanitize_bridge_lines(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .collect()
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
    Ok(upper)
}

pub struct TorEngine {
    bridges: RwLock<Vec<String>>,
    exit_country: RwLock<String>,
    last_error: RwLock<Option<String>>,
    status_text: RwLock<String>,
    circuit_gen: AtomicU64,
    circuit_tx: watch::Sender<u64>,
}

impl TorEngine {
    pub fn new(_data_dir: PathBuf) -> Self {
        let (circuit_tx, _) = watch::channel(0);
        Self {
            bridges: RwLock::new(Vec::new()),
            exit_country: RwLock::new(String::new()),
            last_error: RwLock::new(None),
            status_text: RwLock::new("Tor disabled".into()),
            circuit_gen: AtomicU64::new(0),
            circuit_tx,
        }
    }

    pub fn bridges(&self) -> Vec<String> {
        self.bridges.read().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn bridge_warnings(&self) -> Vec<BridgeLineError> {
        Vec::new()
    }

    pub fn set_bridges(&self, raw_lines: &[String]) -> (bool, Vec<BridgeLineError>) {
        let sanitized = sanitize_bridge_lines(raw_lines);
        let changed = self
            .bridges
            .write()
            .map(|mut g| {
                let c = *g != sanitized;
                *g = sanitized;
                c
            })
            .unwrap_or(false);
        (changed, Vec::new())
    }

    pub fn exit_country(&self) -> String {
        self.exit_country
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn try_set_exit_country(&self, raw: &str) -> Result<bool, String> {
        let validated = parse_exit_country(raw)?;
        let changed = self
            .exit_country
            .write()
            .map(|mut g| {
                let c = *g != validated;
                *g = validated;
                c
            })
            .unwrap_or(false);
        Ok(changed)
    }

    pub fn set_exit_country(&self, raw: &str) -> bool {
        self.try_set_exit_country(raw).unwrap_or(false)
    }

    pub fn is_ready(&self) -> bool {
        false
    }

    pub fn circuit_generation(&self) -> u64 {
        self.circuit_gen.load(Ordering::Acquire)
    }

    pub fn subscribe_circuit_epoch(&self) -> watch::Receiver<u64> {
        self.circuit_tx.subscribe()
    }

    pub fn snapshot(&self) -> TorStateSnapshot {
        TorStateSnapshot {
            ready: false,
            bootstrapping: false,
            bootstrap_percent: 0,
            status_text: self
                .status_text
                .read()
                .map(|g| g.clone())
                .unwrap_or_else(|_| "Tor disabled".into()),
            last_error: self.last_error.read().ok().and_then(|g| g.clone()),
            circuit_generation: self.circuit_gen.load(Ordering::Acquire),
        }
    }

    pub fn rotate_circuit(&self) -> u64 {
        let next = self.circuit_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.circuit_tx.send(next);
        next
    }

    pub fn invalidate_isolation_host(&self, _host: &str) {}

    pub fn invalidate_isolation_request(&self, _host: &str, _first_party: Option<&str>) {}

    pub fn invalidate_isolation_request_for_workspace(
        &self,
        _host: &str,
        _first_party: Option<&str>,
        _workspace_key: Option<&str>,
    ) {
    }

    pub fn isolation_token_for(&self, _host: &str) -> IsolationToken {
        IsolationToken::new()
    }

    pub fn isolation_token_for_request(
        &self,
        _host: &str,
        _first_party: Option<&str>,
    ) -> IsolationToken {
        IsolationToken::new()
    }

    pub fn isolation_token_for_request_in_workspace(
        &self,
        _host: &str,
        _first_party: Option<&str>,
        _workspace_key: Option<&str>,
    ) -> IsolationToken {
        IsolationToken::new()
    }

    pub fn ensure_bootstrap(
        self: &Arc<Self>,
        _handle: &tokio::runtime::Handle,
        on_change: Arc<dyn Fn() + Send + Sync>,
    ) {
        if let Ok(mut txt) = self.status_text.write() {
            *txt = "Tor disabled (missing `tor` feature)".into();
        }
        if let Ok(mut err) = self.last_error.write() {
            *err = Some(TOR_DISABLED_MSG.into());
        }
        on_change();
    }

    pub async fn connect(
        &self,
        _host: &str,
        _port: u16,
        _block_lan_in_tor: bool,
    ) -> Result<DataStream, TorConnectError> {
        Err(TorConnectError::NotReady(TOR_DISABLED_MSG.into()))
    }

    pub async fn connect_with_first_party(
        &self,
        _host: &str,
        _port: u16,
        _block_lan_in_tor: bool,
        _first_party: Option<&str>,
    ) -> Result<DataStream, TorConnectError> {
        Err(TorConnectError::NotReady(TOR_DISABLED_MSG.into()))
    }

    pub async fn connect_with_first_party_and_workspace(
        &self,
        _host: &str,
        _port: u16,
        _block_lan_in_tor: bool,
        _first_party: Option<&str>,
        _workspace_key: Option<&str>,
        _exit_country_override: Option<&str>,
    ) -> Result<DataStream, TorConnectError> {
        Err(TorConnectError::NotReady(TOR_DISABLED_MSG.into()))
    }

    pub fn pause(&self) {
        if let Ok(mut txt) = self.status_text.write() {
            *txt = "Tor disabled".into();
        }
    }

    pub fn shutdown(&self) {
        self.pause();
    }
}
