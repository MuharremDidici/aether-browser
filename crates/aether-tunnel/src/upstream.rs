use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

use crate::doh::{build_strict_tls_connector, DohResolver};
use crate::proxy::connect_ips_happy_eyeballs;
use crate::security::is_valid_hostname;

const UPSTREAM_IO_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_CONNECT_REPLY_BYTES: usize = 8 * 1024;
const MAX_PROXY_URL_LEN: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpstreamProxyScheme {
    Socks5,
    Http,
    Https,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamProxyConfig {
    pub scheme: UpstreamProxyScheme,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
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
        if local_proxy_port == 0 || self.port != local_proxy_port {
            return false;
        }
        let h = self.host.trim_matches(['[', ']']).to_ascii_lowercase();
        if h == "localhost" || h.ends_with(".localhost") {
            return true;
        }
        if let Ok(ip) = h.parse::<IpAddr>() {
            return ip.is_loopback();
        }
        false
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

pub enum UpstreamStream {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl AsyncRead for UpstreamStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match &mut *self {
            Self::Plain(s) => Pin::new(s).poll_read(cx, buf),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for UpstreamStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match &mut *self {
            Self::Plain(s) => Pin::new(s).poll_write(cx, buf),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match &mut *self {
            Self::Plain(s) => Pin::new(s).poll_flush(cx),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match &mut *self {
            Self::Plain(s) => Pin::new(s).poll_shutdown(cx),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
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
    if cfg.is_self_loop(local_proxy_port) {
        return Err("Upstream proxy cannot point to Aether's local proxy port".into());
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
        return Err("Invalid tunnel target".into());
    }
    if clean_target.parse::<IpAddr>().is_err() && !is_valid_hostname(clean_target) {
        return Err("Invalid tunnel target hostname".into());
    }

    let tcp = connect_proxy_tcp(cfg, doh).await?;
    let mut stream = match cfg.scheme {
        UpstreamProxyScheme::Https => {
            let connector = build_strict_tls_connector();
            let server_name = ServerName::try_from(cfg.host.clone())
                .map_err(|_| "Invalid TLS server name for HTTPS proxy".to_string())?;
            let tls = tokio::time::timeout(UPSTREAM_IO_TIMEOUT, connector.connect(server_name, tcp))
                .await
                .map_err(|_| "HTTPS proxy TLS handshake timeout".to_string())?
                .map_err(|e| format!("HTTPS proxy TLS handshake failed: {e}"))?;
            UpstreamStream::Tls(Box::new(tls))
        }
        UpstreamProxyScheme::Socks5 | UpstreamProxyScheme::Http => UpstreamStream::Plain(tcp),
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
    .map_err(|_| "Upstream proxy handshake timeout".to_string())??;

    Ok(stream)
}

async fn connect_proxy_tcp(
    cfg: &UpstreamProxyConfig,
    doh: &DohResolver,
) -> Result<TcpStream, String> {
    if let Ok(ip) = cfg.host.parse::<IpAddr>() {
        let stream = tokio::time::timeout(
            UPSTREAM_IO_TIMEOUT,
            TcpStream::connect(SocketAddr::new(ip, cfg.port)),
        )
        .await
        .map_err(|_| "Upstream proxy connect timeout".to_string())?
        .map_err(|e| format!("Upstream proxy connect failed: {e}"))?;
        let _ = stream.set_nodelay(true);
        return Ok(stream);
    }

    if !cfg.host.eq_ignore_ascii_case("localhost") && doh.is_enabled() {
        if let Ok(ips) = doh.resolve_host(&cfg.host).await {
            if !ips.is_empty() {
                if let Ok(stream) = connect_ips_happy_eyeballs(&ips, cfg.port).await {
                    let _ = stream.set_nodelay(true);
                    return Ok(stream);
                }
            }
        }
    }

    let stream = tokio::time::timeout(
        UPSTREAM_IO_TIMEOUT,
        TcpStream::connect((cfg.host.as_str(), cfg.port)),
    )
    .await
    .map_err(|_| "Upstream proxy connect timeout".to_string())?
    .map_err(|e| format!("Upstream proxy connect failed: {e}"))?;
    let _ = stream.set_nodelay(true);
    Ok(stream)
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
            stream
                .write_all(&auth_buf)
                .await
                .map_err(|e| format!("SOCKS5 auth write failed: {e}"))?;
            stream
                .flush()
                .await
                .map_err(|e| format!("SOCKS5 auth flush failed: {e}"))?;
            let mut auth_reply = [0u8; 2];
            stream
                .read_exact(&mut auth_reply)
                .await
                .map_err(|e| format!("SOCKS5 auth reply failed: {e}"))?;
            if auth_reply[1] != 0x00 {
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

    let mut req = format!(
        "CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\nProxy-Connection: Keep-Alive\r\n"
    );
    if cfg.username.is_some() || cfg.password.is_some() {
        let user = cfg.username.as_deref().unwrap_or("");
        let pass = cfg.password.as_deref().unwrap_or("");
        let encoded = encode_base64(format!("{user}:{pass}").as_bytes());
        req.push_str(&format!("Proxy-Authorization: Basic {encoded}\r\n"));
    }
    req.push_str("\r\n");

    stream
        .write_all(req.as_bytes())
        .await
        .map_err(|e| format!("HTTP proxy CONNECT write failed: {e}"))?;
    stream
        .flush()
        .await
        .map_err(|e| format!("HTTP proxy CONNECT flush failed: {e}"))?;

    // Read one byte at a time until \r\n\r\n so no tunneled TLS bytes are buffered away.
    let mut resp_head = Vec::with_capacity(256);
    let mut byte = [0u8; 1];
    loop {
        if resp_head.len() >= MAX_CONNECT_REPLY_BYTES {
            return Err("HTTP proxy CONNECT header exceeded limit".into());
        }
        let n = stream
            .read(&mut byte)
            .await
            .map_err(|e| format!("HTTP proxy CONNECT read failed: {e}"))?;
        if n == 0 {
            return Err("HTTP proxy closed connection before CONNECT response".into());
        }
        resp_head.push(byte[0]);
        if resp_head.ends_with(b"\r\n\r\n") {
            break;
        }
    }

    let head_str =
        std::str::from_utf8(&resp_head).map_err(|_| "Non-UTF8 HTTP proxy response".to_string())?;
    let status_line = head_str.lines().next().unwrap_or("");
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
    let mut out = Vec::with_capacity(bytes.len());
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
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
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
}
