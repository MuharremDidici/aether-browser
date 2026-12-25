use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use super::DohError;

const DOH_IO_TIMEOUT: Duration = Duration::from_secs(6);
pub(super) const MAX_DOH_RESPONSE_BYTES: usize = 64 * 1024;
const DOH_POOL_MAX_IDLE_PER_ENDPOINT: usize = 4;
const DOH_POOL_IDLE_TTL: Duration = Duration::from_secs(45);

pub(super) type DohPoolKey = (IpAddr, u16, String);

struct PooledDohStream {
    stream: tokio_rustls::client::TlsStream<TcpStream>,
    idle_since: Instant,
}

/// Lightweight keep-alive TLS connection pool for DoH endpoints (max 4 idle streams per
/// `(IpAddr, port, sni_host)`, 45s idle TTL).
#[derive(Clone, Default)]
pub(crate) struct DohConnPool {
    inner: Arc<Mutex<HashMap<DohPoolKey, Vec<PooledDohStream>>>>,
}

impl DohConnPool {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn take(
        &self,
        key: &DohPoolKey,
    ) -> Option<tokio_rustls::client::TlsStream<TcpStream>> {
        self.take_at(key, Instant::now())
    }

    pub(super) fn take_at(
        &self,
        key: &DohPoolKey,
        now: Instant,
    ) -> Option<tokio_rustls::client::TlsStream<TcpStream>> {
        let mut guard = self.inner.lock().ok()?;
        let stream = {
            let list = guard.get_mut(key)?;
            list.retain(|entry| {
                now.saturating_duration_since(entry.idle_since) < DOH_POOL_IDLE_TTL
            });
            list.pop().map(|entry| entry.stream)
        };
        if guard.get(key).is_some_and(Vec::is_empty) {
            guard.remove(key);
        }
        stream
    }

    pub(crate) fn put(&self, key: DohPoolKey, stream: tokio_rustls::client::TlsStream<TcpStream>) {
        self.put_at(key, stream, Instant::now());
    }

    pub(super) fn put_at(
        &self,
        key: DohPoolKey,
        stream: tokio_rustls::client::TlsStream<TcpStream>,
        now: Instant,
    ) {
        let Ok(mut guard) = self.inner.lock() else {
            return;
        };
        if guard.len() > 32 && !guard.contains_key(&key) {
            guard.retain(|_, list| {
                list.retain(|entry| {
                    now.saturating_duration_since(entry.idle_since) < DOH_POOL_IDLE_TTL
                });
                !list.is_empty()
            });
        }
        let list = guard.entry(key).or_default();
        list.retain(|entry| now.saturating_duration_since(entry.idle_since) < DOH_POOL_IDLE_TTL);
        if list.len() >= DOH_POOL_MAX_IDLE_PER_ENDPOINT {
            list.remove(0);
        }
        list.push(PooledDohStream {
            stream,
            idle_since: now,
        });
    }

    pub(crate) fn clear(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.clear();
        }
    }

    #[cfg(test)]
    pub(crate) fn idle_count_at(&self, key: &DohPoolKey, now: Instant) -> usize {
        self.inner
            .lock()
            .ok()
            .and_then(|g| {
                g.get(key).map(|list| {
                    list.iter()
                        .filter(|e| now.saturating_duration_since(e.idle_since) < DOH_POOL_IDLE_TTL)
                        .count()
                })
            })
            .unwrap_or(0)
    }

    #[cfg(test)]
    pub(crate) fn idle_count(&self, key: &DohPoolKey) -> usize {
        self.idle_count_at(key, Instant::now())
    }
}

#[derive(Clone, Copy)]
pub(super) struct DohRequestTarget<'a> {
    pub(super) bootstrap_ip: IpAddr,
    pub(super) port: u16,
    pub(super) sni_host: &'a str,
    pub(super) path: &'a str,
}

pub(super) async fn send_doh_with_fallback_inner(
    tls: &TlsConnector,
    pool: &DohConnPool,
    bootstrap_ip: IpAddr,
    port: u16,
    sni_host: &str,
    path: &str,
    dns_wire: &[u8],
) -> Result<Vec<u8>, DohError> {
    let target = DohRequestTarget {
        bootstrap_ip,
        port,
        sni_host,
        path,
    };
    match send_doh_http_request(tls, pool, target, dns_wire, false).await {
        Ok(resp) => Ok(resp),
        Err(DohError::HttpStatus(405 | 415 | 501)) => {
            // Automatic RFC 8484 GET ?dns=<base64url> fallback for GET-only custom DoH servers.
            send_doh_http_request(tls, pool, target, dns_wire, true).await
        }
        Err(e) => Err(e),
    }
}

enum DohAttemptError {
    StalePooledStream,
    Fatal(DohError),
}

pub(super) async fn connect_doh_tls_stream(
    tls: &TlsConnector,
    bootstrap_ip: IpAddr,
    port: u16,
    sni_host: &str,
) -> Result<tokio_rustls::client::TlsStream<TcpStream>, DohError> {
    let addr = SocketAddr::new(bootstrap_ip, port);
    let tcp = tokio::time::timeout(DOH_IO_TIMEOUT, TcpStream::connect(addr))
        .await
        .map_err(|_| DohError::Transport("TCP connect timeout to DoH server".into()))?
        .map_err(|e| DohError::Transport(format!("TCP connect failed: {e}")))?;

    let _ = tcp.set_nodelay(true);

    let server_name = ServerName::try_from(sni_host.to_string())
        .map_err(|_| DohError::Tls("invalid SNI hostname for DoH endpoint".into()))?;

    tokio::time::timeout(DOH_IO_TIMEOUT, tls.connect(server_name, tcp))
        .await
        .map_err(|_| DohError::Tls("TLS handshake timeout".into()))?
        .map_err(|e| DohError::Tls(format!("TLS verification failed: {e}")))
}

pub(super) async fn send_doh_http_request(
    tls: &TlsConnector,
    pool: &DohConnPool,
    target: DohRequestTarget<'_>,
    dns_wire: &[u8],
    use_get: bool,
) -> Result<Vec<u8>, DohError> {
    let DohRequestTarget {
        bootstrap_ip,
        port,
        sni_host,
        path,
    } = target;
    let host_disp = if sni_host.contains(':') && !sni_host.starts_with('[') {
        format!("[{sni_host}]")
    } else {
        sni_host.to_string()
    };
    let host_header = if port == 443 {
        host_disp
    } else {
        format!("{host_disp}:{port}")
    };

    let (req_head, body): (String, &[u8]) = if use_get {
        let encoded = base64url_encode_no_pad(dns_wire);
        let sep = if path.contains('?') { '&' } else { '?' };
        let req = format!(
            "GET {path}{sep}dns={encoded} HTTP/1.1\r\n\
             Host: {host_header}\r\n\
             Accept: application/dns-message\r\n\
             Connection: keep-alive\r\n\r\n"
        );
        (req, &[])
    } else {
        let req = format!(
            "POST {path} HTTP/1.1\r\n\
             Host: {host_header}\r\n\
             Accept: application/dns-message\r\n\
             Content-Type: application/dns-message\r\n\
             Content-Length: {}\r\n\
             Connection: keep-alive\r\n\r\n",
            dns_wire.len()
        );
        (req, dns_wire)
    };

    let key: DohPoolKey = (bootstrap_ip, port, sni_host.to_string());
    if let Some(pooled_stream) = pool.take(&key) {
        match send_doh_http_on_stream(pooled_stream, pool, &key, &req_head, body, true).await {
            Ok(resp) => return Ok(resp),
            Err(DohAttemptError::StalePooledStream) => {
                // Stale pooled TLS connection closed by remote peer; discard and retry once on a fresh stream.
            }
            Err(DohAttemptError::Fatal(e)) => return Err(e),
        }
    }

    let fresh_stream = connect_doh_tls_stream(tls, bootstrap_ip, port, sni_host).await?;
    match send_doh_http_on_stream(fresh_stream, pool, &key, &req_head, body, false).await {
        Ok(resp) => Ok(resp),
        Err(DohAttemptError::Fatal(e)) => Err(e),
        Err(DohAttemptError::StalePooledStream) => Err(DohError::Transport(
            "DoH connection closed unexpectedly".into(),
        )),
    }
}

async fn send_doh_http_on_stream(
    mut tls_stream: tokio_rustls::client::TlsStream<TcpStream>,
    pool: &DohConnPool,
    pool_key: &DohPoolKey,
    req_head: &str,
    body: &[u8],
    is_pooled: bool,
) -> Result<Vec<u8>, DohAttemptError> {
    let write_res = tokio::time::timeout(DOH_IO_TIMEOUT, async {
        tls_stream.write_all(req_head.as_bytes()).await?;
        if !body.is_empty() {
            tls_stream.write_all(body).await?;
        }
        tls_stream.flush().await
    })
    .await;

    match write_res {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            if is_pooled {
                return Err(DohAttemptError::StalePooledStream);
            }
            return Err(DohAttemptError::Fatal(DohError::Transport(format!(
                "DoH request write failed: {e}"
            ))));
        }
        Err(_) => {
            if is_pooled {
                return Err(DohAttemptError::StalePooledStream);
            }
            return Err(DohAttemptError::Fatal(DohError::Transport(
                "DoH request write timeout".into(),
            )));
        }
    }

    // Incremental HTTP/1.1 reader: returns immediately as soon as Content-Length or chunked
    // framing completes instead of stalling until remote TCP FIN / TLS close_notify.
    let mut raw = Vec::with_capacity(1024);
    let mut chunk = [0u8; 4096];
    let mut parsed_meta: Option<(usize, HttpBodyFraming, bool)> = None;
    let mut chunked_tracker = IncrementalChunkedTracker::new(MAX_DOH_RESPONSE_BYTES);
    let mut reusable = false;

    let read_res = tokio::time::timeout(DOH_IO_TIMEOUT, async {
        loop {
            let n = match tls_stream.read(&mut chunk).await {
                Ok(0) => {
                    if is_pooled && raw.is_empty() {
                        return Err(DohAttemptError::StalePooledStream);
                    }
                    break;
                }
                Ok(n) => n,
                Err(e) => {
                    if is_pooled && raw.is_empty() {
                        return Err(DohAttemptError::StalePooledStream);
                    }
                    return Err(DohAttemptError::Fatal(DohError::Transport(format!(
                        "DoH response read failed: {e}"
                    ))));
                }
            };
            if raw.len() + n > MAX_DOH_RESPONSE_BYTES {
                return Err(DohAttemptError::Fatal(DohError::Transport(
                    "DoH response exceeded 64 KiB cap".into(),
                )));
            }
            raw.extend_from_slice(&chunk[..n]);

            if parsed_meta.is_none() {
                if let Some(header_end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    let (framing, server_wants_close) =
                        inspect_http_response_headers(&raw[..header_end])
                            .map_err(DohAttemptError::Fatal)?;
                    parsed_meta = Some((header_end, framing, server_wants_close));
                }
            }
            if let Some((header_end, framing, server_wants_close)) = parsed_meta {
                let body_slice = &raw[header_end + 4..];
                match framing {
                    HttpBodyFraming::ContentLength(len) if body_slice.len() >= len => {
                        reusable = !server_wants_close && body_slice.len() == len;
                        break;
                    }
                    HttpBodyFraming::Chunked => {
                        let complete = chunked_tracker
                            .advance(body_slice)
                            .map_err(DohAttemptError::Fatal)?;
                        if complete {
                            reusable = !server_wants_close
                                && chunked_tracker.consumed() == body_slice.len();
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    })
    .await;

    match read_res {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return Err(e),
        Err(_) => {
            return Err(DohAttemptError::Fatal(DohError::Transport(
                "DoH response read timeout".into(),
            )));
        }
    }

    let parsed = parse_http_doh_response(&raw);
    if reusable && (parsed.is_ok() || matches!(parsed, Err(DohError::HttpStatus(_)))) {
        pool.put(pool_key.clone(), tls_stream);
    }
    parsed.map_err(DohAttemptError::Fatal)
}

#[derive(Debug, Clone, Copy)]
pub(super) enum HttpBodyFraming {
    ContentLength(usize),
    Chunked,
    ReadUntilEof,
}

fn inspect_http_response_headers(header_bytes: &[u8]) -> Result<(HttpBodyFraming, bool), DohError> {
    let framing = inspect_http_framing(header_bytes)?;
    let headers_str = std::str::from_utf8(header_bytes)
        .map_err(|_| DohError::Transport("non-UTF8 DoH HTTP headers".into()))?;
    let mut lines = headers_str.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let is_http_10 = status_line.starts_with("HTTP/1.0");
    let mut has_close = false;
    let mut has_keep_alive = false;
    for line in lines {
        if let Some((name, val)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("connection") {
                for tok in val.split(',') {
                    let t = tok.trim().to_ascii_lowercase();
                    if t == "close" {
                        has_close = true;
                    } else if t == "keep-alive" {
                        has_keep_alive = true;
                    }
                }
            }
        }
    }
    let server_wants_close = if is_http_10 {
        !has_keep_alive || has_close
    } else {
        has_close
    };
    Ok((framing, server_wants_close))
}

fn parse_strict_ascii_usize(raw: &str) -> Option<usize> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<usize>().ok()
}

fn parse_strict_http_status_code(raw: &str) -> Option<u16> {
    if raw.len() != 3 || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u16>().ok()
}

pub(super) fn inspect_http_framing(header_bytes: &[u8]) -> Result<HttpBodyFraming, DohError> {
    let headers_str = std::str::from_utf8(header_bytes)
        .map_err(|_| DohError::Transport("non-UTF8 DoH HTTP headers".into()))?;
    let mut is_chunked = false;
    let mut content_length: Option<usize> = None;
    for line in headers_str.split("\r\n").skip(1) {
        if let Some((name, val)) = line.split_once(':') {
            let name_lc = name.trim().to_ascii_lowercase();
            let val_lc = val.trim().to_ascii_lowercase();
            if name_lc == "transfer-encoding" && val_lc.contains("chunked") {
                is_chunked = true;
            } else if name_lc == "content-length" {
                let len = parse_strict_ascii_usize(&val_lc)
                    .ok_or_else(|| DohError::Transport("invalid DoH Content-Length".into()))?;
                if len > MAX_DOH_RESPONSE_BYTES {
                    return Err(DohError::Transport(
                        "DoH Content-Length exceeds 64 KiB cap".into(),
                    ));
                }
                if let Some(prev) = content_length {
                    if prev != len {
                        return Err(DohError::Transport(
                            "conflicting DoH Content-Length headers".into(),
                        ));
                    }
                }
                content_length = Some(len);
            }
        }
    }
    if is_chunked && content_length.is_some() {
        return Err(DohError::Transport(
            "conflicting DoH framing headers".into(),
        ));
    }
    if is_chunked {
        Ok(HttpBodyFraming::Chunked)
    } else if let Some(len) = content_length {
        Ok(HttpBodyFraming::ContentLength(len))
    } else {
        Ok(HttpBodyFraming::ReadUntilEof)
    }
}

fn parse_http_doh_response(raw: &[u8]) -> Result<Vec<u8>, DohError> {
    let header_end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| DohError::Transport("incomplete HTTP DoH response headers".into()))?;

    let headers_str = std::str::from_utf8(&raw[..header_end])
        .map_err(|_| DohError::Transport("non-UTF8 DoH HTTP headers".into()))?;

    let status_line = headers_str
        .split("\r\n")
        .next()
        .ok_or_else(|| DohError::Transport("missing HTTP status line".into()))?;
    let status_code: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(parse_strict_http_status_code)
        .ok_or_else(|| DohError::Transport("invalid HTTP status line".into()))?;

    if status_code != 200 {
        return Err(DohError::HttpStatus(status_code));
    }

    let framing = inspect_http_framing(&raw[..header_end])?;
    let body = &raw[header_end + 4..];
    match framing {
        HttpBodyFraming::Chunked => decode_chunked_body(body),
        HttpBodyFraming::ContentLength(len) => {
            if body.len() < len {
                return Err(DohError::Transport("truncated DoH HTTP body".into()));
            }
            Ok(body[..len].to_vec())
        }
        HttpBodyFraming::ReadUntilEof => Ok(body.to_vec()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChunkPhase {
    ExpectSize,
    ExpectData(usize),
    ExpectTrailers,
    Done,
}

fn parse_chunk_size_hex(size_line: &str) -> Result<usize, DohError> {
    let size_hex = size_line.split(';').next().unwrap_or("").trim();
    if size_hex.is_empty() || !size_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(DohError::Transport("invalid hex chunk size".into()));
    }
    usize::from_str_radix(size_hex, 16)
        .map_err(|_| DohError::Transport("invalid hex chunk size".into()))
}

/// Stateful O(N) incremental chunked-transfer-encoding completion tracker.
/// Avoids O(N^2) re-decoding on every TCP read while validating chunk CRLFs and trailers.
pub(crate) struct IncrementalChunkedTracker {
    pos: usize,
    decoded_len: usize,
    max_bytes: usize,
    phase: ChunkPhase,
}

impl IncrementalChunkedTracker {
    pub(crate) fn new(max_bytes: usize) -> Self {
        Self {
            pos: 0,
            decoded_len: 0,
            max_bytes,
            phase: ChunkPhase::ExpectSize,
        }
    }

    pub(crate) fn consumed(&self) -> usize {
        self.pos
    }

    pub(crate) fn advance(&mut self, body: &[u8]) -> Result<bool, DohError> {
        loop {
            match self.phase {
                ChunkPhase::Done => return Ok(true),
                ChunkPhase::ExpectSize => {
                    let Some(rel_crlf) = body[self.pos..].windows(2).position(|w| w == b"\r\n")
                    else {
                        return Ok(false);
                    };
                    let size_line = std::str::from_utf8(&body[self.pos..self.pos + rel_crlf])
                        .map_err(|_| DohError::Transport("invalid chunk size encoding".into()))?;
                    let size = parse_chunk_size_hex(size_line)?;
                    if self.decoded_len.saturating_add(size) > self.max_bytes {
                        return Err(DohError::Transport("chunked response exceeds cap".into()));
                    }
                    self.pos += rel_crlf + 2;
                    self.phase = if size == 0 {
                        ChunkPhase::ExpectTrailers
                    } else {
                        ChunkPhase::ExpectData(size)
                    };
                }
                ChunkPhase::ExpectData(size) => {
                    let Some(end) = self.pos.checked_add(size).and_then(|v| v.checked_add(2))
                    else {
                        return Err(DohError::Transport("chunked size overflow".into()));
                    };
                    if body.len() < end {
                        return Ok(false);
                    }
                    if &body[self.pos + size..end] != b"\r\n" {
                        return Err(DohError::Transport(
                            "missing CRLF after chunk payload".into(),
                        ));
                    }
                    self.decoded_len += size;
                    self.pos = end;
                    self.phase = ChunkPhase::ExpectSize;
                }
                ChunkPhase::ExpectTrailers => {
                    let rem = &body[self.pos..];
                    if rem.starts_with(b"\r\n") {
                        self.pos += 2;
                        self.phase = ChunkPhase::Done;
                        return Ok(true);
                    }
                    let Some(rel_crlf) = rem.windows(2).position(|w| w == b"\r\n") else {
                        return Ok(false);
                    };
                    let trailer_line = std::str::from_utf8(&rem[..rel_crlf])
                        .map_err(|_| DohError::Transport("invalid chunked HTTP trailer".into()))?;
                    let Some((name, _)) = trailer_line.split_once(':') else {
                        return Err(DohError::Transport("malformed chunked HTTP trailer".into()));
                    };
                    if name.trim().is_empty() {
                        return Err(DohError::Transport(
                            "empty chunked HTTP trailer name".into(),
                        ));
                    }
                    self.pos += rel_crlf + 2;
                }
            }
        }
    }
}

pub fn decode_chunked_body(mut data: &[u8]) -> Result<Vec<u8>, DohError> {
    let mut out = Vec::new();
    loop {
        let crlf = data
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or_else(|| DohError::Transport("malformed chunked DoH encoding".into()))?;
        let size_line = std::str::from_utf8(&data[..crlf])
            .map_err(|_| DohError::Transport("invalid chunk size encoding".into()))?;
        let size = parse_chunk_size_hex(size_line)?;
        data = &data[crlf + 2..];
        if size == 0 {
            loop {
                if data.starts_with(b"\r\n") {
                    break;
                }
                let trailer_crlf = data.windows(2).position(|w| w == b"\r\n").ok_or_else(|| {
                    DohError::Transport("incomplete chunked DoH terminator".into())
                })?;
                let trailer_line = std::str::from_utf8(&data[..trailer_crlf])
                    .map_err(|_| DohError::Transport("invalid chunked HTTP trailer".into()))?;
                let Some((name, _)) = trailer_line.split_once(':') else {
                    return Err(DohError::Transport("malformed chunked HTTP trailer".into()));
                };
                if name.trim().is_empty() {
                    return Err(DohError::Transport(
                        "empty chunked HTTP trailer name".into(),
                    ));
                }
                data = &data[trailer_crlf + 2..];
            }
            break;
        }
        if out.len().saturating_add(size) > MAX_DOH_RESPONSE_BYTES {
            return Err(DohError::Transport(
                "chunked DoH response exceeds cap".into(),
            ));
        }
        if data.len() < size + 2 {
            return Err(DohError::Transport("truncated chunked DoH body".into()));
        }
        if &data[size..size + 2] != b"\r\n" {
            return Err(DohError::Transport(
                "missing CRLF after chunk payload".into(),
            ));
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size + 2..];
    }
    Ok(out)
}

pub(super) fn base64url_encode_no_pad(input: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(input)
}

#[cfg(test)]
mod w6_header_tests {
    use super::*;

    #[test]
    fn numeric_headers_reject_leading_plus_and_non_ascii_digits() {
        assert!(inspect_http_framing(b"HTTP/1.1 200 OK\r\nContent-Length: +10").is_err());
        assert!(inspect_http_framing(b"HTTP/1.1 200 OK\r\nContent-Length: 10a").is_err());
        assert!(matches!(
            inspect_http_framing(b"HTTP/1.1 200 OK\r\nContent-Length: 12").unwrap(),
            HttpBodyFraming::ContentLength(12)
        ));
        assert!(parse_http_doh_response(b"HTTP/1.1 +200 OK\r\nContent-Length: 0\r\n\r\n").is_err());
        assert!(parse_http_doh_response(b"HTTP/1.1 20 OK\r\nContent-Length: 0\r\n\r\n").is_err());
    }
}
