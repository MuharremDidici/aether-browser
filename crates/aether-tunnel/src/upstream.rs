use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;
use zeroize::Zeroize;

use rustls::pki_types::ServerName;
use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf,
};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

use crate::doh::{build_strict_tls_connector, DohResolver};
use crate::proxy::connect_ips_happy_eyeballs_ports_with_policy;
use crate::security::{
    check_resolved_socket_addr_ports, is_lan_or_local_host, is_self_loop_target_ports,
    is_valid_hostname,
};
use aether_core::net::is_ssrf_blocked_ip;

const UPSTREAM_IO_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_CONNECT_REPLY_BYTES: usize = 8 * 1024;
const MAX_PROXY_URL_LEN: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpstreamProxyScheme {
    Socks5,
    Http,
    Https,
}

#[derive(Clone, PartialEq, Eq)]
pub struct UpstreamProxyConfig {
    pub scheme: UpstreamProxyScheme,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
}

impl fmt::Debug for UpstreamProxyConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UpstreamProxyConfig")
            .field("scheme", &self.scheme)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username.as_ref().map(|_| "<redacted>"))
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

fn zeroize_bytes(bytes: &mut [u8]) {
    bytes.zeroize();
}

fn zeroize_string(s: &mut String) {
    s.zeroize();
}

impl Drop for UpstreamProxyConfig {
    fn drop(&mut self) {
        if let Some(ref mut user) = self.username {
            zeroize_string(user);
        }
        if let Some(ref mut pass) = self.password {
            zeroize_string(pass);
        }
    }
}

impl UpstreamProxyConfig {
    /// Formats `scheme://host:port` without exposing embedded credentials.
    pub fn redacted_display(&self) -> String {
        let scheme = match self.scheme {
            UpstreamProxyScheme::Socks5 => "socks5",
            UpstreamProxyScheme::Http => "http",
            UpstreamProxyScheme::Https => "https",
        };
        let host_fmt = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        format!("{scheme}://{host_fmt}:{}", self.port)
    }

    /// Returns `true` when pointing at Aether's own local switchboard port to prevent recursion.
    pub fn is_self_loop(&self, local_proxy_port: u16) -> bool {
        is_self_loop_target_ports(&self.host, self.port, &[local_proxy_port])
    }

    /// Returns `true` when pointing at any of Aether's bound local switchboard ports.
    pub fn is_self_loop_ports(&self, local_proxy_ports: &[u16]) -> bool {
        is_self_loop_target_ports(&self.host, self.port, local_proxy_ports)
    }
}

/// Validates and parses an upstream proxy URL (`socks5://`, `socks5h://`, `http://`, or `https://`).
pub fn parse_upstream_proxy_url(raw: &str) -> Result<UpstreamProxyConfig, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Custom proxy URL is empty".into());
    }
    if trimmed.len() > MAX_PROXY_URL_LEN {
        return Err("Custom proxy URL exceeds maximum length".into());
    }
    if trimmed
        .chars()
        .any(|c| c == '\r' || c == '\n' || c == '\0' || c.is_control() || c.is_whitespace())
    {
        return Err("Custom proxy URL contains disallowed characters".into());
    }

    let parsed = url::Url::parse(trimmed).map_err(|_| "Malformed proxy URL".to_string())?;
    let scheme = match parsed.scheme().to_ascii_lowercase().as_str() {
        "socks5" | "socks5h" => UpstreamProxyScheme::Socks5,
        "http" => UpstreamProxyScheme::Http,
        "https" => UpstreamProxyScheme::Https,
        _ => {
            return Err(
                "Unsupported proxy scheme; use socks5://, socks5h://, http://, or https://".into(),
            )
        }
    };

    let raw_host = parsed
        .host_str()
        .ok_or_else(|| "Proxy URL must include a host".to_string())?;
    let host = raw_host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    if host.is_empty() {
        return Err("Proxy URL must include a host".into());
    }
    if host.parse::<IpAddr>().is_err() && !is_valid_hostname(&host) {
        return Err("Proxy URL contains an invalid host".into());
    }

    let port = match parsed.port() {
        Some(0) => return Err("Proxy port 0 is not allowed".into()),
        Some(p) => p,
        None => match scheme {
            UpstreamProxyScheme::Socks5 => 1080,
            UpstreamProxyScheme::Http => 8080,
            UpstreamProxyScheme::Https => 443,
        },
    };

    let username = if parsed.username().is_empty() {
        None
    } else {
        Some(percent_decode(parsed.username()))
    };
    let password = parsed.password().map(percent_decode);

    if scheme == UpstreamProxyScheme::Socks5 {
        if let Some(ref u) = username {
            if u.len() > 255 {
                return Err("SOCKS5 username exceeds 255 bytes".into());
            }
        }
        if let Some(ref p) = password {
            if p.len() > 255 {
                return Err("SOCKS5 password exceeds 255 bytes".into());
            }
        }
    }

    Ok(UpstreamProxyConfig {
        scheme,
        host,
        port,
        username,
        password,
    })
}

/// Returns trimmed proxy URL if valid, or empty string if invalid.
pub fn sanitize_upstream_proxy_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if parse_upstream_proxy_url(trimmed).is_ok() {
        trimmed.to_string()
    } else {
        String::new()
    }
}

enum UpstreamTransport {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

pub struct UpstreamStream {
    inner: UpstreamTransport,
    buffered: Vec<u8>,
    buffered_pos: usize,
}

impl UpstreamStream {
    fn plain(stream: TcpStream) -> Self {
        Self {
            inner: UpstreamTransport::Plain(stream),
            buffered: Vec::new(),
            buffered_pos: 0,
        }
    }

    fn tls(stream: TlsStream<TcpStream>) -> Self {
        Self {
            inner: UpstreamTransport::Tls(Box::new(stream)),
            buffered: Vec::new(),
            buffered_pos: 0,
        }
    }
}

impl AsyncRead for UpstreamStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if self.buffered_pos < self.buffered.len() {
            let avail = &self.buffered[self.buffered_pos..];
            let take = avail.len().min(buf.remaining());
            buf.put_slice(&avail[..take]);
            self.buffered_pos += take;
            if self.buffered_pos >= self.buffered.len() {
                self.buffered.clear();
                self.buffered.shrink_to_fit();
                self.buffered_pos = 0;
            }
            return Poll::Ready(Ok(()));
        }
        match &mut self.inner {
            UpstreamTransport::Plain(s) => Pin::new(s).poll_read(cx, buf),
            UpstreamTransport::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for UpstreamStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match &mut self.inner {
            UpstreamTransport::Plain(s) => Pin::new(s).poll_write(cx, buf),
            UpstreamTransport::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match &mut self.inner {
            UpstreamTransport::Plain(s) => Pin::new(s).poll_flush(cx),
            UpstreamTransport::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match &mut self.inner {
            UpstreamTransport::Plain(s) => Pin::new(s).poll_shutdown(cx),
            UpstreamTransport::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}

/// Opens a tunneled connection to `(target_host, target_port)` via the configured SOCKS5 or HTTP/HTTPS proxy.
/// Target hostnames are passed directly to the upstream proxy for remote DNS resolution.
pub async fn connect_via_upstream(
    cfg: &UpstreamProxyConfig,
    target_host: &str,
    target_port: u16,
    doh: &DohResolver,
    local_proxy_port: u16,
) -> Result<UpstreamStream, String> {
    connect_via_upstream_ports(cfg, target_host, target_port, doh, &[local_proxy_port]).await
}

pub async fn connect_via_upstream_ports(
    cfg: &UpstreamProxyConfig,
    target_host: &str,
    target_port: u16,
    doh: &DohResolver,
    local_proxy_ports: &[u16],
) -> Result<UpstreamStream, String> {
    connect_via_upstream_ports_with_policy(
        cfg,
        target_host,
        target_port,
        doh,
        local_proxy_ports,
        false,
    )
    .await
}

/// Typed error returned by upstream proxy connection attempts so callers can handle
/// strict no-LAN policy blocks without fragile string matching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpstreamConnectError {
    /// Upstream proxy host or resolved IP was blocked by strict no-LAN SSRF policy.
    BlockedByNoLan(String),
    /// Any other upstream validation, DNS/DoH, TCP, TLS, or SOCKS5/HTTP CONNECT failure.
    Other(String),
}

impl fmt::Display for UpstreamConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BlockedByNoLan(msg) | Self::Other(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for UpstreamConnectError {}

pub async fn connect_via_upstream_ports_with_policy(
    cfg: &UpstreamProxyConfig,
    target_host: &str,
    target_port: u16,
    doh: &DohResolver,
    local_proxy_ports: &[u16],
    block_private: bool,
) -> Result<UpstreamStream, String> {
    connect_via_upstream_ports_with_policy_typed(
        cfg,
        target_host,
        target_port,
        doh,
        local_proxy_ports,
        block_private,
    )
    .await
    .map_err(|e| e.to_string())
}

pub async fn connect_via_upstream_ports_with_policy_typed(
    cfg: &UpstreamProxyConfig,
    target_host: &str,
    target_port: u16,
    doh: &DohResolver,
    local_proxy_ports: &[u16],
    block_private: bool,
) -> Result<UpstreamStream, UpstreamConnectError> {
    if cfg.is_self_loop_ports(local_proxy_ports) {
        return Err(UpstreamConnectError::Other(
            "Upstream proxy cannot point to Aether's local proxy port".into(),
        ));
    }

    let clean_target = target_host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']');
    if clean_target.is_empty()
        || target_port == 0
        || clean_target
            .chars()
            .any(|c| c == '\r' || c == '\n' || c == '\0' || c.is_control() || c.is_whitespace())
    {
        return Err(UpstreamConnectError::Other("Invalid tunnel target".into()));
    }
    if crate::security::is_onion_host(clean_target) {
        return Err(UpstreamConnectError::Other(
            "Onion (.onion) targets must be routed over Tor, not an upstream proxy".into(),
        ));
    }
    if clean_target.parse::<IpAddr>().is_err() && !is_valid_hostname(clean_target) {
        return Err(UpstreamConnectError::Other(
            "Invalid tunnel target hostname".into(),
        ));
    }

    let tcp = connect_proxy_tcp(cfg, doh, local_proxy_ports, block_private).await?;
    let mut stream = match cfg.scheme {
        UpstreamProxyScheme::Https => {
            let connector = build_strict_tls_connector();
            let server_name = ServerName::try_from(cfg.host.clone()).map_err(|_| {
                UpstreamConnectError::Other("Invalid TLS server name for HTTPS proxy".to_string())
            })?;
            let tls =
                tokio::time::timeout(UPSTREAM_IO_TIMEOUT, connector.connect(server_name, tcp))
                    .await
                    .map_err(|_| {
                        UpstreamConnectError::Other("HTTPS proxy TLS handshake timeout".to_string())
                    })?
                    .map_err(|e| {
                        UpstreamConnectError::Other(format!(
                            "HTTPS proxy TLS handshake failed: {e}"
                        ))
                    })?;
            UpstreamStream::tls(tls)
        }
        UpstreamProxyScheme::Socks5 | UpstreamProxyScheme::Http => UpstreamStream::plain(tcp),
    };

    tokio::time::timeout(UPSTREAM_IO_TIMEOUT, async {
        match cfg.scheme {
            UpstreamProxyScheme::Socks5 => {
                socks5_handshake(&mut stream, cfg, clean_target, target_port).await
            }
            UpstreamProxyScheme::Http | UpstreamProxyScheme::Https => {
                http_connect_handshake(&mut stream, cfg, clean_target, target_port).await
            }
        }
    })
    .await
    .map_err(|_| UpstreamConnectError::Other("Upstream proxy handshake timeout".to_string()))?
    .map_err(UpstreamConnectError::Other)?;

    Ok(stream)
}

async fn connect_proxy_tcp(
    cfg: &UpstreamProxyConfig,
    doh: &DohResolver,
    local_proxy_ports: &[u16],
    block_private: bool,
) -> Result<TcpStream, UpstreamConnectError> {
    if let Ok(ip) = cfg.host.parse::<IpAddr>() {
        let addr = SocketAddr::new(ip, cfg.port);
        check_resolved_socket_addr_ports(addr, local_proxy_ports).map_err(|e| {
            UpstreamConnectError::Other(format!("Upstream proxy target blocked: {e}"))
        })?;
        if block_private && is_ssrf_blocked_ip(ip) {
            return Err(UpstreamConnectError::BlockedByNoLan(format!(
                "Upstream proxy target blocked: private/local IP {ip} blocked by strict no-LAN policy"
            )));
        }
        let stream = tokio::time::timeout(UPSTREAM_IO_TIMEOUT, TcpStream::connect(addr))
            .await
            .map_err(|_| UpstreamConnectError::Other("Upstream proxy connect timeout".to_string()))?
            .map_err(|e| {
                UpstreamConnectError::Other(format!("Upstream proxy connect failed: {e}"))
            })?;
        let _ = stream.set_nodelay(true);
        return Ok(stream);
    }

    if !is_lan_or_local_host(&cfg.host) {
        let ips: Vec<IpAddr> = if doh.is_enabled() {
            doh.resolve_host(&cfg.host).await.map_err(|e| {
                UpstreamConnectError::Other(format!(
                    "DoH resolution failed for upstream proxy: {e}"
                ))
            })?
        } else {
            tokio::time::timeout(
                UPSTREAM_IO_TIMEOUT,
                tokio::net::lookup_host((cfg.host.as_str(), cfg.port)),
            )
            .await
            .map_err(|_| {
                UpstreamConnectError::Other("Upstream proxy DNS lookup timeout".to_string())
            })?
            .map_err(|e| {
                UpstreamConnectError::Other(format!("Upstream proxy DNS lookup failed: {e}"))
            })?
            .map(|a| a.ip())
            .collect()
        };
        if ips.is_empty() {
            return Err(UpstreamConnectError::Other(
                "Resolution returned no IPs for upstream proxy".into(),
            ));
        }
        if block_private {
            for &ip in &ips {
                check_resolved_socket_addr_ports(SocketAddr::new(ip, cfg.port), local_proxy_ports)
                    .map_err(|e| {
                        UpstreamConnectError::Other(format!("Upstream proxy target blocked: {e}"))
                    })?;
                if is_ssrf_blocked_ip(ip) {
                    return Err(UpstreamConnectError::BlockedByNoLan(format!(
                        "Upstream proxy target blocked: private/local IP {ip} blocked by strict no-LAN policy"
                    )));
                }
            }
        }
        let stream = connect_ips_happy_eyeballs_ports_with_policy(
            &ips,
            cfg.port,
            local_proxy_ports,
            block_private,
        )
        .await
        .map_err(|e| UpstreamConnectError::Other(format!("Upstream proxy connect failed: {e}")))?;
        let _ = stream.set_nodelay(true);
        return Ok(stream);
    }

    if block_private {
        return Err(UpstreamConnectError::BlockedByNoLan(format!(
            "Upstream proxy target blocked: private/local host {} blocked by strict no-LAN policy",
            cfg.host
        )));
    }

    let addrs: Vec<SocketAddr> = tokio::time::timeout(
        UPSTREAM_IO_TIMEOUT,
        tokio::net::lookup_host((cfg.host.as_str(), cfg.port)),
    )
    .await
    .map_err(|_| UpstreamConnectError::Other("Upstream proxy DNS lookup timeout".to_string()))?
    .map_err(|e| UpstreamConnectError::Other(format!("Upstream proxy DNS lookup failed: {e}")))?
    .collect();
    if addrs.is_empty() {
        return Err(UpstreamConnectError::Other(
            "Upstream proxy DNS lookup returned no addresses".into(),
        ));
    }
    let mut last_err = UpstreamConnectError::Other(String::from("Upstream proxy connect failed"));
    for addr in addrs {
        check_resolved_socket_addr_ports(addr, local_proxy_ports).map_err(|e| {
            UpstreamConnectError::Other(format!("Upstream proxy target blocked: {e}"))
        })?;
        match tokio::time::timeout(UPSTREAM_IO_TIMEOUT, TcpStream::connect(addr)).await {
            Ok(Ok(stream)) => {
                let _ = stream.set_nodelay(true);
                return Ok(stream);
            }
            Ok(Err(e)) => {
                last_err =
                    UpstreamConnectError::Other(format!("Upstream proxy connect failed: {e}"));
            }
            Err(_) => {
                last_err = UpstreamConnectError::Other("Upstream proxy connect timeout".to_string())
            }
        }
    }
    Err(last_err)
}

async fn socks5_handshake(
    stream: &mut UpstreamStream,
    cfg: &UpstreamProxyConfig,
    target_host: &str,
    target_port: u16,
) -> Result<(), String> {
    let has_auth = cfg.username.is_some() || cfg.password.is_some();
    if has_auth {
        stream
            .write_all(&[0x05, 0x02, 0x00, 0x02])
            .await
            .map_err(|e| format!("SOCKS5 greeting write failed: {e}"))?;
    } else {
        stream
            .write_all(&[0x05, 0x01, 0x00])
            .await
            .map_err(|e| format!("SOCKS5 greeting write failed: {e}"))?;
    }
    stream
        .flush()
        .await
        .map_err(|e| format!("SOCKS5 greeting flush failed: {e}"))?;

    let mut method_reply = [0u8; 2];
    stream
        .read_exact(&mut method_reply)
        .await
        .map_err(|e| format!("SOCKS5 method reply failed: {e}"))?;
    if method_reply[0] != 0x05 {
        return Err("Upstream is not a SOCKS5 server".into());
    }
    match method_reply[1] {
        0x00 => {}
        0x02 => {
            if !has_auth {
                return Err(
                    "SOCKS5 proxy requested authentication when no credentials were configured"
                        .into(),
                );
            }
            let user = cfg.username.as_deref().unwrap_or("").as_bytes();
            let pass = cfg.password.as_deref().unwrap_or("").as_bytes();
            if user.len() > 255 || pass.len() > 255 {
                return Err("SOCKS5 credentials exceed 255-byte protocol limit".into());
            }
            let mut auth_buf = Vec::with_capacity(3 + user.len() + pass.len());
            auth_buf.push(0x01);
            auth_buf.push(user.len() as u8);
            auth_buf.extend_from_slice(user);
            auth_buf.push(pass.len() as u8);
            auth_buf.extend_from_slice(pass);
            let write_res = stream.write_all(&auth_buf).await;
            zeroize_bytes(&mut auth_buf);
            write_res.map_err(|e| format!("SOCKS5 auth write failed: {e}"))?;
            stream
                .flush()
                .await
                .map_err(|e| format!("SOCKS5 auth flush failed: {e}"))?;
            let mut auth_reply = [0u8; 2];
            stream
                .read_exact(&mut auth_reply)
                .await
                .map_err(|e| format!("SOCKS5 auth reply failed: {e}"))?;
            if auth_reply[0] != 0x01 || auth_reply[1] != 0x00 {
                return Err("SOCKS5 authentication rejected".into());
            }
        }
        0xff => return Err("SOCKS5 proxy rejected authentication methods".into()),
        _ => return Err("SOCKS5 proxy selected unsupported auth method".into()),
    }

    let mut req = Vec::with_capacity(target_host.len() + 10);
    req.extend_from_slice(&[0x05, 0x01, 0x00]);
    if let Ok(v4) = target_host.parse::<Ipv4Addr>() {
        req.push(0x01);
        req.extend_from_slice(&v4.octets());
    } else if let Ok(v6) = target_host.parse::<Ipv6Addr>() {
        req.push(0x04);
        req.extend_from_slice(&v6.octets());
    } else {
        let host_bytes = target_host.as_bytes();
        if host_bytes.len() > 255 {
            return Err("Target hostname exceeds SOCKS5 limit".into());
        }
        req.push(0x03);
        req.push(host_bytes.len() as u8);
        req.extend_from_slice(host_bytes);
    }
    req.extend_from_slice(&target_port.to_be_bytes());

    stream
        .write_all(&req)
        .await
        .map_err(|e| format!("SOCKS5 CONNECT write failed: {e}"))?;
    stream
        .flush()
        .await
        .map_err(|e| format!("SOCKS5 CONNECT flush failed: {e}"))?;

    let mut hdr = [0u8; 4];
    stream
        .read_exact(&mut hdr)
        .await
        .map_err(|e| format!("SOCKS5 CONNECT reply failed: {e}"))?;
    if hdr[0] != 0x05 {
        return Err("Invalid SOCKS5 reply version".into());
    }

    // Drain BND.ADDR + BND.PORT before surfacing non-zero error codes or returning the stream.
    let addr_len = match hdr[3] {
        0x01 => 4usize,
        0x04 => 16usize,
        0x03 => {
            let mut len_byte = [0u8; 1];
            stream
                .read_exact(&mut len_byte)
                .await
                .map_err(|e| format!("SOCKS5 bound domain len failed: {e}"))?;
            len_byte[0] as usize
        }
        _ => return Err("Invalid SOCKS5 bound address type".into()),
    };
    let mut discard = vec![0u8; addr_len + 2];
    stream
        .read_exact(&mut discard)
        .await
        .map_err(|e| format!("SOCKS5 bound address read failed: {e}"))?;

    if hdr[1] != 0x00 {
        return Err(format!("SOCKS5 CONNECT refused (code {})", hdr[1]));
    }
    Ok(())
}

async fn http_connect_handshake(
    stream: &mut UpstreamStream,
    cfg: &UpstreamProxyConfig,
    target_host: &str,
    target_port: u16,
) -> Result<(), String> {
    let authority = if target_host.contains(':') {
        format!("[{target_host}]:{target_port}")
    } else {
        format!("{target_host}:{target_port}")
    };

    let encoded_creds = if cfg.username.is_some() || cfg.password.is_some() {
        let user = cfg.username.as_deref().unwrap_or("");
        let pass = cfg.password.as_deref().unwrap_or("");
        let mut creds = String::with_capacity(user.len() + 1 + pass.len());
        creds.push_str(user);
        creds.push(':');
        creds.push_str(pass);
        let enc = encode_base64(creds.as_bytes());
        zeroize_string(&mut creds);
        Some(enc)
    } else {
        None
    };

    let auth_header_len = encoded_creds
        .as_ref()
        .map_or(0, |enc| "Proxy-Authorization: Basic ".len() + enc.len() + 2);
    let exact_len = "CONNECT ".len()
        + authority.len()
        + " HTTP/1.1\r\nHost: ".len()
        + authority.len()
        + "\r\nProxy-Connection: Keep-Alive\r\n".len()
        + auth_header_len
        + 2;

    let mut req = String::with_capacity(exact_len);
    req.push_str("CONNECT ");
    req.push_str(&authority);
    req.push_str(" HTTP/1.1\r\nHost: ");
    req.push_str(&authority);
    req.push_str("\r\nProxy-Connection: Keep-Alive\r\n");
    if let Some(mut encoded) = encoded_creds {
        req.push_str("Proxy-Authorization: Basic ");
        req.push_str(&encoded);
        req.push_str("\r\n");
        zeroize_string(&mut encoded);
    }
    req.push_str("\r\n");
    debug_assert_eq!(req.len(), exact_len);

    let write_res = stream.write_all(req.as_bytes()).await;
    zeroize_string(&mut req);
    write_res.map_err(|e| format!("HTTP proxy CONNECT write failed: {e}"))?;
    stream
        .flush()
        .await
        .map_err(|e| format!("HTTP proxy CONNECT flush failed: {e}"))?;

    // Buffered read via `BufReader`; any bytes already read past `\r\n\r\n` are preserved
    // in `stream.buffered` so tunneled TLS bytes are never dropped.
    let mut resp_head = Vec::with_capacity(256);
    let leftover = {
        let mut reader = BufReader::with_capacity(2048, &mut *stream);
        loop {
            let chunk = reader
                .fill_buf()
                .await
                .map_err(|e| format!("HTTP proxy CONNECT read failed: {e}"))?;
            if chunk.is_empty() {
                return Err("HTTP proxy closed connection before CONNECT response".into());
            }
            let prev_len = resp_head.len();
            let remaining_cap = MAX_CONNECT_REPLY_BYTES.saturating_sub(prev_len);
            if remaining_cap == 0 {
                return Err("HTTP proxy CONNECT header exceeded limit".into());
            }
            let take = chunk.len().min(remaining_cap);
            resp_head.extend_from_slice(&chunk[..take]);

            let search_start = prev_len.saturating_sub(3);
            if let Some(rel_end) = resp_head[search_start..]
                .windows(4)
                .position(|w| w == b"\r\n\r\n")
            {
                let header_total = search_start + rel_end + 4;
                let consumed_from_chunk = header_total - prev_len;
                resp_head.truncate(header_total);
                reader.consume(consumed_from_chunk);
                break reader.buffer().to_vec();
            }
            reader.consume(take);
            if resp_head.len() >= MAX_CONNECT_REPLY_BYTES {
                return Err("HTTP proxy CONNECT header exceeded limit".into());
            }
        }
    };
    if !leftover.is_empty() {
        stream.buffered = leftover;
        stream.buffered_pos = 0;
    }

    let head_str =
        std::str::from_utf8(&resp_head).map_err(|_| "Non-UTF8 HTTP proxy response".to_string())?;
    let status_line = head_str.lines().next().unwrap_or("");
    if !status_line.starts_with("HTTP/1.") {
        return Err("Malformed HTTP proxy CONNECT status line".into());
    }
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    if !(200..300).contains(&status_code) {
        return Err(format!("HTTP proxy rejected tunnel ({status_code})"));
    }

    Ok(())
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = zeroize::Zeroizing::new(Vec::with_capacity(bytes.len()));
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn encode_base64(input: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn parses_valid_and_rejects_malformed_proxy_urls() {
        let s5 = parse_upstream_proxy_url("  socks5h://alice%40mail:s%40cret@proxy.example:1088  ")
            .unwrap();
        assert_eq!(s5.scheme, UpstreamProxyScheme::Socks5);
        assert_eq!(s5.host, "proxy.example");
        assert_eq!(s5.port, 1088);
        assert_eq!(s5.username.as_deref(), Some("alice@mail"));
        assert_eq!(s5.password.as_deref(), Some("s@cret"));
        assert_eq!(s5.redacted_display(), "socks5://proxy.example:1088");
        assert!(!s5.redacted_display().contains("alice"));
        assert!(!s5.redacted_display().contains("s@cret"));

        let v6 = parse_upstream_proxy_url("https://[::1]:8443").unwrap();
        assert_eq!(v6.scheme, UpstreamProxyScheme::Https);
        assert_eq!(v6.host, "::1");
        assert_eq!(v6.port, 8443);
        assert_eq!(v6.redacted_display(), "https://[::1]:8443");
        assert!(v6.is_self_loop(8443));
        assert!(!v6.is_self_loop(47189));

        let def_http = parse_upstream_proxy_url("http://127.0.0.1").unwrap();
        assert_eq!(def_http.port, 8080);

        assert!(parse_upstream_proxy_url("").is_err());
        assert!(parse_upstream_proxy_url("ftp://proxy.example:21").is_err());
        assert!(parse_upstream_proxy_url("socks5://proxy.example:0").is_err());
        assert!(parse_upstream_proxy_url("http://proxy.example:8080\r\nInjected: 1").is_err());
        assert_eq!(sanitize_upstream_proxy_url("bad://x"), "");
        assert_eq!(
            sanitize_upstream_proxy_url("  socks5://127.0.0.1:1080 "),
            "socks5://127.0.0.1:1080"
        );
    }

    #[tokio::test]
    async fn socks5_client_performs_auth_remote_dns_and_echo() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut greet = [0u8; 4];
            sock.read_exact(&mut greet).await.unwrap();
            assert_eq!(greet, [0x05, 0x02, 0x00, 0x02]);
            sock.write_all(&[0x05, 0x02]).await.unwrap();

            let mut auth_hdr = [0u8; 2];
            sock.read_exact(&mut auth_hdr).await.unwrap();
            assert_eq!(auth_hdr[0], 0x01);
            let mut user = vec![0u8; auth_hdr[1] as usize];
            sock.read_exact(&mut user).await.unwrap();
            let mut plen = [0u8; 1];
            sock.read_exact(&mut plen).await.unwrap();
            let mut pass = vec![0u8; plen[0] as usize];
            sock.read_exact(&mut pass).await.unwrap();
            assert_eq!(user, b"u1");
            assert_eq!(pass, b"p2");
            sock.write_all(&[0x01, 0x00]).await.unwrap();

            let mut req_hdr = [0u8; 5];
            sock.read_exact(&mut req_hdr).await.unwrap();
            assert_eq!(&req_hdr[..4], &[0x05, 0x01, 0x00, 0x03]);
            let mut host = vec![0u8; req_hdr[4] as usize];
            sock.read_exact(&mut host).await.unwrap();
            let mut port_bytes = [0u8; 2];
            sock.read_exact(&mut port_bytes).await.unwrap();
            assert_eq!(host, b"kick.com");
            assert_eq!(u16::from_be_bytes(port_bytes), 443);

            sock.write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 0])
                .await
                .unwrap();

            let mut msg = [0u8; 4];
            sock.read_exact(&mut msg).await.unwrap();
            assert_eq!(&msg, b"PING");
            sock.write_all(b"PONG").await.unwrap();
        });

        let cfg = parse_upstream_proxy_url(&format!("socks5://u1:p2@127.0.0.1:{port}")).unwrap();
        let doh = DohResolver::new("cloudflare", "");
        let mut stream = connect_via_upstream(&cfg, "kick.com", 443, &doh, 47189)
            .await
            .unwrap();
        stream.write_all(b"PING").await.unwrap();
        stream.flush().await.unwrap();
        let mut out = [0u8; 4];
        stream.read_exact(&mut out).await.unwrap();
        assert_eq!(&out, b"PONG");
    }

    #[tokio::test]
    async fn http_connect_client_sends_basic_auth_and_relays() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut b = [0u8; 1];
            while !buf.ends_with(b"\r\n\r\n") {
                sock.read_exact(&mut b).await.unwrap();
                buf.push(b[0]);
            }
            let req = String::from_utf8(buf).unwrap();
            assert!(req.starts_with("CONNECT kick.com:443 HTTP/1.1\r\n"));
            assert!(req.contains("Proxy-Authorization: Basic dTE6cDI="));
            sock.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await
                .unwrap();

            let mut msg = [0u8; 3];
            sock.read_exact(&mut msg).await.unwrap();
            assert_eq!(&msg, b"TLS");
            sock.write_all(b"ACK").await.unwrap();
        });

        let cfg = parse_upstream_proxy_url(&format!("http://u1:p2@127.0.0.1:{port}")).unwrap();
        let doh = DohResolver::new("cloudflare", "");
        let mut stream = connect_via_upstream(&cfg, "kick.com", 443, &doh, 47189)
            .await
            .unwrap();
        stream.write_all(b"TLS").await.unwrap();
        stream.flush().await.unwrap();
        let mut out = [0u8; 3];
        stream.read_exact(&mut out).await.unwrap();
        assert_eq!(&out, b"ACK");
    }

    #[tokio::test]
    async fn upstream_config_redacts_debug_fails_closed_on_doh_and_buffers_connect_reply() {
        // 1. Debug output redacts username & password
        let cfg =
            parse_upstream_proxy_url("socks5://alice:SuperSecret!@proxy.example:1080").unwrap();
        let dbg = format!("{cfg:?}");
        assert!(dbg.contains("<redacted>"), "expected redacted debug: {dbg}");
        assert!(!dbg.contains("alice"), "username leaked in debug: {dbg}");
        assert!(
            !dbg.contains("SuperSecret!"),
            "password leaked in debug: {dbg}"
        );

        // 2. Buffered HTTP CONNECT preserves pipelined bytes sent in the same TCP segment
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 512];
            let _ = sock.read(&mut buf).await.unwrap();
            sock.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\nPIPELINED")
                .await
                .unwrap();
            sock.flush().await.unwrap();
        });
        let local_cfg = parse_upstream_proxy_url(&format!("http://127.0.0.1:{port}")).unwrap();
        let doh = DohResolver::new("cloudflare", "");
        let mut stream = connect_via_upstream(&local_cfg, "example.com", 443, &doh, 47189)
            .await
            .unwrap();
        let mut pipelined = [0u8; 9];
        stream.read_exact(&mut pipelined).await.unwrap();
        assert_eq!(&pipelined, b"PIPELINED");

        // 3. Public upstream proxy host fails closed when DoH fails (no clearnet OS DNS fallback)
        let bad_doh = DohResolver::new("custom", "https://nonexistent.invalid/dns-query");
        // Point custom DoH bootstrap cache at a closed local port? No, custom DoH host itself
        // fails DoH bootstrap; either way `resolve_host` fails and `connect_proxy_tcp` must fail closed.
        let public_cfg =
            parse_upstream_proxy_url("socks5://proxy.nonexistent.invalid:1080").unwrap();
        let err = connect_via_upstream(&public_cfg, "example.com", 443, &bad_doh, 47189)
            .await
            .err()
            .expect("expected fail-closed DoH error");
        assert!(
            err.contains("DoH resolution failed"),
            "expected DoH failure (no OS DNS fallback), got: {err}"
        );

        // 4. Cloud metadata IPs and self-loop port are blocked while local upstream (e.g. 127.0.0.1:9050) works
        for meta in ["http://169.254.169.254:80", "http://100.100.100.200:80"] {
            let meta_cfg = parse_upstream_proxy_url(meta).unwrap();
            let err = connect_via_upstream(&meta_cfg, "example.com", 443, &doh, 47189)
                .await
                .err()
                .expect("metadata IP upstream proxy must be blocked");
            assert!(
                err.contains("blocked"),
                "expected blocked error, got: {err}"
            );
        }
        let self_cfg = parse_upstream_proxy_url("http://127.0.0.1:47189").unwrap();
        assert!(
            connect_via_upstream(&self_cfg, "example.com", 443, &doh, 47189)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn strict_no_lan_blocks_private_and_loopback_upstream_proxies() {
        let doh = DohResolver::new("cloudflare", "");
        for raw in [
            "http://127.0.0.1:8080",
            "socks5://192.168.1.10:1080",
            "http://10.0.0.1:8080",
            "http://localhost:8080",
        ] {
            let cfg = parse_upstream_proxy_url(raw).unwrap();
            let Err(typed_err) = connect_via_upstream_ports_with_policy_typed(
                &cfg,
                "example.com",
                443,
                &doh,
                &[47189],
                true,
            )
            .await
            else {
                panic!("strict_no_lan must block private/local upstream proxy: {raw}");
            };
            assert!(
                matches!(typed_err, UpstreamConnectError::BlockedByNoLan(_)),
                "expected UpstreamConnectError::BlockedByNoLan for {raw}, got: {typed_err:?}"
            );
            let Err(err) = connect_via_upstream_ports_with_policy(
                &cfg,
                "example.com",
                443,
                &doh,
                &[47189],
                true,
            )
            .await
            else {
                panic!("strict_no_lan must block private/local upstream proxy: {raw}");
            };
            assert!(
                err.contains("blocked by strict no-LAN policy"),
                "unexpected error for {raw}: {err}"
            );
        }

        let resolved_err = crate::proxy::connect_ips_happy_eyeballs_ports_with_policy(
            &["10.0.0.5".parse().unwrap()],
            1080,
            &[47189],
            true,
        )
        .await
        .expect_err("strict_no_lan must block resolved private IP");
        assert!(
            resolved_err
                .to_string()
                .contains("blocked by strict no-LAN policy"),
            "unexpected resolved IP error: {resolved_err}"
        );
    }
}
