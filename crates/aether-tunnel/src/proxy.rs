mod auth;
mod connect;
mod handlers;
mod http;
mod listener;
mod relay;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
#[cfg(not(target_os = "windows"))]
use std::net::SocketAddr;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, Semaphore};

use crate::doh::DohResolver;
use crate::lanes::WorkspaceLaneRouter;
use crate::security::{is_onion_host, MAX_CONCURRENT_CONNECTIONS, MAX_HEADER_BYTES};
use crate::tor::{TorConnectError, TorEngine};
use crate::{TunnelMode, TunnelRuntimeConfig};

use self::auth::{check_proxy_auth_header, write_proxy_auth_required, ProxyAuthCheck};
use self::connect::{connect_via_addrs, ConnectError};
use self::handlers::{
    connect_doh_upstream, connect_off_upstream, connect_proxy_upstream, handle_connect,
    handle_plain_http, write_with_handshake_timeout, ConnectedUpstream, DohUpstreamTarget,
    ModeUpstreamStream,
};
use self::http::{
    extract_first_party_header, extract_workspace_from_headers, has_strict_no_lan_header,
    parse_request_head,
};
use self::listener::{wait_for_shutdown, ActiveConnGuard};
use self::relay::{RelayCopyConfig, RELAY_BUF_SIZE};

pub use self::auth::AuthFailureEntry;
pub use self::listener::{
    spawn_standby_port_adoption, start_loopback_proxy, start_loopback_proxy_with_preferred_port,
};
pub use self::relay::relay_bidirectional_with_timeout;

pub(super) const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_OVERLOAD_RESPONDER_TASKS: usize = 32;

/// Shared runtime state read by the local loopback HTTP/1.1 switchboard proxy.
pub struct ProxySharedState {
    pub mode: RwLock<TunnelMode>,
    pub config: RwLock<TunnelRuntimeConfig>,
    pub doh: Arc<DohResolver>,
    pub tor: Arc<TorEngine>,
    pub lane_router: Arc<WorkspaceLaneRouter>,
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
}

/// Default loopback port preferred by desktop browser launches so WebView2 processes
/// sharing profile directories keep stable `--proxy-server` arguments across windows.
pub const DEFAULT_PREFERRED_PROXY_PORT: u16 = 47189;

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

async fn handle_client(mut client: TcpStream, state: Arc<ProxySharedState>) -> std::io::Result<()> {
    let _ = client.set_nodelay(true);
    let peer_ip = client
        .peer_addr()
        .map(|addr| addr.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));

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

    let parsed = match parse_request_head(&head_bytes) {
        Ok(p) => p,
        Err(msg) => {
            write_http_error(&mut client, 400, "Bad Request", msg).await?;
            return Ok(());
        }
    };
    let method = parsed.method;
    let target = parsed.target;
    let version = parsed.version;
    let header_lines = parsed.header_lines;

    if let Some(expected_token) = state.current_proxy_auth_token() {
        match check_proxy_auth_header(&header_lines, &expected_token) {
            ProxyAuthCheck::Valid => {
                state.clear_auth_failures(peer_ip);
            }
            ProxyAuthCheck::Missing => {
                // Normal RFC 7235 cold-start 407 challenge; never increment failure count or lock out.
                let realm = state.current_proxy_auth_realm();
                write_proxy_auth_required(&mut client, realm.as_deref()).await?;
                return Ok(());
            }
            ProxyAuthCheck::Invalid => {
                if let Some(backoff) = state.check_auth_rate_limit(peer_ip) {
                    tokio::time::sleep(backoff).await;
                    return Ok(());
                }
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
        }
    }

    let workspace_id = extract_workspace_from_headers(&header_lines);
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
            workspace_id.as_deref(),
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
            workspace_id.as_deref(),
        )
        .await
    }
}

#[allow(clippy::too_many_arguments)]
async fn connect_upstream_for_mode(
    client: &mut TcpStream,
    state: &ProxySharedState,
    host: &str,
    port: u16,
    local_ports: &[u16],
    strict_no_lan: bool,
    first_party: Option<&str>,
    workspace_id: Option<&str>,
) -> std::io::Result<Option<ConnectedUpstream>> {
    let mode_rx = state.subscribe_mode_epoch();
    let initial_mode_epoch = *mode_rx.borrow();
    let ws_policy = workspace_id.and_then(|id| state.lane_router.get_policy(id));
    let mut cfg = state.current_config();
    let (mode, effective_strict_no_lan, effective_first_party) = if let Some(ref pol) = ws_policy {
        if let Err(sec_err) = pol.validate_target(host, port) {
            state.blocked_leaks.fetch_add(1, Ordering::Relaxed);
            write_http_error(client, 403, "Forbidden", &sec_err.to_string()).await?;
            return Ok(None);
        }
        if let Some(ref custom_proxy) = pol.custom_proxy_url {
            cfg.custom_proxy_url = custom_proxy.clone();
        }
        let isolated_fp = if pol.mode == crate::lanes::WorkspaceRouteMode::Tor {
            let base = first_party
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(host);
            // Prefix subdomain with workspace isolation key so different workspaces using the
            // same registrable domain never collide when routed through the Tor lane.
            Some(format!("{}.{base}", pol.isolation_key))
        } else {
            first_party.map(str::to_string)
        };
        (
            pol.mode.to_tunnel_mode(),
            strict_no_lan || pol.block_lan_ssrf,
            isolated_fp,
        )
    } else {
        (
            state.current_mode(),
            strict_no_lan,
            first_party.map(str::to_string),
        )
    };
    let effective_fp_ref = effective_first_party.as_deref();

    if mode != TunnelMode::Tor && is_onion_host(host) {
        state.blocked_leaks.fetch_add(1, Ordering::Relaxed);
        write_http_error(
            client,
            403,
            "Forbidden",
            ".onion hidden services are only permitted in Tor mode (clearnet DNS leak blocked)",
        )
        .await?;
        return Ok(None);
    }

    let (stream, circuit_watch, flush_initial_write, flush_upstream_per_chunk) = match mode {
        TunnelMode::Off => {
            let Some(s) = connect_off_upstream(
                client,
                state,
                host,
                port,
                local_ports,
                effective_strict_no_lan,
            )
            .await?
            else {
                return Ok(None);
            };
            (s, None, false, false)
        }
        TunnelMode::Doh => {
            let Some(s) = connect_doh_upstream(
                client,
                state,
                DohUpstreamTarget {
                    host,
                    port,
                    local_ports,
                    use_doh_if_public: true,
                    strict_no_lan: effective_strict_no_lan,
                    set_nodelay: false,
                },
            )
            .await?
            else {
                return Ok(None);
            };
            (s, None, false, false)
        }
        TunnelMode::FastDpi => {
            let Some(s) = connect_doh_upstream(
                client,
                state,
                DohUpstreamTarget {
                    host,
                    port,
                    local_ports,
                    use_doh_if_public: state.doh.is_enabled(),
                    strict_no_lan: effective_strict_no_lan,
                    set_nodelay: true,
                },
            )
            .await?
            else {
                return Ok(None);
            };
            (s, None, false, false)
        }
        TunnelMode::Tor => {
            let circuit_rx = state.tor.subscribe_circuit_epoch();
            let initial_circuit_epoch = *circuit_rx.borrow();
            // Fail-closed: NEVER resolve locally or fall back to direct/DoH/FastDpi.
            let tor_stream = match state
                .tor
                .connect_with_first_party(
                    host,
                    port,
                    cfg.block_lan_in_tor || effective_strict_no_lan,
                    effective_fp_ref,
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
                    write_http_error(client, 403, "Forbidden", err_body).await?;
                    return Ok(None);
                }
                Err(TorConnectError::NotReady(_)) => {
                    write_http_error(
                        client,
                        503,
                        "Service Unavailable",
                        "Tor is unavailable or still bootstrapping (fail-closed)",
                    )
                    .await?;
                    return Ok(None);
                }
                Err(TorConnectError::ConnectFailed(_)) => {
                    write_http_error(
                        client,
                        502,
                        "Bad Gateway",
                        "Tor exit stream connection failed",
                    )
                    .await?;
                    return Ok(None);
                }
            };
            (
                ModeUpstreamStream::Tor(Box::new(tor_stream)),
                Some((circuit_rx, initial_circuit_epoch)),
                true,
                true,
            )
        }
        TunnelMode::Proxy => {
            let Some(s) =
                connect_proxy_upstream(client, state, &cfg, host, port, effective_strict_no_lan)
                    .await?
            else {
                return Ok(None);
            };
            (s, None, true, false)
        }
    };

    Ok(Some(ConnectedUpstream {
        stream,
        mode,
        cfg,
        mode_rx,
        initial_mode_epoch,
        circuit_watch,
        flush_initial_write,
        flush_upstream_per_chunk,
    }))
}

#[cfg(target_os = "windows")]
mod win_sock_exclusive {
    use std::net::{Ipv4Addr, TcpListener};
    use std::os::windows::io::{FromRawSocket, RawSocket};

    use windows_sys::Win32::Networking::WinSock::{
        bind, closesocket, listen, setsockopt, socket, WSAGetLastError, WSAStartup, AF_INET,
        INVALID_SOCKET, IN_ADDR, IN_ADDR_0, IPPROTO_TCP, SOCKADDR, SOCKADDR_IN, SOCKET,
        SOCKET_ERROR, SOCK_STREAM, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, WSADATA,
    };

    const LISTEN_BACKLOG: i32 = 128;

    /// RAII guard ensuring a raw Winsock `SOCKET` is closed if setup fails before
    /// ownership is transferred to `std::net::TcpListener`.
    struct SocketGuard(SOCKET);

    impl SocketGuard {
        fn into_raw(self) -> SOCKET {
            let sock = self.0;
            std::mem::forget(self);
            sock
        }
    }

    impl Drop for SocketGuard {
        fn drop(&mut self) {
            // SAFETY: `self.0` is a valid, exclusively owned Winsock socket handle that was
            // not transferred to `TcpListener::from_raw_socket`.
            unsafe {
                closesocket(self.0);
            }
        }
    }

    fn ensure_winsock_init() -> std::io::Result<()> {
        static INIT: std::sync::OnceLock<Result<(), i32>> = std::sync::OnceLock::new();
        let res = INIT.get_or_init(|| {
            let mut data = WSADATA::default();
            // SAFETY: `WSAStartup` initializes Winsock 2.2 and writes version details into
            // the valid stack-allocated `WSADATA` out-parameter.
            let rc = unsafe { WSAStartup(0x0202, &mut data) };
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

        // SAFETY: Winsock 2.2 has been initialized above and all arguments are valid Winsock
        // constants; failures are checked immediately against `INVALID_SOCKET`.
        let raw_sock = unsafe { socket(i32::from(AF_INET), SOCK_STREAM, IPPROTO_TCP) };
        if raw_sock == INVALID_SOCKET {
            // SAFETY: `WSAGetLastError` reads the thread-local error code after a failed Winsock call.
            return Err(std::io::Error::from_raw_os_error(unsafe {
                WSAGetLastError()
            }));
        }
        let guard = SocketGuard(raw_sock);

        let exclusive: i32 = 1;
        // SAFETY: `guard.0` is a live Winsock socket and `&exclusive` points to a valid `i32`
        // whose exact byte length is passed as `optlen` for `SO_EXCLUSIVEADDRUSE`.
        if unsafe {
            setsockopt(
                guard.0,
                SOL_SOCKET,
                SO_EXCLUSIVEADDRUSE,
                (&exclusive as *const i32).cast::<u8>(),
                std::mem::size_of::<i32>() as i32,
            )
        } == SOCKET_ERROR
        {
            // SAFETY: `WSAGetLastError` reads the thread-local error code from the failed `setsockopt`.
            return Err(std::io::Error::from_raw_os_error(unsafe {
                WSAGetLastError()
            }));
        }

        let addr = SOCKADDR_IN {
            sin_family: AF_INET,
            sin_port: port.to_be(),
            sin_addr: IN_ADDR {
                S_un: IN_ADDR_0 {
                    S_addr: u32::from_ne_bytes(Ipv4Addr::LOCALHOST.octets()),
                },
            },
            sin_zero: [0; 8],
        };
        // SAFETY: `SOCKADDR_IN` is ABI-compatible with `SOCKADDR` for `AF_INET`, valid for the
        // duration of `bind`, and its exact byte length is passed as `namelen`.
        if unsafe {
            bind(
                guard.0,
                (&addr as *const SOCKADDR_IN).cast::<SOCKADDR>(),
                std::mem::size_of::<SOCKADDR_IN>() as i32,
            )
        } == SOCKET_ERROR
        {
            // SAFETY: `WSAGetLastError` reads the thread-local error code from the failed `bind`.
            return Err(std::io::Error::from_raw_os_error(unsafe {
                WSAGetLastError()
            }));
        }

        // SAFETY: `guard.0` is a valid, bound TCP socket.
        if unsafe { listen(guard.0, LISTEN_BACKLOG) } == SOCKET_ERROR {
            // SAFETY: `WSAGetLastError` reads the thread-local error code from the failed `listen`.
            return Err(std::io::Error::from_raw_os_error(unsafe {
                WSAGetLastError()
            }));
        }

        let owned_sock = guard.into_raw();
        // SAFETY: `owned_sock` is a valid, bound, listening Winsock TCP socket whose exclusive
        // ownership is transferred to `std::net::TcpListener` (`guard` was forgotten via `into_raw`).
        Ok(unsafe { TcpListener::from_raw_socket(owned_sock as RawSocket) })
    }
}

/// Connects to the first reachable address in `ips` using RFC 8305 staggered Happy Eyeballs racing,
/// optionally blocking private/local IPs when `block_private_ips` is `true`.
pub(crate) async fn connect_ips_happy_eyeballs_ports_with_policy(
    ips: &[IpAddr],
    port: u16,
    local_proxy_ports: &[u16],
    block_private_ips: bool,
) -> std::io::Result<TcpStream> {
    connect_via_addrs(ips, port, local_proxy_ports, block_private_ips)
        .await
        .map_err(|e| match e {
            ConnectError::Security(sec) => {
                std::io::Error::new(std::io::ErrorKind::PermissionDenied, sec.to_string())
            }
            ConnectError::Io(io_err) => io_err,
        })
}

async fn copy_half_with_shutdown_timeout<R, W>(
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
        last_activity_us,
        shutdown_timeout,
        flush_per_chunk,
    } = cfg;
    let mut buf = Box::new([0u8; RELAY_BUF_SIZE]);

    loop {
        let n = reader.read(&mut buf[..]).await?;
        if n == 0 {
            let _ = tokio::time::timeout(shutdown_timeout, writer.shutdown()).await;
            return Ok(());
        }
        last_activity_us.store(epoch.elapsed().as_micros() as u64, Ordering::Release);
        writer.write_all(&buf[..n]).await?;
        if flush_per_chunk {
            // Flushing ensures buffered streams like Arti Tor DataStream transmit cells immediately.
            writer.flush().await?;
        }
        last_activity_us.store(epoch.elapsed().as_micros() as u64, Ordering::Release);
        bytes_counter.fetch_add(n as u64, Ordering::Relaxed);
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

pub(super) async fn write_http_error(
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
