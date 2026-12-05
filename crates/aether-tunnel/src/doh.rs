use std::collections::HashMap;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use crate::security::{is_valid_hostname, validate_custom_doh_url};

pub const DNS_RECORD_TYPE_A: u16 = 1;
pub const DNS_RECORD_TYPE_AAAA: u16 = 28;
const DNS_CLASS_IN: u16 = 1;

const DOH_IO_TIMEOUT: Duration = Duration::from_secs(6);
const MAX_DOH_RESPONSE_BYTES: usize = 64 * 1024;
const MAX_DNS_CACHE_ENTRIES: usize = 2048;
const MIN_CACHE_TTL_SECS: u32 = 30;
const MAX_CACHE_TTL_SECS: u32 = 3600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DohError {
    InvalidHost(String),
    InvalidProviderUrl(String),
    Transport(String),
    Tls(String),
    HttpStatus(u16),
    WireFormat(String),
    DnsFailure(u8),
    NoRecords,
}

impl fmt::Display for DohError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidHost(m) => write!(f, "invalid DNS host: {m}"),
            Self::InvalidProviderUrl(m) => write!(f, "invalid DoH provider URL: {m}"),
            Self::Transport(m) => write!(f, "DoH transport error: {m}"),
            Self::Tls(m) => write!(f, "DoH TLS verification error: {m}"),
            Self::HttpStatus(code) => write!(f, "DoH HTTP error status {code}"),
            Self::WireFormat(m) => write!(f, "DNS wire format error: {m}"),
            Self::DnsFailure(rcode) => write!(f, "DNS server returned rcode {rcode}"),
            Self::NoRecords => write!(f, "no A or AAAA records returned"),
        }
    }
}

impl std::error::Error for DohError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DohEndpoint {
    pub provider_id: String,
    pub hostname: String,
    pub port: u16,
    pub path: String,
    pub bootstrap_ips: Vec<IpAddr>,
}

impl DohEndpoint {
    /// Resolves a configured provider name + optional custom URL into a strict DoH endpoint
    /// with hardcoded bootstrap IPs for built-in providers.
    pub fn from_config(provider: &str, custom_url: &str) -> Result<Self, DohError> {
        let normalized = provider.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "quad9" => Ok(Self {
                provider_id: "quad9".into(),
                hostname: "dns.quad9.net".into(),
                port: 443,
                path: "/dns-query".into(),
                bootstrap_ips: vec![
                    IpAddr::V4(Ipv4Addr::new(9, 9, 9, 9)),
                    IpAddr::V4(Ipv4Addr::new(149, 112, 112, 112)),
                ],
            }),
            "mullvad" => Ok(Self {
                provider_id: "mullvad".into(),
                hostname: "dns.mullvad.net".into(),
                port: 443,
                path: "/dns-query".into(),
                bootstrap_ips: vec![IpAddr::V4(Ipv4Addr::new(194, 242, 2, 2))],
            }),
            "adguard" => Ok(Self {
                provider_id: "adguard".into(),
                hostname: "dns.adguard-dns.com".into(),
                port: 443,
                path: "/dns-query".into(),
                bootstrap_ips: vec![
                    IpAddr::V4(Ipv4Addr::new(94, 140, 14, 14)),
                    IpAddr::V4(Ipv4Addr::new(94, 140, 15, 15)),
                ],
            }),
            "nextdns" => Ok(Self {
                provider_id: "nextdns".into(),
                hostname: "dns.nextdns.io".into(),
                port: 443,
                path: "/dns-query".into(),
                bootstrap_ips: vec![
                    IpAddr::V4(Ipv4Addr::new(45, 90, 28, 0)),
                    IpAddr::V4(Ipv4Addr::new(45, 90, 30, 0)),
                ],
            }),
            "custom" => {
                let _ = validate_custom_doh_url(custom_url)
                    .map_err(|e| DohError::InvalidProviderUrl(e.to_string()))?;
                let stripped_template = custom_url.trim().trim_end_matches("{?dns}");
                let parsed = validate_custom_doh_url(stripped_template)
                    .map_err(|e| DohError::InvalidProviderUrl(e.to_string()))?;
                let raw_host = parsed
                    .host_str()
                    .ok_or_else(|| DohError::InvalidProviderUrl("missing host".into()))?;
                let hostname = raw_host
                    .strip_prefix('[')
                    .and_then(|s| s.strip_suffix(']'))
                    .unwrap_or(raw_host)
                    .to_string();
                let port = parsed.port_or_known_default().unwrap_or(443);
                let mut path = parsed.path().to_string();
                if path.is_empty() {
                    path = "/dns-query".to_string();
                }
                if let Some(q) = parsed.query() {
                    if !q.is_empty() {
                        path.push('?');
                        path.push_str(q);
                    }
                }
                let bootstrap_ips = if let Ok(ip) = hostname.parse::<IpAddr>() {
                    vec![ip]
                } else {
                    Vec::new()
                };
                Ok(Self {
                    provider_id: "custom".into(),
                    hostname,
                    port,
                    path,
                    bootstrap_ips,
                })
            }
            _ => Ok(Self::cloudflare()),
        }
    }

    pub fn cloudflare() -> Self {
        Self {
            provider_id: "cloudflare".into(),
            hostname: "cloudflare-dns.com".into(),
            port: 443,
            path: "/dns-query".into(),
            bootstrap_ips: vec![
                IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)),
                IpAddr::V4(Ipv4Addr::new(1, 0, 0, 1)),
            ],
        }
    }
}

#[derive(Debug, Clone)]
struct CacheEntry {
    ips: Vec<IpAddr>,
    expires_at: Instant,
}

#[derive(Debug, Default)]
pub struct DnsCache {
    entries: RwLock<HashMap<String, CacheEntry>>,
}

impl DnsCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, host: &str) -> Option<Vec<IpAddr>> {
        self.get_at(host, Instant::now())
    }

    pub fn get_at(&self, host: &str, now: Instant) -> Option<Vec<IpAddr>> {
        let key = normalize_dns_key(host);
        let guard = self.entries.read().ok()?;
        let entry = guard.get(&key)?;
        if entry.expires_at > now {
            Some(entry.ips.clone())
        } else {
            None
        }
    }

    pub fn insert(&self, host: &str, ips: Vec<IpAddr>, ttl_secs: u32) {
        self.insert_at(host, ips, ttl_secs, Instant::now());
    }

    pub fn insert_at(&self, host: &str, ips: Vec<IpAddr>, ttl_secs: u32, now: Instant) {
        if ips.is_empty() || ttl_secs == 0 {
            return;
        }
        let clamped_ttl = ttl_secs.clamp(MIN_CACHE_TTL_SECS, MAX_CACHE_TTL_SECS);
        let key = normalize_dns_key(host);
        if let Ok(mut guard) = self.entries.write() {
            if guard.len() >= MAX_DNS_CACHE_ENTRIES {
                guard.retain(|_, v| v.expires_at > now);
                if guard.len() >= MAX_DNS_CACHE_ENTRIES {
                    guard.clear();
                }
            }
            guard.insert(
                key,
                CacheEntry {
                    ips,
                    expires_at: now + Duration::from_secs(clamped_ttl as u64),
                },
            );
        }
    }

    /// Inserts with an exact TTL duration (without clamping) for deterministic testing.
    #[cfg(test)]
    pub fn insert_exact_at(&self, host: &str, ips: Vec<IpAddr>, ttl: Duration, now: Instant) {
        let key = normalize_dns_key(host);
        if let Ok(mut guard) = self.entries.write() {
            guard.insert(
                key,
                CacheEntry {
                    ips,
                    expires_at: now + ttl,
                },
            );
        }
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.entries.write() {
            guard.clear();
        }
    }
}

fn normalize_dns_key(host: &str) -> String {
    host.trim().trim_end_matches('.').to_ascii_lowercase()
}

/// Ensures the `ring` rustls crypto provider is installed globally (idempotent).
pub fn ensure_rustls_ring_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// Builds a strict `rustls` TLS connector using `ring` and Mozilla `webpki-roots`.
/// Certificate and SNI hostname verification are ALWAYS enabled.
pub fn build_strict_tls_connector() -> TlsConnector {
    ensure_rustls_ring_provider();
    let mut root_store = rustls::RootCertStore::empty();
    root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());

    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("rustls default protocol versions must be valid")
    .with_root_certificates(root_store)
    .with_no_client_auth();

    TlsConnector::from(Arc::new(config))
}

/// Thread-safe DoH resolver with hardcoded bootstrap IPs, strict TLS verification, and TTL cache.
pub struct DohResolver {
    endpoint: RwLock<DohEndpoint>,
    cache: DnsCache,
    tls: TlsConnector,
    next_tx_id: AtomicU16,
}

impl DohResolver {
    pub fn new(provider: &str, custom_url: &str) -> Self {
        let endpoint = DohEndpoint::from_config(provider, custom_url)
            .unwrap_or_else(|_| DohEndpoint::cloudflare());
        Self {
            endpoint: RwLock::new(endpoint),
            cache: DnsCache::new(),
            tls: build_strict_tls_connector(),
            next_tx_id: AtomicU16::new(1),
        }
    }

    pub fn provider_id(&self) -> String {
        self.endpoint
            .read()
            .map(|e| e.provider_id.clone())
            .unwrap_or_else(|_| "cloudflare".into())
    }

    pub fn update_provider(&self, provider: &str, custom_url: &str) -> Result<(), DohError> {
        let next = DohEndpoint::from_config(provider, custom_url)?;
        if let Ok(mut guard) = self.endpoint.write() {
            *guard = next;
        }
        self.cache.clear();
        Ok(())
    }

    /// Resolves `host` to IP addresses via Bootstrapped DoH (bypassing DoH for IP literals).
    pub async fn resolve_host(&self, host: &str) -> Result<Vec<IpAddr>, DohError> {
        let trimmed = host
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']');

        if let Ok(ip) = trimmed.parse::<IpAddr>() {
            return Ok(vec![ip]);
        }

        let normalized = normalize_dns_key(trimmed);
        if normalized == "localhost" {
            return Ok(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]);
        }

        if !is_valid_hostname(&normalized) {
            return Err(DohError::InvalidHost("malformed hostname".into()));
        }

        if let Some(cached) = self.cache.get(&normalized) {
            return Ok(cached);
        }

        let endpoint = self
            .endpoint
            .read()
            .map_err(|_| DohError::Transport("resolver lock poisoned".into()))?
            .clone();

        let (ips, min_ttl) = self.resolve_Uncached(&endpoint, &normalized).await?;
        self.cache.insert(&normalized, ips.clone(), min_ttl);
        Ok(ips)
    }

    /// Performs an uncached DoH query to verify DoH connectivity & TLS verification, returning latency in ms.
    pub async fn health_check(&self) -> Result<u64, DohError> {
        let endpoint = self
            .endpoint
            .read()
            .map_err(|_| DohError::Transport("resolver lock poisoned".into()))?
            .clone();
        let started = Instant::now();
        let (ips, _) = self.resolve_Uncached(&endpoint, "example.com").await?;
        if ips.is_empty() {
            return Err(DohError::NoRecords);
        }
        Ok(started.elapsed().as_millis() as u64)
    }

    #[allow(non_snake_case)]
    async fn resolve_Uncached(
        &self,
        endpoint: &DohEndpoint,
        host: &str,
    ) -> Result<(Vec<IpAddr>, u32), DohError> {
        let bootstrap_ips = if endpoint.bootstrap_ips.is_empty() {
            // Custom DoH provider specified by hostname: bootstrap its hostname via Cloudflare IP bootstrap
            let cf = DohEndpoint::cloudflare();
            let (resolved, _) = Box::pin(self.query_endpoint_ips(&cf, &endpoint.hostname)).await?;
            resolved
        } else {
            endpoint.bootstrap_ips.clone()
        };

        let effective = DohEndpoint {
            bootstrap_ips,
            ..endpoint.clone()
        };
        self.query_endpoint_ips(&effective, host).await
    }

    async fn query_endpoint_ips(
        &self,
        endpoint: &DohEndpoint,
        host: &str,
    ) -> Result<(Vec<IpAddr>, u32), DohError> {
        let tx_a = self.next_tx_id.fetch_add(1, Ordering::Relaxed);
        let tx_aaaa = self.next_tx_id.fetch_add(1, Ordering::Relaxed);

        let (res_a, res_aaaa) = tokio::join!(
            self.query_record(endpoint, host, DNS_RECORD_TYPE_A, tx_a),
            self.query_record(endpoint, host, DNS_RECORD_TYPE_AAAA, tx_aaaa),
        );

        let mut ips = Vec::new();
        let mut min_ttl = u32::MAX;
        let mut last_err: Option<DohError> = None;

        match res_a {
            Ok((v4_ips, ttl)) => {
                if !v4_ips.is_empty() {
                    min_ttl = min_ttl.min(ttl);
                    ips.extend(v4_ips);
                }
            }
            Err(e) => last_err = Some(e),
        }

        match res_aaaa {
            Ok((v6_ips, ttl)) => {
                if !v6_ips.is_empty() {
                    min_ttl = min_ttl.min(ttl);
                    ips.extend(v6_ips);
                }
            }
            Err(e) => {
                if last_err.is_none() {
                    last_err = Some(e);
                }
            }
        }

        if ips.is_empty() {
            return Err(last_err.unwrap_or(DohError::NoRecords));
        }

        if min_ttl == u32::MAX {
            min_ttl = MIN_CACHE_TTL_SECS;
        }
        Ok((ips, min_ttl))
    }

    async fn query_record(
        &self,
        endpoint: &DohEndpoint,
        host: &str,
        qtype: u16,
        tx_id: u16,
    ) -> Result<(Vec<IpAddr>, u32), DohError> {
        let wire_query = encode_dns_query(host, qtype, tx_id)?;
        let mut last_err = DohError::Transport("no DoH bootstrap IPs available".into());

        for ip in &endpoint.bootstrap_ips {
            match self
                .send_doh_post(*ip, endpoint.port, &endpoint.hostname, &endpoint.path, &wire_query)
                .await
            {
                Ok(wire_resp) => {
                    return decode_dns_response(&wire_resp, Some(tx_id));
                }
                Err(err) => {
                    last_err = err;
                }
            }
        }

        Err(last_err)
    }

    async fn send_doh_post(
        &self,
        bootstrap_ip: IpAddr,
        port: u16,
        sni_host: &str,
        path: &str,
        dns_wire: &[u8],
    ) -> Result<Vec<u8>, DohError> {
        let addr = SocketAddr::new(bootstrap_ip, port);
        let tcp = tokio::time::timeout(DOH_IO_TIMEOUT, TcpStream::connect(addr))
            .await
            .map_err(|_| DohError::Transport("TCP connect timeout to DoH server".into()))?
            .map_err(|e| DohError::Transport(format!("TCP connect failed: {e}")))?;

        let _ = tcp.set_nodelay(true);

        let server_name = ServerName::try_from(sni_host.to_string())
            .map_err(|_| DohError::Tls("invalid SNI hostname for DoH endpoint".into()))?;

        let mut tls_stream = tokio::time::timeout(DOH_IO_TIMEOUT, self.tls.connect(server_name, tcp))
            .await
            .map_err(|_| DohError::Tls("TLS handshake timeout".into()))?
            .map_err(|e| DohError::Tls(format!("TLS verification failed: {e}")))?;

        let host_header = if port == 443 {
            sni_host.to_string()
        } else {
            format!("{sni_host}:{port}")
        };

        let req_head = format!(
            "POST {path} HTTP/1.1\r\n\
             Host: {host_header}\r\n\
             Accept: application/dns-message\r\n\
             Content-Type: application/dns-message\r\n\
             Content-Length: {}\r\n\
             Connection: close\r\n\r\n",
            dns_wire.len()
        );

        tokio::time::timeout(DOH_IO_TIMEOUT, async {
            tls_stream.write_all(req_head.as_bytes()).await?;
            tls_stream.write_all(dns_wire).await?;
            tls_stream.flush().await
        })
        .await
        .map_err(|_| DohError::Transport("DoH request write timeout".into()))?
        .map_err(|e| DohError::Transport(format!("DoH request write failed: {e}")))?;

        let mut raw = Vec::with_capacity(1024);
        let mut chunk = [0u8; 4096];
        tokio::time::timeout(DOH_IO_TIMEOUT, async {
            loop {
                let n = tls_stream.read(&mut chunk).await?;
                if n == 0 {
                    break;
                }
                if raw.len() + n > MAX_DOH_RESPONSE_BYTES {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "DoH response exceeded 64 KiB cap",
                    ));
                }
                raw.extend_from_slice(&chunk[..n]);
            }
            Ok::<(), std::io::Error>(())
        })
        .await
        .map_err(|_| DohError::Transport("DoH response read timeout".into()))?
        .map_err(|e| DohError::Transport(format!("DoH response read failed: {e}")))?;

        parse_http_doh_response(&raw)
    }
}

fn parse_http_doh_response(raw: &[u8]) -> Result<Vec<u8>, DohError> {
    let header_end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| DohError::Transport("incomplete HTTP DoH response headers".into()))?;

    let headers_str = std::str::from_utf8(&raw[..header_end])
        .map_err(|_| DohError::Transport("non-UTF8 DoH HTTP headers".into()))?;

    let mut lines = headers_str.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| DohError::Transport("missing HTTP status line".into()))?;
    let status_code: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| DohError::Transport("invalid HTTP status line".into()))?;

    if status_code != 200 {
        return Err(DohError::HttpStatus(status_code));
    }

    let mut is_chunked = false;
    let mut content_length: Option<usize> = None;
    for line in lines {
        if let Some((name, val)) = line.split_once(':') {
            let name_lc = name.trim().to_ascii_lowercase();
            let val_lc = val.trim().to_ascii_lowercase();
            if name_lc == "transfer-encoding" && val_lc.contains("chunked") {
                is_chunked = true;
            } else if name_lc == "content-length" {
                if let Ok(len) = val_lc.parse::<usize>() {
                    content_length = Some(len);
                }
            }
        }
    }

    let body = &raw[header_end + 4..];
    if is_chunked {
        decode_chunked_body(body)
    } else if let Some(len) = content_length {
        if body.len() < len {
            return Err(DohError::Transport("truncated DoH HTTP body".into()));
        }
        Ok(body[..len].to_vec())
    } else {
        Ok(body.to_vec())
    }
}

fn decode_chunked_body(mut data: &[u8]) -> Result<Vec<u8>, DohError> {
    let mut out = Vec::new();
    loop {
        let crlf = data
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or_else(|| DohError::Transport("malformed chunked DoH encoding".into()))?;
        let size_line = std::str::from_utf8(&data[..crlf])
            .map_err(|_| DohError::Transport("invalid chunk size encoding".into()))?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16)
            .map_err(|_| DohError::Transport("invalid hex chunk size".into()))?;
        data = &data[crlf + 2..];
        if size == 0 {
            break;
        }
        if data.len() < size + 2 {
            return Err(DohError::Transport("truncated chunked DoH body".into()));
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size + 2..];
    }
    Ok(out)
}

/// Encodes an RFC 1035 DNS wire query for `(host, record_type)` with recursion desired (RD=1).
pub fn encode_dns_query(host: &str, record_type: u16, tx_id: u16) -> Result<Vec<u8>, DohError> {
    let trimmed = host.trim().trim_end_matches('.');
    if !is_valid_hostname(trimmed) {
        return Err(DohError::InvalidHost("invalid hostname for DNS query".into()));
    }

    let mut buf = Vec::with_capacity(32 + trimmed.len());
    // Header (12 bytes)
    buf.extend_from_slice(&tx_id.to_be_bytes());
    buf.extend_from_slice(&0x0100u16.to_be_bytes()); // Standard query, RD = 1
    buf.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT = 1
    buf.extend_from_slice(&0u16.to_be_bytes()); // ANCOUNT = 0
    buf.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT = 0
    buf.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT = 0

    for label in trimmed.split('.') {
        let bytes = label.as_bytes();
        if bytes.is_empty() || bytes.len() > 63 {
            return Err(DohError::InvalidHost("invalid DNS label length".into()));
        }
        buf.push(bytes.len() as u8);
        buf.extend_from_slice(bytes);
    }
    buf.push(0x00); // Root label terminator

    buf.extend_from_slice(&record_type.to_be_bytes());
    buf.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
    Ok(buf)
}

/// Decodes an RFC 1035 DNS wire response, extracting `A` and `AAAA` IP addresses and the minimum TTL.
pub fn decode_dns_response(
    packet: &[u8],
    expected_tx_id: Option<u16>,
) -> Result<(Vec<IpAddr>, u32), DohError> {
    if packet.len() < 12 {
        return Err(DohError::WireFormat("DNS response shorter than 12 bytes".into()));
    }

    let tx_id = u16::from_be_bytes([packet[0], packet[1]]);
    if let Some(expected) = expected_tx_id {
        if tx_id != expected {
            return Err(DohError::WireFormat("DNS transaction ID mismatch".into()));
        }
    }

    let flags = u16::from_be_bytes([packet[2], packet[3]]);
    if (flags & 0x8000) == 0 {
        return Err(DohError::WireFormat("DNS packet is not a response".into()));
    }

    let rcode = (flags & 0x000F) as u8;
    if rcode == 3 {
        // NXDOMAIN
        return Ok((Vec::new(), 0));
    }
    if rcode != 0 {
        return Err(DohError::DnsFailure(rcode));
    }

    let qdcount = u16::from_be_bytes([packet[4], packet[5]]) as usize;
    let ancount = u16::from_be_bytes([packet[6], packet[7]]) as usize;

    let mut pos = 12usize;
    for _ in 0..qdcount {
        pos = skip_dns_name(packet, pos)?;
        if pos + 4 > packet.len() {
            return Err(DohError::WireFormat("truncated DNS question".into()));
        }
        pos += 4; // QTYPE + QCLASS
    }

    let mut ips = Vec::new();
    let mut min_ttl = u32::MAX;

    for _ in 0..ancount {
        pos = skip_dns_name(packet, pos)?;
        if pos + 10 > packet.len() {
            return Err(DohError::WireFormat("truncated DNS answer header".into()));
        }
        let rtype = u16::from_be_bytes([packet[pos], packet[pos + 1]]);
        let rclass = u16::from_be_bytes([packet[pos + 2], packet[pos + 3]]);
        let ttl = u32::from_be_bytes([
            packet[pos + 4],
            packet[pos + 5],
            packet[pos + 6],
            packet[pos + 7],
        ]);
        let rdlength = u16::from_be_bytes([packet[pos + 8], packet[pos + 9]]) as usize;
        pos += 10;

        if pos + rdlength > packet.len() {
            return Err(DohError::WireFormat("truncated DNS answer RDATA".into()));
        }
        let rdata = &packet[pos..pos + rdlength];
        pos += rdlength;

        if rclass == DNS_CLASS_IN {
            match rtype {
                DNS_RECORD_TYPE_A if rdlength == 4 => {
                    ips.push(IpAddr::V4(Ipv4Addr::new(
                        rdata[0], rdata[1], rdata[2], rdata[3],
                    )));
                    min_ttl = min_ttl.min(ttl);
                }
                DNS_RECORD_TYPE_AAAA if rdlength == 16 => {
                    let mut octets = [0u8; 16];
                    octets.copy_from_slice(rdata);
                    ips.push(IpAddr::V6(Ipv6Addr::from(octets)));
                    min_ttl = min_ttl.min(ttl);
                }
                _ => {}
            }
        }
    }

    if min_ttl == u32::MAX {
        min_ttl = 0;
    }
    Ok((ips, min_ttl))
}

fn skip_dns_name(packet: &[u8], mut pos: usize) -> Result<usize, DohError> {
    let mut jumps = 0u8;
    loop {
        if pos >= packet.len() {
            return Err(DohError::WireFormat("DNS name out of bounds".into()));
        }
        let len = packet[pos];
        if (len & 0xC0) == 0xC0 {
            if pos + 1 >= packet.len() {
                return Err(DohError::WireFormat("truncated DNS compression pointer".into()));
            }
            jumps += 1;
            if jumps > 16 {
                return Err(DohError::WireFormat("DNS compression pointer loop".into()));
            }
            return Ok(pos + 2);
        } else if (len & 0xC0) != 0 {
            return Err(DohError::WireFormat("invalid DNS label prefix".into()));
        } else if len == 0 {
            return Ok(pos + 1);
        } else {
            pos += 1 + (len as usize);
            if pos > packet.len() {
                return Err(DohError::WireFormat("DNS label extends past packet".into()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootstrap_ips_match_hardcoded_providers() {
        let cf = DohEndpoint::from_config("cloudflare", "").unwrap();
        assert_eq!(cf.hostname, "cloudflare-dns.com");
        assert_eq!(
            cf.bootstrap_ips,
            vec!["1.1.1.1".parse::<IpAddr>().unwrap(), "1.0.0.1".parse().unwrap()]
        );

        let q9 = DohEndpoint::from_config("quad9", "").unwrap();
        assert_eq!(q9.hostname, "dns.quad9.net");
        assert_eq!(
            q9.bootstrap_ips,
            vec![
                "9.9.9.9".parse::<IpAddr>().unwrap(),
                "149.112.112.112".parse().unwrap()
            ]
        );

        let mv = DohEndpoint::from_config("mullvad", "").unwrap();
        assert_eq!(
            mv.bootstrap_ips,
            vec!["194.242.2.2".parse::<IpAddr>().unwrap()]
        );

        let ag = DohEndpoint::from_config("adguard", "").unwrap();
        assert_eq!(
            ag.bootstrap_ips,
            vec![
                "94.140.14.14".parse::<IpAddr>().unwrap(),
                "94.140.15.15".parse().unwrap()
            ]
        );

        let nd = DohEndpoint::from_config("nextdns", "").unwrap();
        assert_eq!(
            nd.bootstrap_ips,
            vec![
                "45.90.28.0".parse::<IpAddr>().unwrap(),
                "45.90.30.0".parse::<IpAddr>().unwrap()
            ]
        );

        assert!(DohEndpoint::from_config("custom", "http://insecure.example/dns-query").is_err());
        let custom =
            DohEndpoint::from_config("custom", "https://doh.example.org/dns-query{?dns}").unwrap();
        assert_eq!(custom.hostname, "doh.example.org");
        assert_eq!(custom.path, "/dns-query");
    }

    #[test]
    fn encodes_and_decodes_dns_wire_packets() {
        let query = encode_dns_query("example.com", DNS_RECORD_TYPE_A, 0x1234).unwrap();
        assert_eq!(&query[0..2], &[0x12, 0x34]);
        assert_eq!(&query[2..4], &[0x01, 0x00]); // RD=1
        // Question: 7example3com0 + QTYPE(1) + QCLASS(1)
        assert_eq!(&query[12..], b"\x07example\x03com\x00\x00\x01\x00\x01");

        // Construct synthetic DNS response reusing the question + compressed A & AAAA answers
        let mut resp = query.clone();
        resp[2] = 0x81; // QR=1, RD=1
        resp[3] = 0x80; // RA=1, RCODE=0
        resp[6..8].copy_from_slice(&2u16.to_be_bytes()); // ANCOUNT = 2

        // Answer 1: pointer to offset 12 (0xC00C), Type A (1), Class IN (1), TTL 120, RDLEN 4, 93.184.216.34
        resp.extend_from_slice(&[0xC0, 0x0C]);
        resp.extend_from_slice(&1u16.to_be_bytes());
        resp.extend_from_slice(&1u16.to_be_bytes());
        resp.extend_from_slice(&120u32.to_be_bytes());
        resp.extend_from_slice(&4u16.to_be_bytes());
        resp.extend_from_slice(&[93, 184, 216, 34]);

        // Answer 2: pointer to offset 12 (0xC00C), Type AAAA (28), Class IN (1), TTL 60, RDLEN 16
        resp.extend_from_slice(&[0xC0, 0x0C]);
        resp.extend_from_slice(&28u16.to_be_bytes());
        resp.extend_from_slice(&1u16.to_be_bytes());
        resp.extend_from_slice(&60u32.to_be_bytes());
        resp.extend_from_slice(&16u16.to_be_bytes());
        let v6: Ipv6Addr = "2606:2800:220:1:248:1893:25c8:1946".parse().unwrap();
        resp.extend_from_slice(&v6.octets());

        let (ips, min_ttl) = decode_dns_response(&resp, Some(0x1234)).unwrap();
        assert_eq!(min_ttl, 60);
        assert_eq!(
            ips,
            vec![
                IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)),
                IpAddr::V6(v6),
            ]
        );
    }

    #[test]
    fn cache_expires_entries_after_ttl() {
        let cache = DnsCache::new();
        let t0 = Instant::now();
        let ip = vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))];
        cache.insert_exact_at("Example.COM.", ip.clone(), Duration::from_secs(10), t0);

        assert_eq!(cache.get_at("example.com", t0 + Duration::from_secs(5)), Some(ip));
        assert_eq!(cache.get_at("example.com", t0 + Duration::from_secs(10)), None);
        assert_eq!(cache.get_at("example.com", t0 + Duration::from_secs(15)), None);
    }
}
