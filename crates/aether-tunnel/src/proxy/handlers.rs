use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::watch;

use crate::dpi::{read_tls_client_hello, write_initial_flight, write_initial_http_request};
use crate::security::{
    is_cloud_metadata_target, is_lan_or_local_host, is_self_loop_target_ports,
    parse_connect_target, parse_http_proxy_target,
};
use crate::upstream::{
    connect_via_upstream_ports_with_policy_typed, parse_upstream_proxy_url, UpstreamConnectError,
};
use crate::{TunnelMode, TunnelRuntimeConfig};

use super::connect::{connect_direct, connect_doh_or_direct, ConnectError, TunnelConnectErr};
use super::http::{
    build_forwarded_http_request, extract_first_party_header, has_strict_no_lan_header,
    validate_forwarded_headers,
};
use super::relay::relay_until_mode_change;
use super::{connect_upstream_for_mode, write_http_error, ProxySharedState, HANDSHAKE_TIMEOUT};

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

pub(super) async fn write_with_handshake_timeout<W: AsyncWrite + Unpin>(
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

#[cfg(feature = "tor")]
pub(super) type TorStream = arti_client::DataStream;
#[cfg(not(feature = "tor"))]
pub(super) type TorStream = crate::tor::DataStream;

pub(super) enum ModeUpstreamStream {
    Tcp(TcpStream),
    Tor(Box<TorStream>),
    Proxy(Box<crate::upstream::UpstreamStream>),
}

impl AsyncRead for ModeUpstreamStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match &mut *self {
            Self::Tcp(s) => Pin::new(s).poll_read(cx, buf),
            Self::Tor(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
            Self::Proxy(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for ModeUpstreamStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match &mut *self {
            Self::Tcp(s) => Pin::new(s).poll_write(cx, buf),
            Self::Tor(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
            Self::Proxy(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match &mut *self {
            Self::Tcp(s) => Pin::new(s).poll_flush(cx),
            Self::Tor(s) => Pin::new(s.as_mut()).poll_flush(cx),
            Self::Proxy(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match &mut *self {
            Self::Tcp(s) => Pin::new(s).poll_shutdown(cx),
            Self::Tor(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
            Self::Proxy(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}

pub(super) struct ConnectedUpstream {
    pub(super) stream: ModeUpstreamStream,
    pub(super) mode: TunnelMode,
    pub(super) cfg: TunnelRuntimeConfig,
    pub(super) mode_rx: watch::Receiver<u64>,
    pub(super) initial_mode_epoch: u64,
    pub(super) circuit_watch: Option<(watch::Receiver<u64>, u64)>,
    pub(super) flush_initial_write: bool,
    pub(super) flush_upstream_per_chunk: bool,
}

async fn validate_proxy_target_policy(
    client: &mut TcpStream,
    state: &ProxySharedState,
    host: &str,
    port: u16,
    strict_no_lan: bool,
) -> std::io::Result<Option<Vec<u16>>> {
    if is_cloud_metadata_target(host) || (strict_no_lan && is_lan_or_local_host(host)) {
        state.blocked_leaks.fetch_add(1, Ordering::Relaxed);
        write_http_error(client, 403, "Forbidden", "Cloud metadata target blocked").await?;
        return Ok(None);
    }
    let local_ports = state.bound_proxy_ports_snapshot();
    if is_self_loop_target_ports(host, port, &local_ports) {
        write_http_error(
            client,
            403,
            "Forbidden",
            "Self-referential proxy loop blocked",
        )
        .await?;
        return Ok(None);
    }
    Ok(Some(local_ports))
}

pub(super) async fn connect_off_upstream(
    client: &mut TcpStream,
    state: &ProxySharedState,
    host: &str,
    port: u16,
    local_ports: &[u16],
    strict_no_lan: bool,
) -> std::io::Result<Option<ModeUpstreamStream>> {
    let upstream = match connect_direct(host, port, local_ports, strict_no_lan).await {
        Ok(s) => s,
        Err(e) => {
            write_connect_error(client, state, e).await?;
            return Ok(None);
        }
    };
    Ok(Some(ModeUpstreamStream::Tcp(upstream)))
}

pub(super) struct DohUpstreamTarget<'a> {
    pub(super) host: &'a str,
    pub(super) port: u16,
    pub(super) local_ports: &'a [u16],
    pub(super) use_doh_if_public: bool,
    pub(super) strict_no_lan: bool,
    pub(super) set_nodelay: bool,
}

pub(super) async fn connect_doh_upstream(
    client: &mut TcpStream,
    state: &ProxySharedState,
    target: DohUpstreamTarget<'_>,
) -> std::io::Result<Option<ModeUpstreamStream>> {
    let upstream = match connect_doh_or_direct(
        target.host,
        target.port,
        target.local_ports,
        &state.doh,
        target.use_doh_if_public,
        target.strict_no_lan,
    )
    .await
    {
        Ok(s) => s,
        Err(e) => {
            write_tunnel_connect_error(client, state, e).await?;
            return Ok(None);
        }
    };
    if target.set_nodelay {
        let _ = upstream.set_nodelay(true);
    }
    Ok(Some(ModeUpstreamStream::Tcp(upstream)))
}

pub(super) async fn connect_proxy_upstream(
    client: &mut TcpStream,
    state: &ProxySharedState,
    cfg: &TunnelRuntimeConfig,
    host: &str,
    port: u16,
    strict_no_lan: bool,
) -> std::io::Result<Option<ModeUpstreamStream>> {
    let Ok(upstream_cfg) = parse_upstream_proxy_url(&cfg.custom_proxy_url) else {
        write_http_error(
            client,
            503,
            "Service Unavailable",
            "Custom upstream proxy URL is not configured (fail-closed)",
        )
        .await?;
        return Ok(None);
    };
    if is_cloud_metadata_target(&upstream_cfg.host)
        || (strict_no_lan && is_lan_or_local_host(&upstream_cfg.host))
    {
        state.blocked_leaks.fetch_add(1, Ordering::Relaxed);
        write_http_error(
            client,
            403,
            "Forbidden",
            "Upstream proxy cannot target cloud metadata",
        )
        .await?;
        return Ok(None);
    }
    let latest_local_ports = state.bound_proxy_ports_snapshot();
    let upstream = match connect_via_upstream_ports_with_policy_typed(
        &upstream_cfg,
        host,
        port,
        &state.doh,
        &latest_local_ports,
        strict_no_lan,
    )
    .await
    {
        Ok(s) => s,
        Err(UpstreamConnectError::BlockedByNoLan(_)) => {
            state.blocked_leaks.fetch_add(1, Ordering::Relaxed);
            write_http_error(
                client,
                403,
                "Forbidden",
                "Upstream proxy blocked by strict no-LAN policy",
            )
            .await?;
            return Ok(None);
        }
        Err(UpstreamConnectError::Other(_)) => {
            write_http_error(
                client,
                502,
                "Bad Gateway",
                "Upstream proxy connection failed",
            )
            .await?;
            return Ok(None);
        }
    };
    Ok(Some(ModeUpstreamStream::Proxy(Box::new(upstream))))
}

pub(super) async fn handle_connect(
    mut client: TcpStream,
    target: &str,
    leftover: Vec<u8>,
    state: Arc<ProxySharedState>,
    strict_no_lan: bool,
    first_party: Option<&str>,
    workspace_id: Option<&str>,
) -> std::io::Result<()> {
    let (host, port) = match parse_connect_target(target) {
        Ok(parsed) => parsed,
        Err(_) => {
            write_http_error(&mut client, 400, "Bad Request", "Invalid CONNECT target").await?;
            return Ok(());
        }
    };
    let Some(local_ports) =
        validate_proxy_target_policy(&mut client, &state, &host, port, strict_no_lan).await?
    else {
        return Ok(());
    };
    let Some(mut conn) = connect_upstream_for_mode(
        &mut client,
        &state,
        &host,
        port,
        &local_ports,
        strict_no_lan,
        first_party,
        workspace_id,
    )
    .await?
    else {
        return Ok(());
    };

    write_with_handshake_timeout(
        &mut client,
        b"HTTP/1.1 200 Connection Established\r\n\r\n",
        false,
    )
    .await?;

    if conn.mode == TunnelMode::FastDpi && conn.cfg.dpi_split_sni {
        // Capture the full initial TLS ClientHello record (up to 16 KiB + 5) so SNI record splitting applies.
        // If idle preconnect times out with an empty buffer, fall through directly to relay.
        let initial_buf = read_tls_client_hello(&mut client, leftover, HANDSHAKE_TIMEOUT).await?;
        if !initial_buf.is_empty() {
            tokio::time::timeout(
                HANDSHAKE_TIMEOUT,
                write_initial_flight(
                    &mut conn.stream,
                    &initial_buf,
                    conn.cfg.dpi_split_sni,
                    conn.cfg.dpi_chunk_size,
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
        write_with_handshake_timeout(&mut conn.stream, &leftover, conn.flush_initial_write).await?;
        state
            .bytes_proxied
            .fetch_add(leftover.len() as u64, Ordering::Relaxed);
    }

    let circuit_watch = conn.circuit_watch.as_mut().map(|(rx, epoch)| (rx, *epoch));
    relay_until_mode_change(
        &mut client,
        &mut conn.stream,
        &state.bytes_proxied,
        &mut conn.mode_rx,
        conn.initial_mode_epoch,
        circuit_watch,
        conn.flush_upstream_per_chunk,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn handle_plain_http(
    mut client: TcpStream,
    method: &str,
    target: &str,
    version: &str,
    header_lines: &[&str],
    leftover: Vec<u8>,
    state: Arc<ProxySharedState>,
    workspace_id: Option<&str>,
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
    let Some(local_ports) = validate_proxy_target_policy(
        &mut client,
        &state,
        &parsed.host,
        parsed.port,
        strict_no_lan,
    )
    .await?
    else {
        return Ok(());
    };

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

    let Some(mut conn) = connect_upstream_for_mode(
        &mut client,
        &state,
        &parsed.host,
        parsed.port,
        &local_ports,
        strict_no_lan,
        first_party.as_deref(),
        workspace_id,
    )
    .await?
    else {
        return Ok(());
    };

    if conn.mode == TunnelMode::FastDpi {
        tokio::time::timeout(
            HANDSHAKE_TIMEOUT,
            write_initial_http_request(
                &mut conn.stream,
                outgoing_req.as_bytes(),
                conn.cfg.dpi_split_sni,
                conn.cfg.dpi_chunk_size,
            ),
        )
        .await
        .map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "proxy handshake write timeout",
            )
        })??;
    } else {
        write_with_handshake_timeout(
            &mut conn.stream,
            outgoing_req.as_bytes(),
            conn.flush_initial_write && leftover.is_empty(),
        )
        .await?;
    }
    if !leftover.is_empty() {
        write_with_handshake_timeout(&mut conn.stream, &leftover, conn.flush_initial_write).await?;
    }
    state.bytes_proxied.fetch_add(
        (outgoing_req.len() + leftover.len()) as u64,
        Ordering::Relaxed,
    );

    let circuit_watch = conn.circuit_watch.as_mut().map(|(rx, epoch)| (rx, *epoch));
    relay_until_mode_change(
        &mut client,
        &mut conn.stream,
        &state.bytes_proxied,
        &mut conn.mode_rx,
        conn.initial_mode_epoch,
        circuit_watch,
        conn.flush_upstream_per_chunk,
    )
    .await
}
