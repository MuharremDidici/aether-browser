use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, Semaphore};

use crate::doh::DohResolver;
use crate::dpi::write_initial_flight;
use crate::security::{
    parse_connect_target, parse_http_proxy_target, MAX_CONCURRENT_CONNECTIONS, MAX_HEADER_BYTES,
};
use crate::tor::{TorConnectError, TorEngine};
use crate::{TunnelMode, TunnelRuntimeConfig};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// Shared runtime state read by the local loopback HTTP/1.1 proxy server.
pub struct ProxySharedState {
    pub mode: RwLock<TunnelMode>,
    pub config: RwLock<TunnelRuntimeConfig>,
    pub doh: Arc<DohResolver>,
    pub tor: Arc<TorEngine>,
    pub active_connections: AtomicU32,
    pub bytes_proxied: AtomicU64,
    pub shutting_down: AtomicBool,
}

impl ProxySharedState {
    pub fn current_mode(&self) -> TunnelMode {
        self.mode.read().map(|g| *g).unwrap_or(TunnelMode::Off)
    }

    pub fn current_config(&self) -> TunnelRuntimeConfig {
        self.config
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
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

/// Spawns the accept loop for a bound `127.0.0.1` listener, cancelling active relay tasks
/// immediately when `shutdown_rx` becomes `true`.
pub fn spawn_listener_accept_loop(
    listener: TcpListener,
    state: Arc<ProxySharedState>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_CONNECTIONS));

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
                                let mut s = stream;
                                let _ = write_http_error(
                                    &mut s,
                                    503,
                                    "Service Unavailable",
                                    "Too many concurrent connections",
                                ).await;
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
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        loop {
            tokio::select! {
                _ = wait_for_shutdown(&mut shutdown_rx) => break,
                _ = tokio::time::sleep(Duration::from_millis(1500)) => {
                    if *shutdown_rx.borrow() || state.shutting_down.load(Ordering::Acquire) {
                        break;
                    }
                    if let Ok(listener) = TcpListener::bind(addr).await {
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
    let listener = match preferred_port.filter(|p| *p > 0) {
        Some(port) => {
            let preferred_addr = SocketAddr::from(([127, 0, 0, 1], port));
            match TcpListener::bind(preferred_addr).await {
                Ok(l) => l,
                Err(_) => {
                    let ephemeral_addr = SocketAddr::from(([127, 0, 0, 1], 0));
                    TcpListener::bind(ephemeral_addr)
                        .await
                        .map_err(|e| format!("failed to bind loopback proxy on 127.0.0.1:0: {e}"))?
                }
            }
        }
        None => {
            let bind_addr = SocketAddr::from(([127, 0, 0, 1], 0));
            TcpListener::bind(bind_addr)
                .await
                .map_err(|e| format!("failed to bind loopback proxy on 127.0.0.1:0: {e}"))?
        }
    };

    let port = listener
        .local_addr()
        .map_err(|e| format!("failed to read proxy local address: {e}"))?
        .port();

    spawn_listener_accept_loop(listener, state, shutdown_rx);

    Ok(port)
}

async fn handle_client(
    mut client: TcpStream,
    state: Arc<ProxySharedState>,
) -> std::io::Result<()> {
    let _ = client.set_nodelay(true);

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

    if method.eq_ignore_ascii_case("CONNECT") {
        handle_connect(client, target, leftover, state).await
    } else {
        let header_lines: Vec<&str> = lines.filter(|l| !l.is_empty()).collect();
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

async fn handle_connect(
    mut client: TcpStream,
    target: &str,
    leftover: Vec<u8>,
    state: Arc<ProxySharedState>,
) -> std::io::Result<()> {
    let (host, port) = match parse_connect_target(target) {
        Ok(parsed) => parsed,
        Err(_) => {
            write_http_error(&mut client, 400, "Bad Request", "Invalid CONNECT target").await?;
            return Ok(());
        }
    };

    let mode = state.current_mode();
    let cfg = state.current_config();

    match mode {
        TunnelMode::Off => {
            let mut upstream = match connect_direct(&host, port).await {
                Ok(s) => s,
                Err(_) => {
                    write_http_error(&mut client, 502, "Bad Gateway", "Upstream connect failed")
                        .await?;
                    return Ok(());
                }
            };
            client
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await?;
            if !leftover.is_empty() {
                upstream.write_all(&leftover).await?;
                state
                    .bytes_proxied
                    .fetch_add(leftover.len() as u64, Ordering::Relaxed);
            }
            relay_bidirectional(&mut client, &mut upstream, &state.bytes_proxied).await
        }
        TunnelMode::FastDpi => {
            let ips = match state.doh.resolve_host(&host).await {
                Ok(ips) => ips,
                Err(_) => {
                    write_http_error(&mut client, 502, "Bad Gateway", "DoH resolution failed")
                        .await?;
                    return Ok(());
                }
            };
            let mut upstream = match connect_ips(&ips, port).await {
                Ok(s) => s,
                Err(_) => {
                    write_http_error(&mut client, 502, "Bad Gateway", "Upstream connect failed")
                        .await?;
                    return Ok(());
                }
            };
            let _ = upstream.set_nodelay(true);

            client
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await?;

            // Capture the initial TLS ClientHello flight so SNI record splitting applies.
            let initial_buf = if !leftover.is_empty() {
                leftover
            } else {
                let mut first = vec![0u8; 4096];
                match tokio::time::timeout(HANDSHAKE_TIMEOUT, client.read(&mut first)).await {
                    Ok(Ok(0)) => return Ok(()),
                    Ok(Ok(n)) => {
                        first.truncate(n);
                        first
                    }
                    Ok(Err(e)) => return Err(e),
                    Err(_) => return Ok(()),
                }
            };

            write_initial_flight(
                &mut upstream,
                &initial_buf,
                cfg.dpi_split_sni,
                cfg.dpi_chunk_size,
            )
            .await?;
            state
                .bytes_proxied
                .fetch_add(initial_buf.len() as u64, Ordering::Relaxed);

            relay_bidirectional(&mut client, &mut upstream, &state.bytes_proxied).await
        }
        TunnelMode::Tor => {
            // Fail-closed: NEVER resolve locally or fall back to direct/FastDpi.
            let mut tor_stream = match state.tor.connect(&host, port, cfg.block_lan_in_tor).await {
                Ok(s) => s,
                Err(TorConnectError::BlockedTarget(_)) => {
                    write_http_error(
                        &mut client,
                        403,
                        "Forbidden",
                        "Target blocked by Tor LAN/SSRF protection",
                    )
                    .await?;
                    return Ok(());
                }
                Err(TorConnectError::NotReady(_)) | Err(TorConnectError::ConnectFailed(_)) => {
                    write_http_error(
                        &mut client,
                        503,
                        "Service Unavailable",
                        "Tor is unavailable or still bootstrapping (fail-closed)",
                    )
                    .await?;
                    return Ok(());
                }
            };

            client
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await?;
            if !leftover.is_empty() {
                tor_stream.write_all(&leftover).await?;
                tor_stream.flush().await?;
                state
                    .bytes_proxied
                    .fetch_add(leftover.len() as u64, Ordering::Relaxed);
            }
            relay_bidirectional(&mut client, &mut tor_stream, &state.bytes_proxied).await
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

    let mut outgoing_req = format!("{method} {} {version}\r\n", parsed.origin_form);
    let mut has_host = false;
    for line in header_lines {
        if let Some((name, _)) = line.split_once(':') {
            let name_lc = name.trim().to_ascii_lowercase();
            if name_lc == "proxy-connection"
                || name_lc == "proxy-authorization"
                || name_lc == "proxy-authenticate"
            {
                continue;
            }
            if name_lc == "host" {
                has_host = true;
            }
        }
        outgoing_req.push_str(line);
        outgoing_req.push_str("\r\n");
    }
    if !has_host {
        if parsed.port == 80 {
            outgoing_req.push_str(&format!("Host: {}\r\n", parsed.host));
        } else {
            outgoing_req.push_str(&format!("Host: {}:{}\r\n", parsed.host, parsed.port));
        }
    }
    outgoing_req.push_str("\r\n");

    let mode = state.current_mode();
    let cfg = state.current_config();

    match mode {
        TunnelMode::Off => {
            let mut upstream = match connect_direct(&parsed.host, parsed.port).await {
                Ok(s) => s,
                Err(_) => {
                    write_http_error(&mut client, 502, "Bad Gateway", "Upstream connect failed")
                        .await?;
                    return Ok(());
                }
            };
            upstream.write_all(outgoing_req.as_bytes()).await?;
            if !leftover.is_empty() {
                upstream.write_all(&leftover).await?;
            }
            state.bytes_proxied.fetch_add(
                (outgoing_req.len() + leftover.len()) as u64,
                Ordering::Relaxed,
            );
            relay_bidirectional(&mut client, &mut upstream, &state.bytes_proxied).await
        }
        TunnelMode::FastDpi => {
            let ips = match state.doh.resolve_host(&parsed.host).await {
                Ok(ips) => ips,
                Err(_) => {
                    write_http_error(&mut client, 502, "Bad Gateway", "DoH resolution failed")
                        .await?;
                    return Ok(());
                }
            };
            let mut upstream = match connect_ips(&ips, parsed.port).await {
                Ok(s) => s,
                Err(_) => {
                    write_http_error(&mut client, 502, "Bad Gateway", "Upstream connect failed")
                        .await?;
                    return Ok(());
                }
            };
            upstream.write_all(outgoing_req.as_bytes()).await?;
            if !leftover.is_empty() {
                upstream.write_all(&leftover).await?;
            }
            state.bytes_proxied.fetch_add(
                (outgoing_req.len() + leftover.len()) as u64,
                Ordering::Relaxed,
            );
            relay_bidirectional(&mut client, &mut upstream, &state.bytes_proxied).await
        }
        TunnelMode::Tor => {
            let mut tor_stream =
                match state
                    .tor
                    .connect(&parsed.host, parsed.port, cfg.block_lan_in_tor)
                    .await
                {
                    Ok(s) => s,
                    Err(TorConnectError::BlockedTarget(_)) => {
                        write_http_error(
                            &mut client,
                            403,
                            "Forbidden",
                            "Target blocked by Tor LAN/SSRF protection",
                        )
                        .await?;
                        return Ok(());
                    }
                    Err(TorConnectError::NotReady(_)) | Err(TorConnectError::ConnectFailed(_)) => {
                        write_http_error(
                            &mut client,
                            503,
                            "Service Unavailable",
                            "Tor is unavailable or still bootstrapping (fail-closed)",
                        )
                        .await?;
                        return Ok(());
                    }
                };
            tor_stream.write_all(outgoing_req.as_bytes()).await?;
            if !leftover.is_empty() {
                tor_stream.write_all(&leftover).await?;
            }
            tor_stream.flush().await?;
            state.bytes_proxied.fetch_add(
                (outgoing_req.len() + leftover.len()) as u64,
                Ordering::Relaxed,
            );
            relay_bidirectional(&mut client, &mut tor_stream, &state.bytes_proxied).await
        }
    }
}

async fn connect_direct(host: &str, port: u16) -> std::io::Result<TcpStream> {
    let stream = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host, port)))
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "connect timeout"))??;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

async fn connect_ips(ips: &[IpAddr], port: u16) -> std::io::Result<TcpStream> {
    let mut last_err = std::io::Error::new(std::io::ErrorKind::AddrNotAvailable, "no IPs resolved");
    for ip in ips {
        let addr = SocketAddr::new(*ip, port);
        match tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(addr)).await {
            Ok(Ok(stream)) => {
                let _ = stream.set_nodelay(true);
                return Ok(stream);
            }
            Ok(Err(e)) => last_err = e,
            Err(_) => {
                last_err =
                    std::io::Error::new(std::io::ErrorKind::TimedOut, "upstream connect timeout");
            }
        }
    }
    Err(last_err)
}

async fn relay_bidirectional<A, B>(
    client: &mut A,
    upstream: &mut B,
    bytes_counter: &AtomicU64,
) -> std::io::Result<()>
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    match tokio::io::copy_bidirectional(client, upstream).await {
        Ok((to_upstream, to_client)) => {
            bytes_counter.fetch_add(to_upstream + to_client, Ordering::Relaxed);
            Ok(())
        }
        Err(e) => {
            // Connection reset / broken pipe at stream teardown is normal for proxied sockets
            if matches!(
                e.kind(),
                std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::ConnectionAborted
                    | std::io::ErrorKind::BrokenPipe
                    | std::io::ErrorKind::UnexpectedEof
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
    stream.write_all(resp.as_bytes()).await?;
    stream.flush().await
}
