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
use tokio::sync::{watch, OwnedSemaphorePermit, Semaphore};

use crate::doh::DohResolver;
use crate::lanes::WorkspaceLaneRouter;
use crate::security::{is_onion_host, MAX_CONCURRENT_CONNECTIONS, MAX_HEADER_BYTES};
use crate::tor::{TorConnectError, TorEngine};
use crate::{TunnelMode, TunnelRuntimeConfig};

use self::auth::{
    write_proxy_auth_required, MissingAuthRateBudget, ProxyAuthCheck,
    MAX_CONCURRENT_INVALID_BACKOFF, MAX_CONCURRENT_MISSING_AUTH,
};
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
    pub workspace_proxy_passwords: RwLock<HashMap<String, zeroize::Zeroizing<String>>>,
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
    let missing_auth_semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_MISSING_AUTH));
    let invalid_backoff_semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_INVALID_BACKOFF));
    let missing_auth_budget = Arc::new(MissingAuthRateBudget::new());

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
                            let conn_missing_sem = Arc::clone(&missing_auth_semaphore);
                            let conn_invalid_sem = Arc::clone(&invalid_backoff_semaphore);
                            let conn_missing_budget = Arc::clone(&missing_auth_budget);
                            tokio::spawn(async move {
                                let _guard = ActiveConnGuard::enter(Arc::clone(&conn_state));
                                tokio::select! {
                                    _ = wait_for_shutdown(&mut conn_shutdown) => {}
                                    _ = handle_client(
                                        stream,
                                        conn_state,
                                        permit,
                                        conn_missing_sem,
                                        conn_invalid_sem,
                                        conn_missing_budget,
                                    ) => {}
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

async fn handle_client(
    mut client: TcpStream,
    state: Arc<ProxySharedState>,
    conn_permit: OwnedSemaphorePermit,
    missing_auth_semaphore: Arc<Semaphore>,
    invalid_backoff_semaphore: Arc<Semaphore>,
    missing_auth_budget: Arc<MissingAuthRateBudget>,
) -> std::io::Result<()> {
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
        match state.check_proxy_auth_header(&header_lines, &expected_token) {
            ProxyAuthCheck::Valid => {
                state.record_auth_success(peer_ip);
            }
            ProxyAuthCheck::Missing => {
                // Normal RFC 7235 cold-start 407 challenge; release the main 512-permit slot
                // immediately and enforce a separate soft concurrency/rate budget so an
                // unauthenticated local flood cannot exhaust connection permits or trigger lockout.
                drop(conn_permit);
                let Ok(_missing_permit) = missing_auth_semaphore.try_acquire_owned() else {
                    return Ok(());
                };
                if !missing_auth_budget.allow(peer_ip) {
                    let _ = write_http_error(
                        &mut client,
                        503,
                        "Service Unavailable",
                        "Too many unauthenticated proxy challenges",
                    )
                    .await;
                    return Ok(());
                }
                let realm = state.current_proxy_auth_realm();
                write_proxy_auth_required(&mut client, realm.as_deref()).await?;
                return Ok(());
            }
            ProxyAuthCheck::Invalid => {
                // Release the main MAX_CONCURRENT_CONNECTIONS permit BEFORE sleeping on backoff
                // so invalid-credential floods cannot hold all 512 permits while sleeping.
                drop(conn_permit);
                if let Some(backoff) = state.check_auth_rate_limit(peer_ip) {
                    if let Ok(_backoff_permit) = invalid_backoff_semaphore.try_acquire_owned() {
                        tokio::time::sleep(backoff).await;
                    }
                    return Ok(());
                }
                let (should_close, backoff) = state.record_auth_failure(peer_ip);
                if !backoff.is_zero() {
                    if let Ok(_backoff_permit) = invalid_backoff_semaphore.try_acquire_owned() {
                        tokio::time::sleep(backoff).await;
                    } else if should_close {
                        return Ok(());
                    }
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

    let _conn_permit = conn_permit;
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
    // Fail-closed: if this workspace's persisted non-Direct lane failed hydration, never fall
    // back to Direct clearnet.
    if let Some(block_reason) =
        workspace_id.and_then(|id| state.lane_router.blocked_reason_for_isolation_id(id))
    {
        state.blocked_leaks.fetch_add(1, Ordering::Relaxed);
        write_http_error(
            client,
            503,
            "Service Unavailable",
            &format!("Workspace network lane is fail-closed: {block_reason}"),
        )
        .await?;
        return Ok(None);
    }
    // Explicit workspace policies are always consulted so an explicit `Direct` policy retains its
    // `block_lan_ssrf` setting (default `true`) even when global mode is `Off`/`Doh`/`FastDpi`.
    // Non-`Direct` workspace policies override the global switchboard mode, and `WireGuard`
    // always fails closed instead of falling onto `custom_proxy_url`.
    let ws_policy = workspace_id.and_then(|id| state.lane_router.get_policy_for_isolation_id(id));
    let mut cfg = state.current_config();
    let (
        mode,
        effective_strict_no_lan,
        effective_first_party,
        workspace_key,
        exit_country_override,
    ) = if let Some(ref pol) = ws_policy {
        if pol.mode == crate::lanes::WorkspaceRouteMode::WireGuard {
            state.blocked_leaks.fetch_add(1, Ordering::Relaxed);
            write_http_error(
                client,
                501,
                "Not Implemented",
                crate::lanes::WIREGUARD_UNIMPLEMENTED_ERR,
            )
            .await?;
            return Ok(None);
        }
        if pol.mode != crate::lanes::WorkspaceRouteMode::Direct {
            if let Err(sec_err) = pol.validate_target(host, port) {
                state.blocked_leaks.fetch_add(1, Ordering::Relaxed);
                write_http_error(client, 403, "Forbidden", &sec_err.to_string()).await?;
                return Ok(None);
            }
            if let Some(ref custom_proxy) = pol.custom_proxy_url {
                cfg.custom_proxy_url = custom_proxy.clone();
            } else if pol.mode == crate::lanes::WorkspaceRouteMode::CustomProxy {
                cfg.custom_proxy_url.clear();
            }
            (
                pol.mode.to_tunnel_mode(),
                strict_no_lan || pol.block_lan_ssrf,
                first_party.map(str::to_string),
                Some(pol.isolation_key.clone()),
                pol.tor_exit_country.clone(),
            )
        } else {
            (
                state.current_mode(),
                strict_no_lan || pol.block_lan_ssrf,
                first_party.map(str::to_string),
                Some(pol.isolation_key.clone()),
                None,
            )
        }
    } else {
        (
            state.current_mode(),
            strict_no_lan,
            first_party.map(str::to_string),
            workspace_id.map(|id| state.lane_router.isolation_key_for(id)),
            None,
        )
    };
    let effective_fp_ref = effective_first_party.as_deref();
    let workspace_key_ref = workspace_key.as_deref();
    let exit_country_override_ref = exit_country_override.as_deref();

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
                .connect_with_first_party_and_workspace(
                    host,
                    port,
                    cfg.block_lan_in_tor || effective_strict_no_lan,
                    effective_fp_ref,
                    workspace_key_ref,
                    exit_country_override_ref,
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

#[cfg(test)]
mod v3_lane_and_hardening_tests {
    use super::*;
    use crate::lanes::{WorkspaceRouteMode, WorkspaceRoutePolicy};
    use base64::Engine as _;

    fn basic_header(user: &str, pass: &str) -> String {
        let encoded = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
        format!("Proxy-Authorization: Basic {encoded}")
    }

    fn test_state(mode: TunnelMode, auth_token: Option<&str>) -> Arc<ProxySharedState> {
        let (mode_epoch_tx, _) = watch::channel(1u64);
        Arc::new(ProxySharedState {
            mode: RwLock::new(mode),
            config: RwLock::new(TunnelRuntimeConfig::default()),
            doh: Arc::new(DohResolver::new("cloudflare", "")),
            tor: Arc::new(TorEngine::new(
                std::env::temp_dir().join("aether-v3-proxy-lane-test-tor"),
            )),
            lane_router: Arc::new(WorkspaceLaneRouter::new()),
            active_connections: AtomicU32::new(0),
            bytes_proxied: AtomicU64::new(0),
            blocked_leaks: AtomicU64::new(0),
            shutting_down: AtomicBool::new(false),
            mode_epoch: AtomicU64::new(1),
            mode_epoch_tx,
            local_proxy_port: AtomicU16::new(0),
            bound_proxy_ports: RwLock::new(Vec::new()),
            proxy_auth_token: RwLock::new(auth_token.map(String::from)),
            proxy_auth_realm: RwLock::new(Some("aether-v3-test".into())),
            workspace_proxy_passwords: RwLock::new(HashMap::new()),
            proxy_config_error: RwLock::new(None),
            auth_failures: Mutex::new(HashMap::new()),
        })
    }

    #[tokio::test]
    async fn global_off_with_workspace_lanes_routes_direct_and_enforces_tor_fail_closed() {
        // Echo server check proves direct/unbound workspaces connect upstream without failing closed.
        let echo_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let echo_port = echo_listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = echo_listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 4];
                    if s.read_exact(&mut buf).await.is_ok() {
                        let _ = s.write_all(&buf).await;
                    }
                });
            }
        });

        let state = test_state(TunnelMode::Off, Some("aether:secret-pw"));
        state
            .lane_router
            .set_workspace_mode("ws-research", WorkspaceRouteMode::Tor)
            .unwrap();
        let mut allow_lan_direct =
            WorkspaceRoutePolicy::new("ws-default", WorkspaceRouteMode::Direct).unwrap();
        allow_lan_direct.block_lan_ssrf = false;
        state.lane_router.bind_workspace(allow_lan_direct).unwrap();
        state
            .lane_router
            .set_workspace_mode("ws-strict-direct", WorkspaceRouteMode::Direct)
            .unwrap();

        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let proxy_port = start_loopback_proxy(Arc::clone(&state), shutdown_rx)
            .await
            .unwrap();
        state.local_proxy_port.store(proxy_port, Ordering::Release);
        state.add_bound_proxy_port(proxy_port);

        // 1. Default aether user (no ws_policy) connects directly upstream with global Off.
        let mut s_default = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
        let req_default = format!(
            "CONNECT 127.0.0.1:{echo_port} HTTP/1.1\r\nHost: 127.0.0.1:{echo_port}\r\n{}\r\n\r\n",
            basic_header("aether", "secret-pw")
        );
        s_default.write_all(req_default.as_bytes()).await.unwrap();
        let mut hdr = [0u8; 64];
        let n = s_default.read(&mut hdr).await.unwrap();
        assert!(
            String::from_utf8_lossy(&hdr[..n]).starts_with("HTTP/1.1 200 Connection Established"),
            "expected 200 for unbound user in global Off, got: {}",
            String::from_utf8_lossy(&hdr[..n])
        );
        s_default.write_all(b"PING").await.unwrap();
        let mut pong = [0u8; 4];
        s_default.read_exact(&mut pong).await.unwrap();
        assert_eq!(&pong, b"PING");

        // 2. Explicit Direct workspace (ws-ws-default) also connects directly upstream without failing closed.
        let mut s_direct = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
        let req_direct = format!(
            "CONNECT 127.0.0.1:{echo_port} HTTP/1.1\r\nHost: 127.0.0.1:{echo_port}\r\n{}\r\n\r\n",
            basic_header("ws-ws-default", "secret-pw")
        );
        s_direct.write_all(req_direct.as_bytes()).await.unwrap();
        let n = s_direct.read(&mut hdr).await.unwrap();
        assert!(
            String::from_utf8_lossy(&hdr[..n]).starts_with("HTTP/1.1 200 Connection Established"),
            "expected 200 for Direct workspace in global Off, got: {}",
            String::from_utf8_lossy(&hdr[..n])
        );

        // 2b. Explicit Direct workspace with default block_lan_ssrf=true blocks loopback with 403.
        let mut s_strict_direct = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
        let req_strict_direct = format!(
            "CONNECT 127.0.0.1:{echo_port} HTTP/1.1\r\nHost: 127.0.0.1:{echo_port}\r\n{}\r\n\r\n",
            basic_header("ws-ws-strict-direct", "secret-pw")
        );
        s_strict_direct
            .write_all(req_strict_direct.as_bytes())
            .await
            .unwrap();
        let mut strict_resp = [0u8; 512];
        let n = s_strict_direct.read(&mut strict_resp).await.unwrap();
        assert!(
            String::from_utf8_lossy(&strict_resp[..n]).starts_with("HTTP/1.1 403 Forbidden"),
            "explicit Direct workspace with default block_lan_ssrf=true must block loopback, got: {}",
            String::from_utf8_lossy(&strict_resp[..n])
        );

        // 3. Tor workspace (ws-ws-research) blocks LAN IP with 403 AND fails closed (503) for public host while Tor is unbootstrapped!
        let mut s_tor_lan = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
        let req_tor_lan = format!(
            "CONNECT 127.0.0.1:{echo_port} HTTP/1.1\r\nHost: 127.0.0.1:{echo_port}\r\n{}\r\n\r\n",
            basic_header("ws-ws-research", "secret-pw")
        );
        s_tor_lan.write_all(req_tor_lan.as_bytes()).await.unwrap();
        let mut resp_buf = [0u8; 512];
        let n = s_tor_lan.read(&mut resp_buf).await.unwrap();
        assert!(
            String::from_utf8_lossy(&resp_buf[..n]).starts_with("HTTP/1.1 403 Forbidden"),
            "Tor workspace must block loopback target with 403, got: {}",
            String::from_utf8_lossy(&resp_buf[..n])
        );

        let mut s_tor_pub = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
        let req_tor_pub = format!(
            "CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n{}\r\n\r\n",
            basic_header("ws-ws-research", "secret-pw")
        );
        s_tor_pub.write_all(req_tor_pub.as_bytes()).await.unwrap();
        let n = s_tor_pub.read(&mut resp_buf).await.unwrap();
        let tor_pub_resp = String::from_utf8_lossy(&resp_buf[..n]);
        assert!(
            tor_pub_resp.starts_with("HTTP/1.1 503 Service Unavailable"),
            "Tor workspace must fail closed 503 when unbootstrapped even in global Off, got: {tor_pub_resp}"
        );

        // 4. CustomProxy workspace enforces its bound upstream policy cleanly.
        let mut custom =
            WorkspaceRoutePolicy::new("ws-custom", WorkspaceRouteMode::CustomProxy).unwrap();
        custom.custom_proxy_url = Some("http://proxy.example.net:8080".into());
        custom.block_lan_ssrf = true;
        state.lane_router.bind_workspace(custom).unwrap();
        let mut s_custom_lan = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
        let req_custom_lan = format!(
            "CONNECT 127.0.0.1:{echo_port} HTTP/1.1\r\nHost: 127.0.0.1:{echo_port}\r\n{}\r\n\r\n",
            basic_header("ws-ws-custom", "secret-pw")
        );
        s_custom_lan
            .write_all(req_custom_lan.as_bytes())
            .await
            .unwrap();
        let n = s_custom_lan.read(&mut resp_buf).await.unwrap();
        assert!(
            String::from_utf8_lossy(&resp_buf[..n]).starts_with("HTTP/1.1 403 Forbidden"),
            "CustomProxy workspace with block_lan_ssrf must reject loopback with 403"
        );

        // 5. WireGuard workspace fails closed with 501 even if a global custom_proxy_url is configured.
        {
            let mut cfg_guard = state.config.write().unwrap();
            cfg_guard.custom_proxy_url = "http://proxy.example.net:8080".into();
        }
        let wg_pol =
            WorkspaceRoutePolicy::new("ws-wg-legacy", WorkspaceRouteMode::WireGuard).unwrap();
        assert!(state.lane_router.bind_workspace(wg_pol).is_err());

        let _ = shutdown_tx.send(true);
    }

    #[tokio::test]
    async fn invalid_auth_releases_connection_permit_before_backoff_sleep() {
        // Test directly with a 1-permit main semaphore: an Invalid credential entering backoff
        // MUST release its main connection permit BEFORE sleeping so a second request can acquire it immediately.
        let main_sem = Arc::new(Semaphore::new(1));
        let missing_sem = Arc::new(Semaphore::new(MAX_CONCURRENT_MISSING_AUTH));
        let backoff_sem = Arc::new(Semaphore::new(MAX_CONCURRENT_INVALID_BACKOFF));
        let missing_budget = Arc::new(MissingAuthRateBudget::new());
        let state = test_state(TunnelMode::Off, Some("aether:secret-pw"));

        // Pre-populate 4 prior failures so the next invalid attempt triggers 150ms backoff sleep.
        let localhost = IpAddr::V4(Ipv4Addr::LOCALHOST);
        for _ in 0..4 {
            let _ = state.record_auth_failure(localhost);
        }

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let permit = Arc::clone(&main_sem).try_acquire_owned().unwrap();
        assert_eq!(main_sem.available_permits(), 0);

        let state_srv = Arc::clone(&state);
        let server_task = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            let _ = handle_client(
                sock,
                state_srv,
                permit,
                missing_sem,
                backoff_sem,
                missing_budget,
            )
            .await;
        });

        let mut cli = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let bad_req = format!(
            "CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n{}\r\n\r\n",
            basic_header("aether", "wrong-pw")
        );
        cli.write_all(bad_req.as_bytes()).await.unwrap();

        // While server_task is still sleeping its 150ms backoff, the main semaphore permit MUST
        // already be released (well under 100ms).
        let start = std::time::Instant::now();
        let reacquired = tokio::time::timeout(
            Duration::from_millis(100),
            Arc::clone(&main_sem).acquire_owned(),
        )
        .await
        .expect("main connection permit must be released before invalid-auth backoff sleep")
        .unwrap();
        assert!(start.elapsed() < Duration::from_millis(100));
        drop(reacquired);
        let _ = server_task.await;
    }
}
