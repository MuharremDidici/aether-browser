use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use subtle::ConstantTimeEq;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, Semaphore};
use tokio::task::JoinSet;

use crate::doh::DohResolver;
use crate::dpi::{read_tls_client_hello, write_initial_flight, write_initial_http_request};
use crate::security::{
    check_resolved_socket_addr_ports, is_blocked_ip, is_cloud_metadata_target,
    is_lan_or_local_host, is_onion_host, is_self_loop_target_ports, parse_connect_target,
    parse_http_proxy_target, validate_non_tor_target, SecurityError, MAX_CONCURRENT_CONNECTIONS,
    MAX_HEADER_BYTES,
};
use crate::tor::{TorConnectError, TorEngine};
use crate::upstream::{connect_via_upstream_ports, parse_upstream_proxy_url};
use crate::{TunnelMode, TunnelRuntimeConfig};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const HAPPY_EYEBALLS_DELAY: Duration = Duration::from_millis(250);
const MAX_CONNECT_CANDIDATES: usize = 6;
const RELAY_IDLE_TIMEOUT: Duration = Duration::from_secs(180);
const RELAY_BUF_SIZE: usize = 64 * 1024;
const RELAY_WATCHDOG_INTERVAL: Duration = Duration::from_secs(5);
const MAX_OVERLOAD_RESPONDER_TASKS: usize = 32;
const AUTH_FAILURE_WINDOW: Duration = Duration::from_secs(30);
const AUTH_LOCKOUT_DURATION: Duration = Duration::from_secs(10);
const AUTH_MAX_FAILURES_BEFORE_CLOSE: u32 = 5;
const AUTH_MAX_TRACKED_SOURCES: usize = 1024;

#[derive(Debug, Clone, Copy)]
pub struct AuthFailureEntry {
    failures: u32,
    window_started: Instant,
    locked_until: Option<Instant>,
}

/// Shared runtime state read by the local loopback HTTP/1.1 switchboard proxy.
pub struct ProxySharedState {
    pub mode: RwLock<TunnelMode>,
    pub config: RwLock<TunnelRuntimeConfig>,
    pub doh: Arc<DohResolver>,
    pub tor: Arc<TorEngine>,
    pub active_connections: AtomicU32,
    pub bytes_proxied: AtomicU64,
    pub blocked_leaks: AtomicU64,
    pub shutting_down: AtomicBool,
    pub mode_epoch: AtomicU64,
    pub mode_epoch_tx: watch::Sender<u64>,
    pub local_proxy_port: AtomicU16,
    pub bound_proxy_ports: RwLock<Vec<u16>>,
    pub proxy_auth_token: RwLock<Option<String>>,
    pub proxy_auth_realm: RwLock<Option<String>>,
    pub proxy_config_error: RwLock<Option<String>>,
    pub auth_failures: Mutex<HashMap<IpAddr, AuthFailureEntry>>,
}

/// Alias for `ProxySharedState`.
pub type ProxyState = ProxySharedState;

impl ProxySharedState {
    pub fn current_mode(&self) -> TunnelMode {
        self.mode.read().map(|g| *g).unwrap_or(TunnelMode::Off)
    }

    pub fn current_config(&self) -> TunnelRuntimeConfig {
        self.config.read().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn current_proxy_auth_token(&self) -> Option<String> {
        self.proxy_auth_token
            .read()
            .ok()
            .and_then(|g| g.clone())
            .filter(|t| !t.is_empty())
    }

    pub fn set_proxy_auth_token(&self, token: Option<String>) {
        if let Ok(mut guard) = self.proxy_auth_token.write() {
            *guard = token.filter(|t| !t.is_empty());
        }
        if let Ok(mut failures) = self.auth_failures.lock() {
            failures.clear();
        }
    }

    pub(crate) fn check_auth_rate_limit(&self, peer_ip: IpAddr) -> Option<Duration> {
        let now = Instant::now();
        let mut guard = self.auth_failures.lock().ok()?;
        let entry = guard.get(&peer_ip).copied()?;
        if let Some(until) = entry.locked_until {
            if until > now {
                return Some(Duration::from_millis(150));
            }
            guard.remove(&peer_ip);
        }
        None
    }

    pub(crate) fn record_auth_failure(&self, peer_ip: IpAddr) -> (bool, Duration) {
        let now = Instant::now();
        let Ok(mut guard) = self.auth_failures.lock() else {
            return (false, Duration::ZERO);
        };
        if guard.len() >= AUTH_MAX_TRACKED_SOURCES && !guard.contains_key(&peer_ip) {
            guard.retain(|_, v| {
                v.locked_until.is_some_and(|u| u > now)
                    || now.saturating_duration_since(v.window_started) < AUTH_FAILURE_WINDOW
            });
            if guard.len() >= AUTH_MAX_TRACKED_SOURCES {
                guard.clear();
            }
        }
        let entry = guard.entry(peer_ip).or_insert(AuthFailureEntry {
            failures: 0,
            window_started: now,
            locked_until: None,
        });
        if now.saturating_duration_since(entry.window_started) >= AUTH_FAILURE_WINDOW {
            entry.failures = 0;
            entry.window_started = now;
            entry.locked_until = None;
        }
        entry.failures = entry.failures.saturating_add(1);
        if entry.failures > AUTH_MAX_FAILURES_BEFORE_CLOSE {
            entry.locked_until = Some(now + AUTH_LOCKOUT_DURATION);
            (true, Duration::from_millis(150))
        } else {
            let backoff = if entry.failures <= 2 {
                Duration::ZERO
            } else {
                Duration::from_millis(50 * u64::from(entry.failures - 2))
                    .min(Duration::from_millis(250))
            };
            (false, backoff)
        }
    }

    pub(crate) fn clear_auth_failures(&self, peer_ip: IpAddr) {
        if let Ok(mut guard) = self.auth_failures.lock() {
            guard.remove(&peer_ip);
        }
    }

    pub fn set_proxy_auth_credentials(&self, token: Option<String>, realm: Option<String>) {
        self.set_proxy_auth_token(token);
        let sanitized_realm = realm
            .map(|r| {
                r.chars()
                    .filter(|&c| !c.is_control() && c != '"' && c != '\\')
                    .collect::<String>()
            })
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty());
        if let Ok(mut guard) = self.proxy_auth_realm.write() {
            *guard = sanitized_realm;
        }
    }

    pub fn current_proxy_auth_realm(&self) -> Option<String> {
        self.proxy_auth_realm
            .read()
            .ok()
            .and_then(|g| g.clone())
            .filter(|r| !r.is_empty())
    }

    pub fn current_proxy_config_error(&self) -> Option<String> {
        self.proxy_config_error.read().ok().and_then(|g| g.clone())
    }

    pub fn set_proxy_config_error(&self, err: Option<String>) {
        if let Ok(mut guard) = self.proxy_config_error.write() {
            *guard = err;
        }
    }

    pub fn bump_mode_epoch(&self) -> u64 {
        let next = self.mode_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.mode_epoch_tx.send(next);
        next
    }

    pub fn subscribe_mode_epoch(&self) -> watch::Receiver<u64> {
        self.mode_epoch_tx.subscribe()
    }

    pub fn add_bound_proxy_port(&self, port: u16) {
        if port == 0 {
            return;
        }
        if let Ok(mut guard) = self.bound_proxy_ports.write() {
            if !guard.contains(&port) {
                guard.push(port);
            }
        }
    }

    pub fn bound_proxy_ports_snapshot(&self) -> Vec<u16> {
        let mut ports = self
            .bound_proxy_ports
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();
        let primary = self.local_proxy_port.load(Ordering::Acquire);
        if primary != 0 && !ports.contains(&primary) {
            ports.push(primary);
        }
        ports
    }
}

struct ActiveConnGuard {
    counter: Arc<ProxySharedState>,
}

impl ActiveConnGuard {
    fn enter(state: Arc<ProxySharedState>) -> Self {
        state.active_connections.fetch_add(1, Ordering::Relaxed);
        Self { counter: state }
    }
}

impl Drop for ActiveConnGuard {
    fn drop(&mut self) {
        self.counter
            .active_connections
            .fetch_sub(1, Ordering::Relaxed);
    }
}

/// Default loopback port preferred by desktop browser launches so WebView2 processes
/// sharing profile directories keep stable `--proxy-server` arguments across windows.
pub const DEFAULT_PREFERRED_PROXY_PORT: u16 = 47189;

async fn wait_for_shutdown(rx: &mut watch::Receiver<bool>) {
    while !*rx.borrow() {
        if rx.changed().await.is_err() {
            break;
        }
    }
}

async fn wait_for_epoch_change(rx: &mut watch::Receiver<u64>, initial: u64) {
    while *rx.borrow() == initial {
        if rx.changed().await.is_err() {
            break;
        }
    }
}

/// Spawns the accept loop for a bound `127.0.0.1` listener, cancelling active relay tasks
/// immediately when `shutdown_rx` becomes `true`.
pub fn spawn_listener_accept_loop(
    listener: TcpListener,
    state: Arc<ProxySharedState>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_CONNECTIONS));
    let overload_semaphore = Arc::new(Semaphore::new(MAX_OVERLOAD_RESPONDER_TASKS));

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = wait_for_shutdown(&mut shutdown_rx) => {
                    break;
                }
                accept_res = listener.accept() => {
                    match accept_res {
                        Ok((stream, _peer)) => {
                            let Ok(permit) = Arc::clone(&semaphore).try_acquire_owned() else {
                                if let Ok(overload_permit) =
                                    Arc::clone(&overload_semaphore).try_acquire_owned()
                                {
                                    tokio::spawn(async move {
                                        let _overload_permit = overload_permit;
                                        let mut s = stream;
                                        let _ = tokio::time::timeout(
                                            Duration::from_secs(2),
                                            write_http_error(
                                                &mut s,
                                                503,
                                                "Service Unavailable",
                                                "Too many concurrent connections",
                                            ),
                                        )
                                        .await;
                                    });
                                }
                                continue;
                            };

                            let conn_state = Arc::clone(&state);
                            let mut conn_shutdown = shutdown_rx.clone();
                            tokio::spawn(async move {
                                let _permit = permit;
                                let _guard = ActiveConnGuard::enter(Arc::clone(&conn_state));
                                tokio::select! {
                                    _ = wait_for_shutdown(&mut conn_shutdown) => {}
                                    _ = handle_client(stream, conn_state) => {}
                                }
                            });
                        }
                        Err(_) => {
                            if *shutdown_rx.borrow() || state.shutting_down.load(Ordering::Acquire) {
                                break;
                            }
                            tokio::time::sleep(Duration::from_millis(25)).await;
                        }
                    }
                }
            }
        }
    });
}

/// Binds a non-blocking `std::net::TcpListener` strictly on `127.0.0.1` (preferring
/// `preferred_port` and falling back to an ephemeral port if unavailable). On Windows,
/// enforces `SO_EXCLUSIVEADDRUSE` via `ws2_32::setsockopt` prior to `bind()`.
pub(crate) fn bind_std_loopback_listener(
    preferred_port: Option<u16>,
) -> Result<(std::net::TcpListener, u16), String> {
    let bind_port = |port: u16| -> std::io::Result<std::net::TcpListener> {
        #[cfg(target_os = "windows")]
        {
            win_sock_exclusive::bind_exclusive_loopback(port)
        }
        #[cfg(not(target_os = "windows"))]
        {
            std::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port)))
        }
    };

    let listener = match preferred_port.filter(|p| *p > 0) {
        Some(port) => match bind_port(port) {
            Ok(l) => l,
            Err(_) => bind_port(0)
                .map_err(|e| format!("failed to bind loopback proxy on 127.0.0.1:0: {e}"))?,
        },
        None => bind_port(0)
            .map_err(|e| format!("failed to bind loopback proxy on 127.0.0.1:0: {e}"))?,
    };
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("failed to set loopback listener non-blocking: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("failed to read proxy local address: {e}"))?
        .port();
    Ok((listener, port))
}

/// Polls every 1.5s to adopt `port` on `127.0.0.1` once a prior browser instance exits and
/// releases it, seamlessly taking over shared loopback proxy traffic for existing tabs.
pub fn spawn_standby_port_adoption(
    port: u16,
    state: Arc<ProxySharedState>,
    mut shutdown_rx: watch::Receiver<bool>,
    on_adopted: Arc<dyn Fn(u16) + Send + Sync>,
) {
    if port == 0 {
        return;
    }
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = wait_for_shutdown(&mut shutdown_rx) => break,
                _ = tokio::time::sleep(Duration::from_millis(1500)) => {
                    if *shutdown_rx.borrow() || state.shutting_down.load(Ordering::Acquire) {
                        break;
                    }
                    let adopted = {
                        #[cfg(target_os = "windows")]
                        let res = win_sock_exclusive::bind_exclusive_loopback(port);
                        #[cfg(not(target_os = "windows"))]
                        let res = std::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port)));
                        res.and_then(|l| {
                            l.set_nonblocking(true)?;
                            TcpListener::from_std(l)
                        })
                    };
                    if let Ok(listener) = adopted {
                        on_adopted(port);
                        spawn_listener_accept_loop(listener, state, shutdown_rx);
                        break;
                    }
                }
            }
        }
    });
}

/// Binds the local loopback proxy strictly on `127.0.0.1:0` and spawns the accept loop.
pub async fn start_loopback_proxy(
    state: Arc<ProxySharedState>,
    shutdown_rx: watch::Receiver<bool>,
) -> Result<u16, String> {
    start_loopback_proxy_with_preferred_port(state, shutdown_rx, None).await
}

/// Binds the local loopback proxy strictly on `127.0.0.1`, trying `preferred_port` first if
/// provided and falling back to an ephemeral port (`127.0.0.1:0`) if that port is already in use.
pub async fn start_loopback_proxy_with_preferred_port(
    state: Arc<ProxySharedState>,
    shutdown_rx: watch::Receiver<bool>,
    preferred_port: Option<u16>,
) -> Result<u16, String> {
    let (std_listener, port) = bind_std_loopback_listener(preferred_port)?;
    let listener = TcpListener::from_std(std_listener)
        .map_err(|e| format!("failed to adopt loopback proxy listener: {e}"))?;

    spawn_listener_accept_loop(listener, state, shutdown_rx);

    Ok(port)
}

async fn handle_client(mut client: TcpStream, state: Arc<ProxySharedState>) -> std::io::Result<()> {
    let _ = client.set_nodelay(true);
    let peer_ip = client
        .peer_addr()
        .map(|addr| addr.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));

    if state.current_proxy_auth_token().is_some() {
        if let Some(backoff) = state.check_auth_rate_limit(peer_ip) {
            tokio::time::sleep(backoff).await;
            return Ok(());
        }
    }

    let (head_bytes, leftover) = match read_http_head(&mut client).await {
        Ok(Some(res)) => res,
        Ok(None) => return Ok(()),
        Err(HeadReadError::TooLarge) => {
            write_http_error(
                &mut client,
                431,
                "Request Header Fields Too Large",
                "Proxy header exceeded 16 KiB limit",
            )
            .await?;
            return Ok(());
        }
        Err(HeadReadError::Timeout) => {
            write_http_error(&mut client, 408, "Request Timeout", "Header read timeout").await?;
            return Ok(());
        }
        Err(HeadReadError::Invalid) => {
            write_http_error(&mut client, 400, "Bad Request", "Malformed HTTP request").await?;
            return Ok(());
        }
    };

    let head_str = match std::str::from_utf8(&head_bytes) {
        Ok(s) => s,
        Err(_) => {
            write_http_error(&mut client, 400, "Bad Request", "Non-UTF8 request headers").await?;
            return Ok(());
        }
    };

    let mut lines = head_str.split("\r\n");
    let request_line = match lines.next() {
        Some(l) if !l.is_empty() => l,
        _ => {
            write_http_error(&mut client, 400, "Bad Request", "Missing request line").await?;
            return Ok(());
        }
    };

    if request_line
        .chars()
        .any(|c| c == '\r' || c == '\n' || c == '\0' || c.is_control())
    {
        write_http_error(
            &mut client,
            400,
            "Bad Request",
            "Malformed HTTP request line",
        )
        .await?;
        return Ok(());
    }

    let mut parts = request_line.split(' ');
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let version = parts.next().unwrap_or("");
    if parts.next().is_some()
        || method.is_empty()
        || target.is_empty()
        || !(version == "HTTP/1.1" || version == "HTTP/1.0")
    {
        write_http_error(&mut client, 400, "Bad Request", "Invalid HTTP request line").await?;
        return Ok(());
    }

    let header_lines: Vec<&str> = lines.filter(|l| !l.is_empty()).collect();

    if let Some(expected_token) = state.current_proxy_auth_token() {
        if !verify_proxy_auth_header(&header_lines, &expected_token) {
            let (should_close, backoff) = state.record_auth_failure(peer_ip);
            if !backoff.is_zero() {
                tokio::time::sleep(backoff).await;
            }
            if should_close {
                return Ok(());
            }
            let realm = state.current_proxy_auth_realm();
            write_proxy_auth_required(&mut client, realm.as_deref()).await?;
            return Ok(());
        }
        state.clear_auth_failures(peer_ip);
    }

    if method.eq_ignore_ascii_case("CONNECT") {
        let strict_no_lan = has_strict_no_lan_header(&header_lines);
        let first_party = extract_first_party_header(&header_lines);
        handle_connect(
            client,
            target,
            leftover,
            state,
            strict_no_lan,
            first_party.as_deref(),
        )
        .await
    } else {
        handle_plain_http(
            client,
            method,
            target,
            version,
            &header_lines,
            leftover,
            state,
        )
        .await
    }
}

async fn write_connect_error(
    client: &mut TcpStream,
    state: &ProxySharedState,
    err: ConnectError,
) -> std::io::Result<()> {
    match err {
        ConnectError::Security(sec) => {
            state.blocked_leaks.fetch_add(1, Ordering::Relaxed);
            write_http_error(client, 403, "Forbidden", &sec.to_string()).await
        }
        ConnectError::Io(_) => {
            write_http_error(client, 502, "Bad Gateway", "Upstream connect failed").await
        }
    }
}

enum TunnelConnectErr {
    DohFailed,
    Connect(ConnectError),
}

fn has_strict_no_lan_header(header_lines: &[&str]) -> bool {
    header_lines.iter().any(|line| {
        line.split_once(':').is_some_and(|(name, val)| {
            name.trim().eq_ignore_ascii_case("x-aether-no-lan")
                && matches!(val.trim().to_ascii_lowercase().as_str(), "1" | "true")
        })
    })
}

fn extract_first_party_header(header_lines: &[&str]) -> Option<String> {
    for line in header_lines {
        if let Some((name, val)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("x-aether-first-party") {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    None
}

async fn connect_doh_or_direct(
    host: &str,
    port: u16,
    local_ports: &[u16],
    doh: &DohResolver,
    use_doh_if_public: bool,
    block_private_ips: bool,
) -> Result<TcpStream, TunnelConnectErr> {
    if let Err(sec) = validate_non_tor_target(host) {
        return Err(TunnelConnectErr::Connect(ConnectError::Security(sec)));
    }
    let is_local_target = host.parse::<IpAddr>().is_ok() || is_lan_or_local_host(host);
    if use_doh_if_public && !is_local_target {
        let ips = doh
            .resolve_host(host)
            .await
            .map_err(|_| TunnelConnectErr::DohFailed)?;
        connect_via_addrs(&ips, port, local_ports, true)
            .await
            .map_err(TunnelConnectErr::Connect)
    } else {
        let effective_block_private = block_private_ips || !is_local_target;
        connect_direct(host, port, local_ports, effective_block_private)
            .await
            .map_err(TunnelConnectErr::Connect)
    }
}

async fn write_tunnel_connect_error(
    client: &mut TcpStream,
    state: &ProxySharedState,
    err: TunnelConnectErr,
) -> std::io::Result<()> {
    match err {
        TunnelConnectErr::DohFailed => {
            write_http_error(client, 502, "Bad Gateway", "DoH resolution failed").await
        }
        TunnelConnectErr::Connect(e) => write_connect_error(client, state, e).await,
    }
}

async fn write_with_handshake_timeout<W: AsyncWrite + Unpin>(
    stream: &mut W,
    bytes: &[u8],
    flush: bool,
) -> std::io::Result<()> {
    tokio::time::timeout(HANDSHAKE_TIMEOUT, async {
        stream.write_all(bytes).await?;
        if flush {
            stream.flush().await?;
        }
        Ok::<(), std::io::Error>(())
    })
    .await
    .map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "proxy handshake write timeout",
        )
    })?
}

async fn handle_connect(
    mut client: TcpStream,
    target: &str,
    leftover: Vec<u8>,
    state: Arc<ProxySharedState>,
    strict_no_lan: bool,
    first_party: Option<&str>,
) -> std::io::Result<()> {
    let (host, port) = match parse_connect_target(target) {
        Ok(parsed) => parsed,
        Err(_) => {
            write_http_error(&mut client, 400, "Bad Request", "Invalid CONNECT target").await?;
            return Ok(());
        }
    };
    if is_cloud_metadata_target(&host) || (strict_no_lan && is_lan_or_local_host(&host)) {
        state.blocked_leaks.fetch_add(1, Ordering::Relaxed);
        write_http_error(
            &mut client,
            403,
            "Forbidden",
            "Cloud metadata target blocked",
        )
        .await?;
        return Ok(());
    }
    let local_ports = state.bound_proxy_ports_snapshot();
    if is_self_loop_target_ports(&host, port, &local_ports) {
        write_http_error(
            &mut client,
            403,
            "Forbidden",
            "Self-referential proxy loop blocked",
        )
        .await?;
        return Ok(());
    }

    let mut mode_rx = state.subscribe_mode_epoch();
    let initial_mode_epoch = *mode_rx.borrow();
    let mode = state.current_mode();
    let cfg = state.current_config();

    if mode != TunnelMode::Tor && is_onion_host(&host) {
        state.blocked_leaks.fetch_add(1, Ordering::Relaxed);
        write_http_error(
            &mut client,
            403,
            "Forbidden",
            ".onion hidden services are only permitted in Tor mode (clearnet DNS leak blocked)",
        )
        .await?;
        return Ok(());
    }

    match mode {
        TunnelMode::Off => {
            let mut upstream = match connect_direct(&host, port, &local_ports, strict_no_lan).await
            {
                Ok(s) => s,
                Err(e) => {
                    write_connect_error(&mut client, &state, e).await?;
                    return Ok(());
                }
            };
            write_with_handshake_timeout(
                &mut client,
                b"HTTP/1.1 200 Connection Established\r\n\r\n",
                false,
            )
            .await?;
            if !leftover.is_empty() {
                write_with_handshake_timeout(&mut upstream, &leftover, false).await?;
                state
                    .bytes_proxied
                    .fetch_add(leftover.len() as u64, Ordering::Relaxed);
            }
            relay_until_mode_change(
                &mut client,
                &mut upstream,
                &state.bytes_proxied,
                &mut mode_rx,
                initial_mode_epoch,
                None,
                false,
            )
            .await
        }
        TunnelMode::Doh => {
            let mut upstream = match connect_doh_or_direct(
                &host,
                port,
                &local_ports,
                &state.doh,
                true,
                strict_no_lan,
            )
            .await
            {
                Ok(s) => s,
                Err(e) => {
                    write_tunnel_connect_error(&mut client, &state, e).await?;
                    return Ok(());
                }
            };
            write_with_handshake_timeout(
                &mut client,
                b"HTTP/1.1 200 Connection Established\r\n\r\n",
                false,
            )
            .await?;
            if !leftover.is_empty() {
                write_with_handshake_timeout(&mut upstream, &leftover, false).await?;
                state
                    .bytes_proxied
                    .fetch_add(leftover.len() as u64, Ordering::Relaxed);
            }
            relay_until_mode_change(
                &mut client,
                &mut upstream,
                &state.bytes_proxied,
                &mut mode_rx,
                initial_mode_epoch,
                None,
                false,
            )
            .await
        }
        TunnelMode::FastDpi => {
            let mut upstream = match connect_doh_or_direct(
                &host,
                port,
                &local_ports,
                &state.doh,
                state.doh.is_enabled(),
                strict_no_lan,
            )
            .await
            {
                Ok(s) => s,
                Err(e) => {
                    write_tunnel_connect_error(&mut client, &state, e).await?;
                    return Ok(());
                }
            };
            let _ = upstream.set_nodelay(true);

            write_with_handshake_timeout(
                &mut client,
                b"HTTP/1.1 200 Connection Established\r\n\r\n",
                false,
            )
            .await?;

            if cfg.dpi_split_sni {
                // Capture the full initial TLS ClientHello record (up to 16 KiB + 5) so SNI record splitting applies.
                // If idle preconnect times out with an empty buffer, fall through directly to relay.
                let initial_buf =
                    read_tls_client_hello(&mut client, leftover, HANDSHAKE_TIMEOUT).await?;
                if !initial_buf.is_empty() {
                    tokio::time::timeout(
                        HANDSHAKE_TIMEOUT,
                        write_initial_flight(
                            &mut upstream,
                            &initial_buf,
                            cfg.dpi_split_sni,
                            cfg.dpi_chunk_size,
                        ),
                    )
                    .await
                    .map_err(|_| {
                        std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            "proxy handshake write timeout",
                        )
                    })??;
                    state
                        .bytes_proxied
                        .fetch_add(initial_buf.len() as u64, Ordering::Relaxed);
                }
            } else if !leftover.is_empty() {
                write_with_handshake_timeout(&mut upstream, &leftover, false).await?;
                state
                    .bytes_proxied
                    .fetch_add(leftover.len() as u64, Ordering::Relaxed);
            }

            relay_until_mode_change(
                &mut client,
                &mut upstream,
                &state.bytes_proxied,
                &mut mode_rx,
                initial_mode_epoch,
                None,
                false,
            )
            .await
        }
        TunnelMode::Tor => {
            let mut circuit_rx = state.tor.subscribe_circuit_epoch();
            let initial_circuit_epoch = *circuit_rx.borrow();
            // Fail-closed: NEVER resolve locally or fall back to direct/DoH/FastDpi.
            let mut tor_stream = match state
                .tor
                .connect_with_first_party(
                    &host,
                    port,
                    cfg.block_lan_in_tor || strict_no_lan,
                    first_party,
                )
                .await
            {
                Ok(s) => s,
                Err(TorConnectError::BlockedTarget(msg)) => {
                    state.blocked_leaks.fetch_add(1, Ordering::Relaxed);
                    let err_body = if msg.contains(".onion") {
                        msg.as_str()
                    } else {
                        "Target blocked by Tor LAN/SSRF protection"
                    };
                    write_http_error(&mut client, 403, "Forbidden", err_body).await?;
                    return Ok(());
                }
                Err(TorConnectError::NotReady(_)) => {
                    write_http_error(
                        &mut client,
                        503,
                        "Service Unavailable",
                        "Tor is unavailable or still bootstrapping (fail-closed)",
                    )
                    .await?;
                    return Ok(());
                }
                Err(TorConnectError::ConnectFailed(_)) => {
                    write_http_error(
                        &mut client,
                        502,
                        "Bad Gateway",
                        "Tor exit stream connection failed",
                    )
                    .await?;
                    return Ok(());
                }
            };

            write_with_handshake_timeout(
                &mut client,
                b"HTTP/1.1 200 Connection Established\r\n\r\n",
                false,
            )
            .await?;
            if !leftover.is_empty() {
                write_with_handshake_timeout(&mut tor_stream, &leftover, true).await?;
                state
                    .bytes_proxied
                    .fetch_add(leftover.len() as u64, Ordering::Relaxed);
            }
            relay_until_mode_change(
                &mut client,
                &mut tor_stream,
                &state.bytes_proxied,
                &mut mode_rx,
                initial_mode_epoch,
                Some((&mut circuit_rx, initial_circuit_epoch)),
                true,
            )
            .await
        }
        TunnelMode::Proxy => {
            let Ok(upstream_cfg) = parse_upstream_proxy_url(&cfg.custom_proxy_url) else {
                write_http_error(
                    &mut client,
                    503,
                    "Service Unavailable",
                    "Custom upstream proxy URL is not configured (fail-closed)",
                )
                .await?;
                return Ok(());
            };
            if is_cloud_metadata_target(&upstream_cfg.host)
                || (strict_no_lan && is_lan_or_local_host(&upstream_cfg.host))
            {
                state.blocked_leaks.fetch_add(1, Ordering::Relaxed);
                write_http_error(
                    &mut client,
                    403,
                    "Forbidden",
                    "Upstream proxy cannot target cloud metadata",
                )
                .await?;
                return Ok(());
            }
            let local_ports = state.bound_proxy_ports_snapshot();
            let mut upstream = match connect_via_upstream_ports(
                &upstream_cfg,
                &host,
                port,
                &state.doh,
                &local_ports,
            )
            .await
            {
                Ok(s) => s,
                Err(_) => {
                    write_http_error(
                        &mut client,
                        502,
                        "Bad Gateway",
                        "Upstream proxy connection failed",
                    )
                    .await?;
                    return Ok(());
                }
            };

            write_with_handshake_timeout(
                &mut client,
                b"HTTP/1.1 200 Connection Established\r\n\r\n",
                false,
            )
            .await?;
            if !leftover.is_empty() {
                write_with_handshake_timeout(&mut upstream, &leftover, true).await?;
                state
                    .bytes_proxied
                    .fetch_add(leftover.len() as u64, Ordering::Relaxed);
            }
            relay_until_mode_change(
                &mut client,
                &mut upstream,
                &state.bytes_proxied,
                &mut mode_rx,
                initial_mode_epoch,
                None,
                false,
            )
            .await
        }
    }
}

async fn handle_plain_http(
    mut client: TcpStream,
    method: &str,
    target: &str,
    version: &str,
    header_lines: &[&str],
    leftover: Vec<u8>,
    state: Arc<ProxySharedState>,
) -> std::io::Result<()> {
    let strict_no_lan = has_strict_no_lan_header(header_lines);
    let first_party = extract_first_party_header(header_lines);
    if !method.bytes().all(|b| b.is_ascii_alphabetic()) {
        write_http_error(&mut client, 400, "Bad Request", "Invalid HTTP method").await?;
        return Ok(());
    }

    let parsed = match parse_http_proxy_target(target) {
        Ok(p) => p,
        Err(_) => {
            write_http_error(&mut client, 400, "Bad Request", "Invalid proxy request URI").await?;
            return Ok(());
        }
    };
    if is_cloud_metadata_target(&parsed.host)
        || (strict_no_lan && is_lan_or_local_host(&parsed.host))
    {
        state.blocked_leaks.fetch_add(1, Ordering::Relaxed);
        write_http_error(
            &mut client,
            403,
            "Forbidden",
            "Cloud metadata target blocked",
        )
        .await?;
        return Ok(());
    }
    let local_ports = state.bound_proxy_ports_snapshot();
    if is_self_loop_target_ports(&parsed.host, parsed.port, &local_ports) {
        write_http_error(
            &mut client,
            403,
            "Forbidden",
            "Self-referential proxy loop blocked",
        )
        .await?;
        return Ok(());
    }

    if validate_forwarded_headers(version, header_lines).is_err() {
        write_http_error(
            &mut client,
            400,
            "Bad Request",
            "Malformed or smuggled HTTP headers",
        )
        .await?;
        return Ok(());
    }

    let outgoing_req = build_forwarded_http_request(
        method,
        &parsed.origin_form,
        version,
        &parsed.host,
        parsed.port,
        header_lines,
    );

    let mut mode_rx = state.subscribe_mode_epoch();
    let initial_mode_epoch = *mode_rx.borrow();
    let mode = state.current_mode();
    let cfg = state.current_config();

    if mode != TunnelMode::Tor && is_onion_host(&parsed.host) {
        state.blocked_leaks.fetch_add(1, Ordering::Relaxed);
        write_http_error(
            &mut client,
            403,
            "Forbidden",
            ".onion hidden services are only permitted in Tor mode (clearnet DNS leak blocked)",
        )
        .await?;
        return Ok(());
    }

    match mode {
        TunnelMode::Off => {
            let mut upstream = match connect_direct(
                &parsed.host,
                parsed.port,
                &local_ports,
                strict_no_lan,
            )
            .await
            {
                Ok(s) => s,
                Err(e) => {
                    write_connect_error(&mut client, &state, e).await?;
                    return Ok(());
                }
            };
            write_with_handshake_timeout(&mut upstream, outgoing_req.as_bytes(), false).await?;
            if !leftover.is_empty() {
                write_with_handshake_timeout(&mut upstream, &leftover, false).await?;
            }
            state.bytes_proxied.fetch_add(
                (outgoing_req.len() + leftover.len()) as u64,
                Ordering::Relaxed,
            );
            relay_until_mode_change(
                &mut client,
                &mut upstream,
                &state.bytes_proxied,
                &mut mode_rx,
                initial_mode_epoch,
                None,
                false,
            )
            .await
        }
        TunnelMode::Doh => {
            let mut upstream = match connect_doh_or_direct(
                &parsed.host,
                parsed.port,
                &local_ports,
                &state.doh,
                true,
                strict_no_lan,
            )
            .await
            {
                Ok(s) => s,
                Err(e) => {
                    write_tunnel_connect_error(&mut client, &state, e).await?;
                    return Ok(());
                }
            };
            write_with_handshake_timeout(&mut upstream, outgoing_req.as_bytes(), false).await?;
            if !leftover.is_empty() {
                write_with_handshake_timeout(&mut upstream, &leftover, false).await?;
            }
            state.bytes_proxied.fetch_add(
                (outgoing_req.len() + leftover.len()) as u64,
                Ordering::Relaxed,
            );
            relay_until_mode_change(
                &mut client,
                &mut upstream,
                &state.bytes_proxied,
                &mut mode_rx,
                initial_mode_epoch,
                None,
                false,
            )
            .await
        }
        TunnelMode::FastDpi => {
            let mut upstream = match connect_doh_or_direct(
                &parsed.host,
                parsed.port,
                &local_ports,
                &state.doh,
                state.doh.is_enabled(),
                strict_no_lan,
            )
            .await
            {
                Ok(s) => s,
                Err(e) => {
                    write_tunnel_connect_error(&mut client, &state, e).await?;
                    return Ok(());
                }
            };
            tokio::time::timeout(
                HANDSHAKE_TIMEOUT,
                write_initial_http_request(
                    &mut upstream,
                    outgoing_req.as_bytes(),
                    cfg.dpi_split_sni,
                    cfg.dpi_chunk_size,
                ),
            )
            .await
            .map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "proxy handshake write timeout",
                )
            })??;
            if !leftover.is_empty() {
                write_with_handshake_timeout(&mut upstream, &leftover, false).await?;
            }
            state.bytes_proxied.fetch_add(
                (outgoing_req.len() + leftover.len()) as u64,
                Ordering::Relaxed,
            );
            relay_until_mode_change(
                &mut client,
                &mut upstream,
                &state.bytes_proxied,
                &mut mode_rx,
                initial_mode_epoch,
                None,
                false,
            )
            .await
        }
        TunnelMode::Tor => {
            let mut circuit_rx = state.tor.subscribe_circuit_epoch();
            let initial_circuit_epoch = *circuit_rx.borrow();
            let mut tor_stream = match state
                .tor
                .connect_with_first_party(
                    &parsed.host,
                    parsed.port,
                    cfg.block_lan_in_tor || strict_no_lan,
                    first_party.as_deref(),
                )
                .await
            {
                Ok(s) => s,
                Err(TorConnectError::BlockedTarget(msg)) => {
                    state.blocked_leaks.fetch_add(1, Ordering::Relaxed);
                    let err_body = if msg.contains(".onion") {
                        msg.as_str()
                    } else {
                        "Target blocked by Tor LAN/SSRF protection"
                    };
                    write_http_error(&mut client, 403, "Forbidden", err_body).await?;
                    return Ok(());
                }
                Err(TorConnectError::NotReady(_)) => {
                    write_http_error(
                        &mut client,
                        503,
                        "Service Unavailable",
                        "Tor is unavailable or still bootstrapping (fail-closed)",
                    )
                    .await?;
                    return Ok(());
                }
                Err(TorConnectError::ConnectFailed(_)) => {
                    write_http_error(
                        &mut client,
                        502,
                        "Bad Gateway",
                        "Tor exit stream connection failed",
                    )
                    .await?;
                    return Ok(());
                }
            };
            write_with_handshake_timeout(
                &mut tor_stream,
                outgoing_req.as_bytes(),
                leftover.is_empty(),
            )
            .await?;
            if !leftover.is_empty() {
                write_with_handshake_timeout(&mut tor_stream, &leftover, true).await?;
            }
            state.bytes_proxied.fetch_add(
                (outgoing_req.len() + leftover.len()) as u64,
                Ordering::Relaxed,
            );
            relay_until_mode_change(
                &mut client,
                &mut tor_stream,
                &state.bytes_proxied,
                &mut mode_rx,
                initial_mode_epoch,
                Some((&mut circuit_rx, initial_circuit_epoch)),
                true,
            )
            .await
        }
        TunnelMode::Proxy => {
            let Ok(upstream_cfg) = parse_upstream_proxy_url(&cfg.custom_proxy_url) else {
                write_http_error(
                    &mut client,
                    503,
                    "Service Unavailable",
                    "Custom upstream proxy URL is not configured (fail-closed)",
                )
                .await?;
                return Ok(());
            };
            if is_cloud_metadata_target(&upstream_cfg.host)
                || (strict_no_lan && is_lan_or_local_host(&upstream_cfg.host))
            {
                state.blocked_leaks.fetch_add(1, Ordering::Relaxed);
                write_http_error(
                    &mut client,
                    403,
                    "Forbidden",
                    "Upstream proxy cannot target cloud metadata",
                )
                .await?;
                return Ok(());
            }
            let local_ports = state.bound_proxy_ports_snapshot();
            let mut upstream = match connect_via_upstream_ports(
                &upstream_cfg,
                &parsed.host,
                parsed.port,
                &state.doh,
                &local_ports,
            )
            .await
            {
                Ok(s) => s,
                Err(_) => {
                    write_http_error(
                        &mut client,
                        502,
                        "Bad Gateway",
                        "Upstream proxy connection failed",
                    )
                    .await?;
                    return Ok(());
                }
            };
            write_with_handshake_timeout(
                &mut upstream,
                outgoing_req.as_bytes(),
                leftover.is_empty(),
            )
            .await?;
            if !leftover.is_empty() {
                write_with_handshake_timeout(&mut upstream, &leftover, true).await?;
            }
            state.bytes_proxied.fetch_add(
                (outgoing_req.len() + leftover.len()) as u64,
                Ordering::Relaxed,
            );
            relay_until_mode_change(
                &mut client,
                &mut upstream,
                &state.bytes_proxied,
                &mut mode_rx,
                initial_mode_epoch,
                None,
                false,
            )
            .await
        }
    }
}

#[cfg(target_os = "windows")]
mod win_sock_exclusive {
    use std::net::TcpListener;
    use std::os::windows::io::{FromRawSocket, RawSocket};

    const AF_INET: i32 = 2;
    const SOCK_STREAM: i32 = 1;
    const IPPROTO_TCP: i32 = 6;
    const SOL_SOCKET: i32 = 0xffff;
    const SO_EXCLUSIVEADDRUSE: i32 = -5;
    const SOMAXCONN: i32 = 128;
    const INVALID_SOCKET: usize = usize::MAX;
    const SOCKET_ERROR: i32 = -1;

    #[repr(C)]
    struct WsaData {
        _buf: [u64; 64],
    }

    #[repr(C)]
    struct SockAddrIn {
        sin_family: u16,
        sin_port: u16,
        sin_addr: [u8; 4],
        sin_zero: [u8; 8],
    }

    #[link(name = "ws2_32")]
    extern "system" {
        fn WSAStartup(w_version_requested: u16, lp_wsa_data: *mut WsaData) -> i32;
        fn socket(af: i32, kind: i32, protocol: i32) -> usize;
        fn setsockopt(s: usize, level: i32, optname: i32, optval: *const u8, optlen: i32) -> i32;
        fn bind(s: usize, name: *const SockAddrIn, namelen: i32) -> i32;
        fn listen(s: usize, backlog: i32) -> i32;
        fn closesocket(s: usize) -> i32;
        fn WSAGetLastError() -> i32;
    }

    pub(super) fn ensure_winsock_init() -> std::io::Result<()> {
        static INIT: std::sync::OnceLock<Result<(), i32>> = std::sync::OnceLock::new();
        let res = INIT.get_or_init(|| unsafe {
            let mut data = WsaData { _buf: [0u64; 64] };
            let rc = WSAStartup(0x0202, &mut data);
            if rc == 0 {
                Ok(())
            } else {
                Err(rc)
            }
        });
        match res {
            Ok(()) => Ok(()),
            Err(rc) => Err(std::io::Error::from_raw_os_error(*rc)),
        }
    }

    /// Binds a `127.0.0.1:port` TCP listener with `SO_EXCLUSIVEADDRUSE` set before `bind()`
    /// so no unprivileged local process can hijack or co-bind the loopback proxy port.
    pub(super) fn bind_exclusive_loopback(port: u16) -> std::io::Result<TcpListener> {
        ensure_winsock_init()?;
        unsafe {
            let sock = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
            if sock == INVALID_SOCKET {
                return Err(std::io::Error::from_raw_os_error(WSAGetLastError()));
            }
            let exclusive: i32 = 1;
            if setsockopt(
                sock,
                SOL_SOCKET,
                SO_EXCLUSIVEADDRUSE,
                (&exclusive as *const i32).cast::<u8>(),
                std::mem::size_of::<i32>() as i32,
            ) == SOCKET_ERROR
            {
                let err = WSAGetLastError();
                closesocket(sock);
                return Err(std::io::Error::from_raw_os_error(err));
            }
            let addr = SockAddrIn {
                sin_family: AF_INET as u16,
                sin_port: port.to_be(),
                sin_addr: [127, 0, 0, 1],
                sin_zero: [0; 8],
            };
            if bind(
                sock,
                &addr as *const SockAddrIn,
                std::mem::size_of::<SockAddrIn>() as i32,
            ) == SOCKET_ERROR
            {
                let err = WSAGetLastError();
                closesocket(sock);
                return Err(std::io::Error::from_raw_os_error(err));
            }
            if listen(sock, SOMAXCONN) == SOCKET_ERROR {
                let err = WSAGetLastError();
                closesocket(sock);
                return Err(std::io::Error::from_raw_os_error(err));
            }
            Ok(TcpListener::from_raw_socket(sock as RawSocket))
        }
    }
}

#[cfg(target_os = "windows")]
mod win_dns {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    const AF_UNSPEC: i32 = 0;
    const AF_INET: i32 = 2;
    const AF_INET6: i32 = 23;
    const SOCK_STREAM: i32 = 1;
    const IPPROTO_TCP: i32 = 6;

    #[repr(C)]
    struct SockAddrIn {
        sin_family: u16,
        sin_port: u16,
        sin_addr: [u8; 4],
        sin_zero: [u8; 8],
    }

    #[repr(C)]
    struct SockAddrIn6 {
        sin6_family: u16,
        sin6_port: u16,
        sin6_flowinfo: u32,
        sin6_addr: [u8; 16],
        sin6_scope_id: u32,
    }

    #[repr(C)]
    struct AddrInfoW {
        ai_flags: i32,
        ai_family: i32,
        ai_socktype: i32,
        ai_protocol: i32,
        ai_addrlen: usize,
        ai_canonname: *mut u16,
        ai_addr: *const u8,
        ai_next: *mut AddrInfoW,
    }

    #[link(name = "ws2_32")]
    extern "system" {
        fn GetAddrInfoW(
            p_node_name: *const u16,
            p_service_name: *const u16,
            p_hints: *const AddrInfoW,
            pp_result: *mut *mut AddrInfoW,
        ) -> i32;
        fn FreeAddrInfoW(p_addr_info: *mut AddrInfoW);
    }

    pub(super) fn resolve_ipv4_first_ips(host: &str) -> std::io::Result<Vec<IpAddr>> {
        super::win_sock_exclusive::ensure_winsock_init()?;
        let mut wide_host: Vec<u16> = host.encode_utf16().collect();
        wide_host.push(0);

        let hints = AddrInfoW {
            ai_flags: 0,
            ai_family: AF_UNSPEC,
            ai_socktype: SOCK_STREAM,
            ai_protocol: IPPROTO_TCP,
            ai_addrlen: 0,
            ai_canonname: std::ptr::null_mut(),
            ai_addr: std::ptr::null(),
            ai_next: std::ptr::null_mut(),
        };

        let mut res: *mut AddrInfoW = std::ptr::null_mut();
        let rc = unsafe { GetAddrInfoW(wide_host.as_ptr(), std::ptr::null(), &hints, &mut res) };
        if rc != 0 {
            return Err(std::io::Error::other(format!(
                "GetAddrInfoW(AF_UNSPEC) failed with Winsock error {rc}"
            )));
        }

        let mut v4_ips = Vec::new();
        let mut v6_ips = Vec::new();
        unsafe {
            let mut cur = res;
            while !cur.is_null() {
                let info = &*cur;
                if info.ai_family == AF_INET
                    && !info.ai_addr.is_null()
                    && info.ai_addrlen >= std::mem::size_of::<SockAddrIn>()
                {
                    let sa = std::ptr::read_unaligned(info.ai_addr.cast::<SockAddrIn>());
                    let ip = IpAddr::V4(Ipv4Addr::from(sa.sin_addr));
                    if !v4_ips.contains(&ip) {
                        v4_ips.push(ip);
                    }
                } else if info.ai_family == AF_INET6
                    && !info.ai_addr.is_null()
                    && info.ai_addrlen >= std::mem::size_of::<SockAddrIn6>()
                {
                    let sa6 = std::ptr::read_unaligned(info.ai_addr.cast::<SockAddrIn6>());
                    let ip = IpAddr::V6(Ipv6Addr::from(sa6.sin6_addr));
                    if !v6_ips.contains(&ip) {
                        v6_ips.push(ip);
                    }
                }
                cur = info.ai_next;
            }
            if !res.is_null() {
                FreeAddrInfoW(res);
            }
        }
        v4_ips.extend(v6_ips);
        Ok(v4_ips)
    }
}

pub(crate) async fn resolve_host_ipv4_first(host: &str, port: u16) -> std::io::Result<Vec<IpAddr>> {
    let trimmed = host.trim().trim_start_matches('[').trim_end_matches(']');
    if trimmed.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "empty host",
        ));
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return Ok(vec![ip]);
    }

    #[cfg(target_os = "windows")]
    {
        let host_owned = trimmed.to_string();
        match tokio::time::timeout(
            CONNECT_TIMEOUT,
            tokio::task::spawn_blocking(move || win_dns::resolve_ipv4_first_ips(&host_owned)),
        )
        .await
        {
            Ok(Ok(Ok(ips))) if !ips.is_empty() => return Ok(ips),
            Err(_) => {
                // Do not spawn a second blocking DNS thread after `win_dns` timed out.
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "DNS lookup timeout",
                ));
            }
            Ok(_) => {}
        }
    }

    let addrs = tokio::time::timeout(CONNECT_TIMEOUT, tokio::net::lookup_host((trimmed, port)))
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "DNS lookup timeout"))??;
    let mut v4_ips = Vec::new();
    let mut v6_ips = Vec::new();
    for sa in addrs {
        let ip = sa.ip();
        if ip.is_ipv4() {
            if !v4_ips.contains(&ip) {
                v4_ips.push(ip);
            }
        } else if !v6_ips.contains(&ip) {
            v6_ips.push(ip);
        }
    }
    v4_ips.extend(v6_ips);
    if v4_ips.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AddrNotAvailable,
            "no IPs resolved",
        ));
    }
    Ok(v4_ips)
}

enum ConnectError {
    Security(SecurityError),
    Io(std::io::Error),
}

fn validate_resolved_ips(
    ips: &[IpAddr],
    port: u16,
    local_proxy_ports: &[u16],
    block_private_ips: bool,
) -> Result<(), SecurityError> {
    for &ip in ips {
        check_resolved_socket_addr_ports(SocketAddr::new(ip, port), local_proxy_ports)?;
        if block_private_ips && is_blocked_ip(ip) {
            return Err(SecurityError::BlockedTarget(format!(
                "private/local resolved IP {} blocked by strict no-LAN policy",
                ip
            )));
        }
    }
    Ok(())
}

async fn connect_direct(
    host: &str,
    port: u16,
    local_proxy_ports: &[u16],
    block_private_ips: bool,
) -> Result<TcpStream, ConnectError> {
    validate_non_tor_target(host).map_err(ConnectError::Security)?;
    let ips = resolve_host_ipv4_first(host, port)
        .await
        .map_err(ConnectError::Io)?;
    connect_via_addrs(&ips, port, local_proxy_ports, block_private_ips).await
}

async fn connect_via_addrs(
    ips: &[IpAddr],
    port: u16,
    local_proxy_ports: &[u16],
    block_private_ips: bool,
) -> Result<TcpStream, ConnectError> {
    validate_resolved_ips(ips, port, local_proxy_ports, block_private_ips)
        .map_err(ConnectError::Security)?;
    connect_ips_happy_eyeballs_checked(ips, port, local_proxy_ports).await
}

/// Orders IP addresses for RFC 8305 Happy Eyeballs: interleaves IPv4 and IPv6
/// (starting with IPv4 so IPv4-only Windows networks never stall on IPv6 blackholes).
pub(crate) fn interleave_happy_eyeballs_ips(ips: &[IpAddr]) -> Vec<IpAddr> {
    let mut v4: Vec<IpAddr> = ips.iter().copied().filter(|ip| ip.is_ipv4()).collect();
    let mut v6: Vec<IpAddr> = ips.iter().copied().filter(|ip| ip.is_ipv6()).collect();
    v4.dedup();
    v6.dedup();

    let mut out = Vec::with_capacity((v4.len() + v6.len()).min(MAX_CONNECT_CANDIDATES));
    let mut i = 0usize;
    while out.len() < MAX_CONNECT_CANDIDATES && (i < v4.len() || i < v6.len()) {
        if i < v4.len() && out.len() < MAX_CONNECT_CANDIDATES {
            out.push(v4[i]);
        }
        if i < v6.len() && out.len() < MAX_CONNECT_CANDIDATES {
            out.push(v6[i]);
        }
        i += 1;
    }
    out
}

/// Connects to the first reachable address in `ips` using RFC 8305 staggered Happy Eyeballs racing.
pub(crate) async fn connect_ips_happy_eyeballs_ports(
    ips: &[IpAddr],
    port: u16,
    local_proxy_ports: &[u16],
) -> std::io::Result<TcpStream> {
    connect_via_addrs(ips, port, local_proxy_ports, false)
        .await
        .map_err(|e| match e {
            ConnectError::Security(sec) => {
                std::io::Error::new(std::io::ErrorKind::PermissionDenied, sec.to_string())
            }
            ConnectError::Io(io_err) => io_err,
        })
}

async fn connect_ips_happy_eyeballs_checked(
    ips: &[IpAddr],
    port: u16,
    local_proxy_ports: &[u16],
) -> Result<TcpStream, ConnectError> {
    let candidates = interleave_happy_eyeballs_ips(ips);
    if candidates.is_empty() {
        return Err(ConnectError::Io(std::io::Error::new(
            std::io::ErrorKind::AddrNotAvailable,
            "no IPs resolved",
        )));
    }

    if candidates.len() == 1 {
        let addr = SocketAddr::new(candidates[0], port);
        check_resolved_socket_addr_ports(addr, local_proxy_ports)
            .map_err(ConnectError::Security)?;
        let stream = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(addr))
            .await
            .map_err(|_| {
                ConnectError::Io(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "upstream connect timeout",
                ))
            })?
            .map_err(ConnectError::Io)?;
        let _ = stream.set_nodelay(true);
        return Ok(stream);
    }

    let mut set: JoinSet<Result<TcpStream, ConnectError>> = JoinSet::new();
    let mut idx = 0usize;
    let mut last_err = ConnectError::Io(std::io::Error::new(
        std::io::ErrorKind::AddrNotAvailable,
        "all upstream attempts failed",
    ));

    loop {
        if idx < candidates.len() {
            let addr = SocketAddr::new(candidates[idx], port);
            check_resolved_socket_addr_ports(addr, local_proxy_ports)
                .map_err(ConnectError::Security)?;
            idx += 1;
            set.spawn(async move {
                let stream = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(addr))
                    .await
                    .map_err(|_| {
                        ConnectError::Io(std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            "upstream connect timeout",
                        ))
                    })?
                    .map_err(ConnectError::Io)?;
                let _ = stream.set_nodelay(true);
                Ok(stream)
            });
        }

        if idx < candidates.len() {
            tokio::select! {
                maybe_res = set.join_next() => {
                    match maybe_res {
                        Some(Ok(Ok(stream))) => {
                            set.abort_all();
                            return Ok(stream);
                        }
                        Some(Ok(Err(e))) => last_err = e,
                        Some(Err(_)) => {}
                        None => break,
                    }
                }
                _ = tokio::time::sleep(HAPPY_EYEBALLS_DELAY) => {}
            }
        } else {
            match set.join_next().await {
                Some(Ok(Ok(stream))) => {
                    set.abort_all();
                    return Ok(stream);
                }
                Some(Ok(Err(e))) => last_err = e,
                Some(Err(_)) => {}
                None => break,
            }
        }
    }

    Err(last_err)
}

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy)]
struct RelayCopyConfig<'a> {
    bytes_counter: &'a AtomicU64,
    epoch: std::time::Instant,
    last_activity_ms: &'a Arc<AtomicU64>,
    idle_timeout: Duration,
    shutdown_timeout: Duration,
    flush_per_chunk: bool,
}

async fn copy_half_with_idle<R, W>(
    reader: &mut R,
    writer: &mut W,
    cfg: RelayCopyConfig<'_>,
) -> std::io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    copy_half_with_idle_with_shutdown_timeout(reader, writer, cfg).await
}

async fn copy_half_with_idle_with_shutdown_timeout<R, W>(
    reader: &mut R,
    writer: &mut W,
    cfg: RelayCopyConfig<'_>,
) -> std::io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let RelayCopyConfig {
        bytes_counter,
        epoch,
        last_activity_ms,
        idle_timeout,
        shutdown_timeout,
        flush_per_chunk,
    } = cfg;
    let mut buf = Box::new([0u8; RELAY_BUF_SIZE]);
    let watchdog_period = idle_timeout
        .min(RELAY_WATCHDOG_INTERVAL)
        .max(Duration::from_millis(10));
    let start = tokio::time::Instant::now() + watchdog_period;
    let mut watchdog = tokio::time::interval_at(start, watchdog_period);
    watchdog.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        let n = loop {
            tokio::select! {
                biased;
                read_res = reader.read(&mut buf[..]) => {
                    match read_res {
                        Ok(0) => {
                            let _ = tokio::time::timeout(shutdown_timeout, writer.shutdown()).await;
                            return Ok(());
                        }
                        Ok(n) => {
                            last_activity_ms.store(epoch.elapsed().as_millis() as u64, Ordering::Release);
                            break n;
                        }
                        Err(e) => return Err(e),
                    }
                }
                _ = watchdog.tick() => {
                    let now_ms = epoch.elapsed().as_millis() as u64;
                    let last_ms = last_activity_ms.load(Ordering::Acquire);
                    if Duration::from_millis(now_ms.saturating_sub(last_ms)) >= idle_timeout {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            "proxy relay idle timeout",
                        ));
                    }
                }
            }
        };

        let write_fut = async {
            writer.write_all(&buf[..n]).await?;
            if flush_per_chunk {
                // Flushing ensures buffered streams like Arti Tor DataStream transmit cells immediately.
                writer.flush().await?;
            }
            Ok::<(), std::io::Error>(())
        };
        tokio::pin!(write_fut);

        loop {
            tokio::select! {
                biased;
                write_res = &mut write_fut => {
                    write_res?;
                    break;
                }
                _ = watchdog.tick() => {
                    let now_ms = epoch.elapsed().as_millis() as u64;
                    let last_ms = last_activity_ms.load(Ordering::Acquire);
                    if Duration::from_millis(now_ms.saturating_sub(last_ms)) >= idle_timeout {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            "proxy relay write timeout",
                        ));
                    }
                }
            }
        }

        last_activity_ms.store(epoch.elapsed().as_millis() as u64, Ordering::Release);
        bytes_counter.fetch_add(n as u64, Ordering::Relaxed);
    }
}

async fn relay_until_mode_change<A, B>(
    client: &mut A,
    upstream: &mut B,
    bytes_counter: &AtomicU64,
    mode_rx: &mut watch::Receiver<u64>,
    initial_mode_epoch: u64,
    circuit_watch: Option<(&mut watch::Receiver<u64>, u64)>,
    flush_upstream_per_chunk: bool,
) -> std::io::Result<()>
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    match circuit_watch {
        Some((circuit_rx, initial_circuit)) => {
            tokio::select! {
                _ = wait_for_epoch_change(mode_rx, initial_mode_epoch) => Ok(()),
                _ = wait_for_epoch_change(circuit_rx, initial_circuit) => Ok(()),
                res = relay_bidirectional(client, upstream, bytes_counter, flush_upstream_per_chunk) => res,
            }
        }
        None => {
            tokio::select! {
                _ = wait_for_epoch_change(mode_rx, initial_mode_epoch) => Ok(()),
                res = relay_bidirectional(client, upstream, bytes_counter, flush_upstream_per_chunk) => res,
            }
        }
    }
}

async fn relay_bidirectional<A, B>(
    client: &mut A,
    upstream: &mut B,
    bytes_counter: &AtomicU64,
    flush_upstream_per_chunk: bool,
) -> std::io::Result<()>
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    relay_bidirectional_inner(
        client,
        upstream,
        bytes_counter,
        RELAY_IDLE_TIMEOUT,
        flush_upstream_per_chunk,
        false,
    )
    .await
}

/// Relays bytes bidirectionally using a single shared `Arc<AtomicU64>` last-activity
/// timestamp across both halves so active asymmetric downloads/uploads never time out.
pub async fn relay_bidirectional_with_timeout<A, B>(
    client: &mut A,
    upstream: &mut B,
    bytes_counter: &AtomicU64,
    idle_timeout: Duration,
) -> std::io::Result<()>
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    relay_bidirectional_inner(client, upstream, bytes_counter, idle_timeout, false, false).await
}

async fn relay_bidirectional_inner<A, B>(
    client: &mut A,
    upstream: &mut B,
    bytes_counter: &AtomicU64,
    idle_timeout: Duration,
    flush_upstream_per_chunk: bool,
    flush_client_per_chunk: bool,
) -> std::io::Result<()>
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    let epoch = std::time::Instant::now();
    let last_activity_ms = Arc::new(AtomicU64::new(0));
    let (mut c_read, mut c_write) = tokio::io::split(client);
    let (mut u_read, mut u_write) = tokio::io::split(upstream);
    let res = tokio::try_join!(
        copy_half_with_idle(
            &mut c_read,
            &mut u_write,
            RelayCopyConfig {
                bytes_counter,
                epoch,
                last_activity_ms: &last_activity_ms,
                idle_timeout,
                shutdown_timeout: SHUTDOWN_TIMEOUT,
                flush_per_chunk: flush_upstream_per_chunk,
            },
        ),
        copy_half_with_idle(
            &mut u_read,
            &mut c_write,
            RelayCopyConfig {
                bytes_counter,
                epoch,
                last_activity_ms: &last_activity_ms,
                idle_timeout,
                shutdown_timeout: SHUTDOWN_TIMEOUT,
                flush_per_chunk: flush_client_per_chunk,
            },
        ),
    );
    match res {
        Ok(_) => Ok(()),
        Err(e) => {
            if matches!(
                e.kind(),
                std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::ConnectionAborted
                    | std::io::ErrorKind::BrokenPipe
                    | std::io::ErrorKind::UnexpectedEof
                    | std::io::ErrorKind::TimedOut
            ) {
                Ok(())
            } else {
                Err(e)
            }
        }
    }
}

enum HeadReadError {
    TooLarge,
    Timeout,
    Invalid,
}

async fn read_http_head(
    stream: &mut TcpStream,
) -> Result<Option<(Vec<u8>, Vec<u8>)>, HeadReadError> {
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 2048];

    let read_fut = async {
        loop {
            if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = buf[..end].to_vec();
                let leftover = buf[end + 4..].to_vec();
                return Ok(Some((head, leftover)));
            }
            if buf.len() >= MAX_HEADER_BYTES {
                return Err(HeadReadError::TooLarge);
            }
            let n = stream
                .read(&mut tmp)
                .await
                .map_err(|_| HeadReadError::Invalid)?;
            if n == 0 {
                if buf.is_empty() {
                    return Ok(None);
                }
                return Err(HeadReadError::Invalid);
            }
            let remaining_cap = MAX_HEADER_BYTES - buf.len();
            if n > remaining_cap {
                buf.extend_from_slice(&tmp[..remaining_cap]);
                if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = buf[..end].to_vec();
                    let mut leftover = buf[end + 4..].to_vec();
                    leftover.extend_from_slice(&tmp[remaining_cap..n]);
                    return Ok(Some((head, leftover)));
                }
                return Err(HeadReadError::TooLarge);
            }
            buf.extend_from_slice(&tmp[..n]);
        }
    };

    tokio::time::timeout(HANDSHAKE_TIMEOUT, read_fut)
        .await
        .map_err(|_| HeadReadError::Timeout)?
}

async fn write_http_error(
    stream: &mut TcpStream,
    code: u16,
    reason: &str,
    body: &str,
) -> std::io::Result<()> {
    let resp = format!(
        "HTTP/1.1 {code} {reason}\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    write_with_handshake_timeout(stream, resp.as_bytes(), true).await
}

async fn write_proxy_auth_required(
    stream: &mut TcpStream,
    realm: Option<&str>,
) -> std::io::Result<()> {
    let effective_realm = realm
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .unwrap_or("Aether Proxy");
    let body = "Proxy authentication required";
    let resp = format!(
        "HTTP/1.1 407 Proxy Authentication Required\r\n\
         Proxy-Authenticate: Basic realm=\"{effective_realm}\"\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    write_with_handshake_timeout(stream, resp.as_bytes(), true).await
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    bool::from(a.ct_eq(b))
}

fn decode_base64(input: &str) -> Option<zeroize::Zeroizing<Vec<u8>>> {
    use base64::Engine as _;
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .ok()
        .map(zeroize::Zeroizing::new)
}

pub(crate) fn verify_proxy_auth_header(header_lines: &[&str], expected_token: &str) -> bool {
    let mut auth_value: Option<&str> = None;
    for line in header_lines {
        if let Some((name, val)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("proxy-authorization") {
                if auth_value.is_some() {
                    return false;
                }
                auth_value = Some(val.trim());
            }
        }
    }
    let Some(raw) = auth_value else {
        return false;
    };
    let Some((scheme, b64)) = raw.split_once(char::is_whitespace) else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("basic") {
        return false;
    }
    let Some(decoded) = decode_base64(b64) else {
        return false;
    };
    let expected = expected_token.as_bytes();
    if expected.contains(&b':') {
        return constant_time_eq(&decoded, expected);
    }
    let exact_match = constant_time_eq(&decoded, expected);
    let pass_match = match decoded.iter().position(|&b| b == b':') {
        Some(pos) => constant_time_eq(&decoded[pos + 1..], expected),
        None => false,
    };
    exact_match | pass_match
}

fn is_rfc7230_tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

pub(crate) fn validate_forwarded_headers(
    version: &str,
    header_lines: &[&str],
) -> Result<(), &'static str> {
    let mut content_length: Option<u64> = None;
    let mut te_count = 0usize;
    let mut host_count = 0usize;

    for line in header_lines {
        if line
            .chars()
            .any(|c| c == '\r' || c == '\n' || c == '\0' || (c.is_control() && c != '\t'))
        {
            return Err("control character in header");
        }
        // Reject obsolete line folding (obs-fold)
        if line.starts_with(' ') || line.starts_with('\t') {
            return Err("obsolete header line folding");
        }
        let (name, val) = line.split_once(':').ok_or("missing colon in header")?;
        if name.is_empty() || !name.bytes().all(is_rfc7230_tchar) {
            return Err("invalid header name");
        }
        let name_lc = name.to_ascii_lowercase();
        if name_lc == "host" {
            host_count += 1;
            if host_count > 1 {
                return Err("duplicate Host header");
            }
        } else if name_lc == "transfer-encoding" {
            if version.eq_ignore_ascii_case("HTTP/1.0") {
                return Err("Transfer-Encoding is not allowed on HTTP/1.0 requests");
            }
            te_count += 1;
            if te_count > 1 {
                return Err("duplicate Transfer-Encoding header");
            }
            let tokens: Vec<String> = val
                .split(',')
                .map(|t| t.trim().to_ascii_lowercase())
                .collect();
            if tokens.is_empty() || tokens.iter().any(|t| t.is_empty()) {
                return Err("invalid Transfer-Encoding value");
            }
            let mut seen_codings: Vec<&str> = Vec::new();
            for (idx, tok) in tokens.iter().enumerate() {
                let is_last = idx + 1 == tokens.len();
                match tok.as_str() {
                    "chunked" => {
                        if !is_last || seen_codings.contains(&"chunked") {
                            return Err("invalid chunked Transfer-Encoding placement");
                        }
                        seen_codings.push("chunked");
                    }
                    "gzip" | "x-gzip" | "deflate" | "compress" => {
                        if seen_codings.contains(&tok.as_str()) {
                            return Err("duplicate Transfer-Encoding coding");
                        }
                        seen_codings.push(tok.as_str());
                    }
                    _ => return Err("non-standard Transfer-Encoding coding"),
                }
            }
            if seen_codings.last() != Some(&"chunked") {
                return Err("Transfer-Encoding must end with chunked");
            }
        } else if name_lc == "content-length" {
            let trimmed = val.trim();
            if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
                return Err("invalid Content-Length");
            }
            let parsed_len = trimmed
                .parse::<u64>()
                .map_err(|_| "Content-Length overflow")?;
            if let Some(prev) = content_length {
                if prev != parsed_len {
                    return Err("conflicting Content-Length headers");
                }
            } else {
                content_length = Some(parsed_len);
            }
        }
    }

    if te_count > 0 && content_length.is_some() {
        return Err("ambiguous Transfer-Encoding with Content-Length");
    }
    Ok(())
}

pub(crate) fn build_forwarded_http_request(
    method: &str,
    origin_form: &str,
    version: &str,
    host: &str,
    port: u16,
    header_lines: &[&str],
) -> String {
    let mut hop_by_hop: Vec<String> = Vec::new();
    let mut is_websocket_upgrade = false;
    let mut has_upgrade_header = false;
    for line in header_lines {
        if let Some((name, val)) = line.split_once(':') {
            let name_lc = name.trim().to_ascii_lowercase();
            if name_lc == "upgrade" && val.trim().eq_ignore_ascii_case("websocket") {
                has_upgrade_header = true;
            } else if name_lc == "connection" {
                for token in val.split(',') {
                    let t = token.trim().to_ascii_lowercase();
                    if t == "upgrade" {
                        is_websocket_upgrade = true;
                    } else if !t.is_empty()
                        && !matches!(
                            t.as_str(),
                            "host" | "content-length" | "transfer-encoding" | "content-type"
                        )
                        && !hop_by_hop.contains(&t)
                    {
                        hop_by_hop.push(t);
                    }
                }
            }
        }
    }
    let preserve_upgrade = has_upgrade_header && is_websocket_upgrade;

    let host_disp = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    let canonical_host = if port == 80 {
        format!("Host: {host_disp}\r\n")
    } else {
        format!("Host: {host_disp}:{port}\r\n")
    };

    let mut outgoing_req = format!("{method} {origin_form} {version}\r\n");
    let mut emitted_host = false;
    for line in header_lines {
        if let Some((name, _)) = line.split_once(':') {
            let name_lc = name.trim().to_ascii_lowercase();
            if (name_lc == "upgrade" && !preserve_upgrade)
                || matches!(
                    name_lc.as_str(),
                    "connection"
                        | "proxy-connection"
                        | "keep-alive"
                        | "proxy-authorization"
                        | "proxy-authenticate"
                        | "te"
                        | "trailer"
                        | "x-aether-no-lan"
                        | "x-aether-first-party"
                )
                || hop_by_hop.iter().any(|h| h == &name_lc)
            {
                continue;
            }
            if name_lc == "host" {
                if !emitted_host {
                    outgoing_req.push_str(&canonical_host);
                    emitted_host = true;
                }
                continue;
            }
        }
        outgoing_req.push_str(line);
        outgoing_req.push_str("\r\n");
    }
    if !emitted_host {
        outgoing_req.push_str(&canonical_host);
    }
    if preserve_upgrade {
        outgoing_req.push_str("Connection: Upgrade\r\n\r\n");
    } else {
        outgoing_req.push_str("Connection: close\r\n\r\n");
    }
    outgoing_req
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwarded_http_request_strips_keep_alive_and_injects_connection_close() {
        let headers = [
            "Host: example.com",
            "Connection: keep-alive, X-Custom-Hop",
            "Proxy-Connection: keep-alive",
            "Keep-Alive: timeout=5, max=100",
            "Proxy-Authorization: Basic secret",
            "X-Custom-Hop: drop-me",
            "User-Agent: Aether/2.0",
        ];
        let req = build_forwarded_http_request(
            "GET",
            "/index.html",
            "HTTP/1.1",
            "example.com",
            80,
            &headers,
        );
        assert!(req.starts_with("GET /index.html HTTP/1.1\r\n"));
        assert!(req.contains("Host: example.com\r\n"));
        assert!(req.contains("User-Agent: Aether/2.0\r\n"));
        assert!(req.ends_with("Connection: close\r\n\r\n"));
        assert!(!req.contains("keep-alive"));
        assert!(!req.contains("Proxy-Connection"));
        assert!(!req.contains("Keep-Alive"));
        assert!(!req.contains("Proxy-Authorization"));
        assert!(!req.contains("X-Custom-Hop"));
    }

    #[test]
    fn forwarded_http_request_preserves_websocket_upgrade_and_brackets_ipv6_host() {
        let headers = [
            "Connection: keep-alive, Upgrade",
            "Upgrade: websocket",
            "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==",
            "Sec-WebSocket-Version: 13",
        ];
        let req =
            build_forwarded_http_request("GET", "/ws", "HTTP/1.1", "2001:db8::1", 8080, &headers);
        assert!(req.contains("Host: [2001:db8::1]:8080\r\n"));
        assert!(req.contains("Upgrade: websocket\r\n"));
        assert!(req.ends_with("Connection: Upgrade\r\n\r\n"));
    }

    #[test]
    fn happy_eyeballs_interleaves_v4_first_and_dedups() {
        let ips: Vec<IpAddr> = vec![
            "2606:4700:4700::1111".parse().unwrap(),
            "2606:4700:4700::1001".parse().unwrap(),
            "1.1.1.1".parse().unwrap(),
            "1.1.1.1".parse().unwrap(),
            "1.0.0.1".parse().unwrap(),
        ];
        let ordered = interleave_happy_eyeballs_ips(&ips);
        assert_eq!(
            ordered,
            vec![
                "1.1.1.1".parse::<IpAddr>().unwrap(),
                "2606:4700:4700::1111".parse::<IpAddr>().unwrap(),
                "1.0.0.1".parse::<IpAddr>().unwrap(),
                "2606:4700:4700::1001".parse::<IpAddr>().unwrap(),
            ]
        );
    }

    #[test]
    fn rejects_smuggled_headers_and_protects_framing_headers_from_connection_stripping() {
        assert!(validate_forwarded_headers(
            "HTTP/1.1",
            &[
                "Host: example.com",
                "Content-Length: 5",
                "Transfer-Encoding: chunked",
            ]
        )
        .is_err());
        assert!(validate_forwarded_headers(
            "HTTP/1.1",
            &[
                "Host: example.com",
                "Content-Length: 5",
                "Content-Length: 10",
            ]
        )
        .is_err());
        assert!(validate_forwarded_headers("HTTP/1.1", &["Host: a", "Host: b"]).is_err());
        assert!(validate_forwarded_headers("HTTP/1.1", &["Content-Length : 5"]).is_err());
        assert!(validate_forwarded_headers("HTTP/1.1", &["X-Bad: foo\nInjected: bar"]).is_err());

        // `Connection: Content-Length, Host` must NOT strip framing/Host headers
        let headers = [
            "Host: example.com",
            "Connection: Content-Length, Host, X-Drop",
            "Content-Length: 4",
            "X-Drop: bye",
        ];
        assert!(validate_forwarded_headers("HTTP/1.1", &headers).is_ok());
        let out =
            build_forwarded_http_request("POST", "/api", "HTTP/1.1", "example.com", 80, &headers);
        assert!(out.contains("Host: example.com\r\n"));
        assert!(out.contains("Content-Length: 4\r\n"));
        assert!(!out.contains("X-Drop"));
    }

    #[tokio::test]
    async fn resolve_host_ipv4_first_handles_literals_and_localhost() {
        assert_eq!(
            resolve_host_ipv4_first("1.1.1.1", 443).await.unwrap(),
            vec!["1.1.1.1".parse::<IpAddr>().unwrap()]
        );
        assert_eq!(
            resolve_host_ipv4_first("[::1]", 443).await.unwrap(),
            vec!["::1".parse::<IpAddr>().unwrap()]
        );
        let local = resolve_host_ipv4_first("localhost", 80).await.unwrap();
        assert!(!local.is_empty());
        assert!(local[0].is_ipv4());
        assert!(resolve_host_ipv4_first("", 80).await.is_err());

        // Strict no-LAN resolved IP validation blocks private IPs when requested
        assert!(
            validate_resolved_ips(&["127.0.0.1".parse().unwrap()], 80, &[47189], true).is_err()
        );
        assert!(
            validate_resolved_ips(&["192.168.1.1".parse().unwrap()], 80, &[47189], true).is_err()
        );
        assert!(validate_resolved_ips(&["1.1.1.1".parse().unwrap()], 443, &[47189], true).is_ok());
    }

    #[test]
    fn proxy_auth_header_verifies_basic_token_in_constant_time() {
        // "secret" -> "c2VjcmV0", ":secret" -> "OnNlY3JldA==", "aether:secret" -> "YWV0aGVyOnNlY3JldA=="
        assert!(verify_proxy_auth_header(
            &["Host: example.com", "Proxy-Authorization: Basic c2VjcmV0"],
            "secret"
        ));
        assert!(verify_proxy_auth_header(
            &["Proxy-Authorization: Basic OnNlY3JldA=="],
            "secret"
        ));
        assert!(verify_proxy_auth_header(
            &["proxy-authorization: basic YWV0aGVyOnNlY3JldA=="],
            "secret"
        ));
        assert!(!verify_proxy_auth_header(&["Host: example.com"], "secret"));
        assert!(!verify_proxy_auth_header(
            &["Proxy-Authorization: Bearer c2VjcmV0"],
            "secret"
        ));
        assert!(!verify_proxy_auth_header(
            &["Proxy-Authorization: Basic d3Jvbmc="],
            "secret"
        ));
        assert!(!verify_proxy_auth_header(
            &[
                "Proxy-Authorization: Basic c2VjcmV0",
                "Proxy-Authorization: Basic c2VjcmV0"
            ],
            "secret"
        ));
    }

    #[tokio::test]
    async fn connect_via_addrs_blocks_resolved_self_loop_and_metadata_ips() {
        let err = connect_via_addrs(&["127.0.0.1".parse().unwrap()], 47189, &[47189], false)
            .await
            .unwrap_err();
        assert!(matches!(err, ConnectError::Security(_)));

        let err_v6 = connect_via_addrs(&["::1".parse().unwrap()], 47189, &[47189], false)
            .await
            .unwrap_err();
        assert!(matches!(err_v6, ConnectError::Security(_)));

        let err_meta = connect_via_addrs(
            &[
                "1.1.1.1".parse().unwrap(),
                "169.254.169.254".parse().unwrap(),
            ],
            80,
            &[47189],
            false,
        )
        .await
        .unwrap_err();
        assert!(matches!(err_meta, ConnectError::Security(_)));

        let err_meta_v6 =
            connect_via_addrs(&["fd00:ec2::254".parse().unwrap()], 80, &[47189], false)
                .await
                .unwrap_err();
        assert!(matches!(err_meta_v6, ConnectError::Security(_)));
    }

    #[test]
    fn bind_std_loopback_listener_enforces_exclusive_port_and_falls_back() {
        let (listener1, port1) = bind_std_loopback_listener(None).unwrap();
        assert_ne!(port1, 0);
        // Second bind requesting the same preferred port cannot co-bind and falls back to ephemeral
        let (listener2, port2) = bind_std_loopback_listener(Some(port1)).unwrap();
        assert_ne!(port2, 0);
        assert_ne!(port1, port2);
        drop(listener2);
        drop(listener1);
    }

    #[test]
    fn rewrites_mismatched_host_and_rejects_http10_or_invalid_transfer_encoding() {
        // Mismatched Host header must be rewritten to match dialed authority
        let req = build_forwarded_http_request(
            "GET",
            "/admin",
            "HTTP/1.1",
            "victim.example",
            8443,
            &["Host: attacker.evil", "Accept: */*"],
        );
        assert!(req.contains("Host: victim.example:8443\r\n"));
        assert!(!req.contains("attacker.evil"));

        // HTTP/1.0 must reject Transfer-Encoding
        assert!(validate_forwarded_headers(
            "HTTP/1.0",
            &["Host: example.com", "Transfer-Encoding: chunked"],
        )
        .is_err());

        // Duplicate or non-standard Transfer-Encoding must be rejected
        assert!(validate_forwarded_headers(
            "HTTP/1.1",
            &[
                "Host: example.com",
                "Transfer-Encoding: chunked",
                "Transfer-Encoding: chunked",
            ],
        )
        .is_err());
        assert!(validate_forwarded_headers(
            "HTTP/1.1",
            &["Host: example.com", "Transfer-Encoding: xchunked"],
        )
        .is_err());
        assert!(validate_forwarded_headers(
            "HTTP/1.1",
            &["Host: example.com", "Transfer-Encoding: identity"],
        )
        .is_err());
        assert!(validate_forwarded_headers(
            "HTTP/1.1",
            &["Host: example.com", "Transfer-Encoding: chunked, gzip"],
        )
        .is_err());
        assert!(validate_forwarded_headers(
            "HTTP/1.1",
            &["Host: example.com", "Transfer-Encoding: gzip, chunked"],
        )
        .is_ok());
        // RFC 7230 tchar characters in header names must be accepted
        assert!(validate_forwarded_headers(
            "HTTP/1.1",
            &["Host: example.com", "X-Custom+Tag~1*2!#$_`: ok"],
        )
        .is_ok());
    }

    #[tokio::test]
    async fn copy_half_with_idle_times_out_stalled_shutdown() {
        use std::pin::Pin;
        use std::task::{Context, Poll};

        struct StalledShutdownWriter;
        impl AsyncWrite for StalledShutdownWriter {
            fn poll_write(
                self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
                buf: &[u8],
            ) -> Poll<std::io::Result<usize>> {
                Poll::Ready(Ok(buf.len()))
            }
            fn poll_flush(
                self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
            ) -> Poll<std::io::Result<()>> {
                Poll::Ready(Ok(()))
            }
            fn poll_shutdown(
                self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
            ) -> Poll<std::io::Result<()>> {
                Poll::Pending
            }
        }

        let mut reader = tokio::io::empty();
        let mut writer = StalledShutdownWriter;
        let bytes_counter = AtomicU64::new(0);
        let epoch = std::time::Instant::now();
        let last_activity_ms = Arc::new(AtomicU64::new(0));
        let res = copy_half_with_idle_with_shutdown_timeout(
            &mut reader,
            &mut writer,
            RelayCopyConfig {
                bytes_counter: &bytes_counter,
                epoch,
                last_activity_ms: &last_activity_ms,
                idle_timeout: Duration::from_secs(30),
                shutdown_timeout: Duration::from_millis(20),
                flush_per_chunk: false,
            },
        )
        .await;
        assert!(res.is_ok());
    }

    #[test]
    fn forwarded_http_request_strips_x_aether_first_party_header() {
        let headers = [
            "Host: cdn.tracker.test",
            "X-Aether-First-Party: https://news.example.com/article",
            "x-aether-no-lan: 1",
            "Accept: */*",
        ];
        let req = build_forwarded_http_request(
            "GET",
            "/script.js",
            "HTTP/1.1",
            "cdn.tracker.test",
            80,
            &headers,
        );
        assert!(!req.to_ascii_lowercase().contains("x-aether-first-party"));
        assert!(!req.to_ascii_lowercase().contains("x-aether-no-lan"));
        assert!(req.contains("Accept: */*\r\n"));
    }

    #[tokio::test]
    async fn copy_half_with_idle_relays_bulk_64k_chunks_with_optional_flush() {
        use std::pin::Pin;
        use std::sync::atomic::AtomicUsize;
        use std::task::{Context, Poll};

        struct CountingWriter {
            written: Vec<u8>,
            flush_count: Arc<AtomicUsize>,
        }
        impl AsyncWrite for CountingWriter {
            fn poll_write(
                mut self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
                buf: &[u8],
            ) -> Poll<std::io::Result<usize>> {
                self.written.extend_from_slice(buf);
                Poll::Ready(Ok(buf.len()))
            }
            fn poll_flush(
                self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
            ) -> Poll<std::io::Result<()>> {
                self.flush_count.fetch_add(1, Ordering::Relaxed);
                Poll::Ready(Ok(()))
            }
            fn poll_shutdown(
                self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
            ) -> Poll<std::io::Result<()>> {
                Poll::Ready(Ok(()))
            }
        }

        let payload = vec![0x5Au8; 256 * 1024 + 123];

        // 1. Raw TcpStream mode (flush_per_chunk = false): zero per-chunk flushes
        let flushes_no = Arc::new(AtomicUsize::new(0));
        let mut reader_no = std::io::Cursor::new(payload.clone());
        let mut writer_no = CountingWriter {
            written: Vec::new(),
            flush_count: Arc::clone(&flushes_no),
        };
        let bytes_no = AtomicU64::new(0);
        let last_no = Arc::new(AtomicU64::new(0));
        copy_half_with_idle(
            &mut reader_no,
            &mut writer_no,
            RelayCopyConfig {
                bytes_counter: &bytes_no,
                epoch: std::time::Instant::now(),
                last_activity_ms: &last_no,
                idle_timeout: Duration::from_secs(10),
                shutdown_timeout: SHUTDOWN_TIMEOUT,
                flush_per_chunk: false,
            },
        )
        .await
        .unwrap();
        assert_eq!(writer_no.written.len(), payload.len());
        assert_eq!(bytes_no.load(Ordering::Relaxed) as usize, payload.len());
        assert_eq!(flushes_no.load(Ordering::Relaxed), 0);

        // 2. Arti DataStream mode (flush_per_chunk = true): flushes once per 64 KiB chunk (5 chunks)
        let flushes_yes = Arc::new(AtomicUsize::new(0));
        let mut reader_yes = std::io::Cursor::new(payload.clone());
        let mut writer_yes = CountingWriter {
            written: Vec::new(),
            flush_count: Arc::clone(&flushes_yes),
        };
        let bytes_yes = AtomicU64::new(0);
        let last_yes = Arc::new(AtomicU64::new(0));
        copy_half_with_idle(
            &mut reader_yes,
            &mut writer_yes,
            RelayCopyConfig {
                bytes_counter: &bytes_yes,
                epoch: std::time::Instant::now(),
                last_activity_ms: &last_yes,
                idle_timeout: Duration::from_secs(10),
                shutdown_timeout: SHUTDOWN_TIMEOUT,
                flush_per_chunk: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(writer_yes.written.len(), payload.len());
        assert_eq!(flushes_yes.load(Ordering::Relaxed), 5);
    }
}
