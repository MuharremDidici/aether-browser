use std::collections::{HashMap, HashSet};
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio_rustls::TlsConnector;

use crate::security::{
    is_blocked_ip, is_lan_or_local_host, is_valid_hostname, validate_custom_doh_url,
};

pub const DNS_RECORD_TYPE_A: u16 = 1;
pub const DNS_RECORD_TYPE_CNAME: u16 = 5;
pub const DNS_RECORD_TYPE_AAAA: u16 = 28;
const DNS_CLASS_IN: u16 = 1;

const DOH_IO_TIMEOUT: Duration = Duration::from_secs(6);
const DOH_STAGGER_DELAY: Duration = Duration::from_millis(250);
const MAX_DOH_RESPONSE_BYTES: usize = 64 * 1024;
const MAX_DNS_CACHE_ENTRIES: usize = 2048;
const MIN_CACHE_TTL_SECS: u32 = 30;
const MAX_CACHE_TTL_SECS: u32 = 3600;
const DOH_POOL_MAX_IDLE_PER_ENDPOINT: usize = 4;
const DOH_POOL_IDLE_TTL: Duration = Duration::from_secs(45);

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
    pub raw_custom_url: String,
}

impl DohEndpoint {
    /// Resolves a configured provider name + optional custom URL into a strict DoH endpoint
    /// with hardcoded dual-stack bootstrap IPs (IPv4 primary, IPv6 fallback) for built-in providers.
    pub fn from_config(provider: &str, custom_url: &str) -> Result<Self, DohError> {
        let normalized = provider.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "quad9" => Ok(Self::quad9()),
            "google" => Ok(Self::google()),
            "mullvad" => Ok(Self {
                provider_id: "mullvad".into(),
                hostname: "dns.mullvad.net".into(),
                port: 443,
                path: "/dns-query".into(),
                bootstrap_ips: vec![
                    IpAddr::V4(Ipv4Addr::new(194, 242, 2, 2)),
                    IpAddr::V6(Ipv6Addr::new(0x2a07, 0xe340, 0, 0, 0, 0, 0, 0x0002)),
                ],
                raw_custom_url: String::new(),
            }),
            "adguard" => Ok(Self {
                provider_id: "adguard".into(),
                hostname: "dns.adguard-dns.com".into(),
                port: 443,
                path: "/dns-query".into(),
                bootstrap_ips: vec![
                    IpAddr::V4(Ipv4Addr::new(94, 140, 14, 14)),
                    IpAddr::V4(Ipv4Addr::new(94, 140, 15, 15)),
                    IpAddr::V6(Ipv6Addr::new(0x2a10, 0x50c0, 0, 0, 0, 0, 0x0ad1, 0x00ff)),
                    IpAddr::V6(Ipv6Addr::new(0x2a10, 0x50c0, 0, 0, 0, 0, 0x0ad2, 0x00ff)),
                ],
                raw_custom_url: String::new(),
            }),
            "nextdns" => Ok(Self {
                provider_id: "nextdns".into(),
                hostname: "dns.nextdns.io".into(),
                port: 443,
                path: "/dns-query".into(),
                bootstrap_ips: vec![
                    IpAddr::V4(Ipv4Addr::new(45, 90, 28, 0)),
                    IpAddr::V4(Ipv4Addr::new(45, 90, 30, 0)),
                    IpAddr::V6(Ipv6Addr::new(0x2a07, 0xa8c0, 0, 0, 0, 0, 0, 0)),
                    IpAddr::V6(Ipv6Addr::new(0x2a07, 0xa8c1, 0, 0, 0, 0, 0, 0)),
                ],
                raw_custom_url: String::new(),
            }),
            "custom" => {
                let trimmed_raw = custom_url.trim();
                let _ = validate_custom_doh_url(trimmed_raw)
                    .map_err(|e| DohError::InvalidProviderUrl(e.to_string()))?;
                let stripped_template = trimmed_raw.trim_end_matches("{?dns}");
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
                    raw_custom_url: stripped_template.to_string(),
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
                IpAddr::V6(Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111)),
                IpAddr::V6(Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1001)),
            ],
            raw_custom_url: String::new(),
        }
    }

    pub fn quad9() -> Self {
        Self {
            provider_id: "quad9".into(),
            hostname: "dns.quad9.net".into(),
            port: 443,
            path: "/dns-query".into(),
            bootstrap_ips: vec![
                IpAddr::V4(Ipv4Addr::new(9, 9, 9, 9)),
                IpAddr::V4(Ipv4Addr::new(149, 112, 112, 112)),
                IpAddr::V6(Ipv6Addr::new(0x2620, 0x00fe, 0, 0, 0, 0, 0, 0x00fe)),
                IpAddr::V6(Ipv6Addr::new(0x2620, 0x00fe, 0, 0, 0, 0, 0, 0x0009)),
            ],
            raw_custom_url: String::new(),
        }
    }

    pub fn google() -> Self {
        Self {
            provider_id: "google".into(),
            hostname: "dns.google".into(),
            port: 443,
            path: "/dns-query".into(),
            bootstrap_ips: vec![
                IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)),
                IpAddr::V4(Ipv4Addr::new(8, 8, 4, 4)),
                IpAddr::V6(Ipv6Addr::new(0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8888)),
                IpAddr::V6(Ipv6Addr::new(0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8844)),
            ],
            raw_custom_url: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DohStatsSnapshot {
    pub queries_total: u64,
    pub cache_hits: u64,
    pub last_latency_ms: Option<u64>,
    pub cache_entries: usize,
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

    pub fn len(&self) -> usize {
        self.entries.read().map(|g| g.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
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
            if guard.len() >= MAX_DNS_CACHE_ENTRIES && !guard.contains_key(&key) {
                guard.retain(|_, v| v.expires_at > now);
                if guard.len() >= MAX_DNS_CACHE_ENTRIES {
                    let evict_n = (guard.len() / 10).max(1);
                    let mut oldest: Vec<(Instant, String)> = guard
                        .iter()
                        .map(|(k, v)| (v.expires_at, k.clone()))
                        .collect();
                    oldest.sort_by_key(|(exp, _)| *exp);
                    for (_, old_key) in oldest.into_iter().take(evict_n) {
                        guard.remove(&old_key);
                    }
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

/// Returns a cached strict `rustls` TLS connector using `ring` and Mozilla `webpki-roots`.
/// Certificate and SNI hostname verification are ALWAYS enabled.
pub fn build_strict_tls_connector() -> TlsConnector {
    static CONNECTOR: OnceLock<TlsConnector> = OnceLock::new();
    CONNECTOR
        .get_or_init(|| {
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
        })
        .clone()
}

type InFlightOutcome = Option<Result<Vec<IpAddr>, DohError>>;
type InFlightKey = (u64, String);
type InFlightDnsMap = HashMap<InFlightKey, watch::Receiver<InFlightOutcome>>;

/// RAII guard that guarantees in-flight coalescing entries are ALWAYS removed on completion or
/// cancellation so aborted proxy tasks can never leak zombie map entries.
struct InFlightGuard<'a> {
    map: &'a Mutex<InFlightDnsMap>,
    key: InFlightKey,
    tx: Option<watch::Sender<InFlightOutcome>>,
}

impl<'a> InFlightGuard<'a> {
    fn finish(mut self, outcome: Result<Vec<IpAddr>, DohError>) {
        if let Ok(mut guard) = self.map.lock() {
            guard.remove(&self.key);
        }
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Some(outcome));
        }
    }
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        if self.tx.is_some() {
            if let Ok(mut guard) = self.map.lock() {
                guard.remove(&self.key);
            }
            // Dropping `self.tx` notifies any waiting tasks cleanly via `changed().await == Err`.
            self.tx = None;
        }
    }
}

type DohPoolKey = (IpAddr, u16, String);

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

    fn take_at(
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

    fn put_at(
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

/// Thread-safe DoH resolver with hardcoded dual-stack bootstrap IPs, strict TLS verification,
/// persistent HTTP/1.1 keep-alive TLS pooling, TTL cache, provider-generation isolation,
/// cancel-safe request coalescing, and telemetry.
pub struct DohResolver {
    endpoint: RwLock<DohEndpoint>,
    cache: DnsCache,
    bootstrap_cache: DnsCache,
    tls: TlsConnector,
    conn_pool: DohConnPool,
    next_tx_id: AtomicU16,
    enabled: AtomicBool,
    provider_generation: AtomicU64,
    in_flight: Mutex<InFlightDnsMap>,
    queries_total: AtomicU64,
    cache_hits: AtomicU64,
    last_latency_ms: AtomicU64,
}

impl DohResolver {
    pub fn new(provider: &str, custom_url: &str) -> Self {
        let endpoint = DohEndpoint::from_config(provider, custom_url)
            .unwrap_or_else(|_| DohEndpoint::cloudflare());
        Self {
            endpoint: RwLock::new(endpoint),
            cache: DnsCache::new(),
            bootstrap_cache: DnsCache::new(),
            tls: build_strict_tls_connector(),
            conn_pool: DohConnPool::new(),
            next_tx_id: AtomicU16::new(1),
            enabled: AtomicBool::new(true),
            provider_generation: AtomicU64::new(1),
            in_flight: Mutex::new(HashMap::new()),
            queries_total: AtomicU64::new(0),
            cache_hits: AtomicU64::new(0),
            last_latency_ms: AtomicU64::new(u64::MAX),
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Release);
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    pub fn provider_id(&self) -> String {
        self.endpoint
            .read()
            .map(|e| e.provider_id.clone())
            .unwrap_or_else(|_| "cloudflare".into())
    }

    pub fn custom_url(&self) -> String {
        self.endpoint
            .read()
            .map(|e| e.raw_custom_url.clone())
            .unwrap_or_default()
    }

    pub fn stats_snapshot(&self) -> DohStatsSnapshot {
        let raw_ms = self.last_latency_ms.load(Ordering::Relaxed);
        DohStatsSnapshot {
            queries_total: self.queries_total.load(Ordering::Relaxed),
            cache_hits: self.cache_hits.load(Ordering::Relaxed),
            last_latency_ms: if raw_ms == u64::MAX {
                None
            } else {
                Some(raw_ms)
            },
            cache_entries: self.cache.len(),
        }
    }

    pub fn flush_cache(&self) {
        self.provider_generation.fetch_add(1, Ordering::AcqRel);
        self.cache.clear();
    }

    pub fn update_provider(&self, provider: &str, custom_url: &str) -> Result<(), DohError> {
        let next = DohEndpoint::from_config(provider, custom_url)?;
        if let Ok(mut guard) = self.endpoint.write() {
            *guard = next;
        }
        self.provider_generation.fetch_add(1, Ordering::AcqRel);
        self.cache.clear();
        self.bootstrap_cache.clear();
        self.conn_pool.clear();
        Ok(())
    }

    /// Resolves `host` to IP addresses via Bootstrapped DoH (bypassing DoH for IP literals & localhost).
    pub async fn resolve_host(&self, host: &str) -> Result<Vec<IpAddr>, DohError> {
        let trimmed = host.trim().trim_start_matches('[').trim_end_matches(']');

        if let Ok(ip) = trimmed.parse::<IpAddr>() {
            return Ok(vec![ip]);
        }

        let normalized = normalize_dns_key(trimmed);
        if normalized == "localhost" || normalized.ends_with(".localhost") {
            return Ok(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]);
        }

        if !is_valid_hostname(&normalized) {
            return Err(DohError::InvalidHost("malformed hostname".into()));
        }
        if is_lan_or_local_host(&normalized) || normalized.ends_with(".onion") {
            return Err(DohError::InvalidHost(
                "local/LAN or onion hostnames must not be sent to DoH".into(),
            ));
        }

        self.queries_total.fetch_add(1, Ordering::Relaxed);

        if let Some(cached) = self.cache.get(&normalized) {
            self.cache_hits.fetch_add(1, Ordering::Relaxed);
            return Ok(cached);
        }

        let gen_before = self.provider_generation.load(Ordering::Acquire);
        let in_flight_key = (gen_before, normalized.clone());

        // Coalesce concurrent DoH lookups for the same `(provider_generation, hostname)` with
        // cancel-safe RAII cleanup and owner re-election if the active owner is cancelled.
        let owner_guard = loop {
            let mut maybe_waiter = None;
            let mut candidate_owner = None;
            {
                if let Ok(mut map) = self.in_flight.lock() {
                    if let Some(rx) = map.get(&in_flight_key) {
                        maybe_waiter = Some(rx.clone());
                    } else {
                        let (tx, rx) = watch::channel(None);
                        map.insert(in_flight_key.clone(), rx);
                        candidate_owner = Some(InFlightGuard {
                            map: &self.in_flight,
                            key: in_flight_key.clone(),
                            tx: Some(tx),
                        });
                    }
                }
            }
            if let Some(mut rx) = maybe_waiter {
                while rx.borrow().is_none() {
                    if rx.changed().await.is_err() {
                        break;
                    }
                }
                if let Some(res) = rx.borrow().clone() {
                    if res.is_ok() {
                        self.cache_hits.fetch_add(1, Ordering::Relaxed);
                    }
                    return res;
                }
                // Previous owner was cancelled before finishing; check cache before re-electing one owner.
                if let Some(cached) = self.cache.get(&normalized) {
                    self.cache_hits.fetch_add(1, Ordering::Relaxed);
                    return Ok(cached);
                }
                continue;
            }
            break candidate_owner;
        };

        let endpoint = self
            .endpoint
            .read()
            .map_err(|_| DohError::Transport("resolver lock poisoned".into()))?
            .clone();

        let started = Instant::now();
        let outcome = match self.resolve_uncached(&endpoint, &normalized).await {
            Ok((ips, min_ttl)) => {
                let ms = started.elapsed().as_millis() as u64;
                self.last_latency_ms.store(ms, Ordering::Relaxed);
                // Only populate cache if the DoH provider wasn't switched mid-flight.
                if self.provider_generation.load(Ordering::Acquire) == gen_before {
                    self.cache.insert(&normalized, ips.clone(), min_ttl);
                }
                Ok(ips)
            }
            Err(e) => Err(e),
        };

        if let Some(guard) = owner_guard {
            guard.finish(outcome.clone());
        }
        outcome
    }

    /// Performs an uncached DoH query to verify DoH connectivity & TLS verification, returning latency in ms.
    pub async fn health_check(&self) -> Result<u64, DohError> {
        let endpoint = self
            .endpoint
            .read()
            .map_err(|_| DohError::Transport("resolver lock poisoned".into()))?
            .clone();
        let started = Instant::now();
        let (ips, _) = self.resolve_uncached(&endpoint, "example.com").await?;
        if ips.is_empty() {
            return Err(DohError::NoRecords);
        }
        let ms = started.elapsed().as_millis() as u64;
        self.last_latency_ms.store(ms, Ordering::Relaxed);
        Ok(ms)
    }

    async fn resolve_uncached(
        &self,
        endpoint: &DohEndpoint,
        host: &str,
    ) -> Result<(Vec<IpAddr>, u32), DohError> {
        let bootstrap_ips = self.resolve_bootstrap_ips(endpoint).await?;

        let effective = DohEndpoint {
            bootstrap_ips,
            ..endpoint.clone()
        };
        self.query_endpoint_ips(&effective, host).await
    }

    /// Resolves and caches custom DoH server IPs with multi-provider encrypted bootstrap fallback
    /// (Cloudflare -> Quad9 -> Google), rejecting private/loopback/metadata DNS rebinding results.
    async fn resolve_bootstrap_ips(&self, endpoint: &DohEndpoint) -> Result<Vec<IpAddr>, DohError> {
        if !endpoint.bootstrap_ips.is_empty() {
            return Ok(endpoint.bootstrap_ips.clone());
        }

        for cached in [
            self.bootstrap_cache.get(&endpoint.hostname),
            self.cache.get(&endpoint.hostname),
        ]
        .into_iter()
        .flatten()
        {
            let public_ips: Vec<IpAddr> = cached
                .into_iter()
                .filter(|ip| !is_blocked_ip(*ip))
                .collect();
            if !public_ips.is_empty() {
                return Ok(public_ips);
            }
        }

        let bootstrap_providers = [
            DohEndpoint::cloudflare(),
            DohEndpoint::quad9(),
            DohEndpoint::google(),
        ];
        let mut last_err = DohError::Transport("custom DoH bootstrap failed".into());

        for provider in &bootstrap_providers {
            match Box::pin(self.query_endpoint_ips(provider, &endpoint.hostname)).await {
                Ok((resolved, ttl)) => {
                    let public_ips: Vec<IpAddr> = resolved
                        .into_iter()
                        .filter(|ip| !is_blocked_ip(*ip))
                        .collect();
                    if public_ips.is_empty() {
                        return Err(DohError::InvalidProviderUrl(
                            "custom DoH hostname resolved only to private/blocked IPs".into(),
                        ));
                    }
                    self.bootstrap_cache
                        .insert(&endpoint.hostname, public_ips.clone(), ttl);
                    return Ok(public_ips);
                }
                Err(err) => {
                    last_err = err;
                }
            }
        }

        Err(last_err)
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

        let mut v4_out = Vec::new();
        let mut v6_out = Vec::new();
        let mut min_ttl = u32::MAX;
        let mut last_err: Option<DohError> = None;

        match res_a {
            Ok((v4_ips, ttl)) => {
                if !v4_ips.is_empty() {
                    min_ttl = min_ttl.min(ttl);
                    v4_out.extend(v4_ips);
                }
            }
            Err(e) => last_err = Some(e),
        }

        match res_aaaa {
            Ok((v6_ips, ttl)) => {
                if !v6_ips.is_empty() {
                    min_ttl = min_ttl.min(ttl);
                    v6_out.extend(v6_ips);
                }
            }
            Err(e) => {
                if last_err.is_none() {
                    last_err = Some(e);
                }
            }
        }

        // Order IPv4 first, followed by IPv6; Happy Eyeballs in proxy.rs interleaves & races them.
        let mut ips = Vec::with_capacity(v4_out.len() + v6_out.len());
        ips.extend(v4_out);
        ips.extend(v6_out);

        filter_endpoint_ips(&endpoint.provider_id, &mut ips);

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
        if endpoint.bootstrap_ips.is_empty() {
            return Err(DohError::Transport("no DoH bootstrap IPs available".into()));
        }

        // Fast single-IP path
        if endpoint.bootstrap_ips.len() == 1 {
            let ip = endpoint.bootstrap_ips[0];
            let wire_resp = self
                .send_doh_with_fallback(
                    ip,
                    endpoint.port,
                    &endpoint.hostname,
                    &endpoint.path,
                    &wire_query,
                )
                .await?;
            return decode_dns_response_doh(&wire_resp, tx_id, host);
        }

        // Staggered dual-stack racing across bootstrap IPs (250ms stagger so primary wins normally
        // while blackholed/blocked primary IPs fail over rapidly).
        let mut set: JoinSet<Result<(Vec<IpAddr>, u32), DohError>> = JoinSet::new();
        let mut idx = 0usize;
        let ips = endpoint.bootstrap_ips.clone();
        let mut last_err = DohError::Transport("DoH query failed".into());

        loop {
            if idx < ips.len() {
                let ip = ips[idx];
                idx += 1;
                let tls = self.tls.clone();
                let pool = self.conn_pool.clone();
                let port = endpoint.port;
                let sni = endpoint.hostname.clone();
                let path = endpoint.path.clone();
                let q = wire_query.clone();
                let host_owned = host.to_string();
                set.spawn(async move {
                    let wire_resp =
                        send_doh_with_fallback_inner(&tls, &pool, ip, port, &sni, &path, &q)
                            .await?;
                    decode_dns_response_doh(&wire_resp, tx_id, &host_owned)
                });
            }

            if idx < ips.len() {
                tokio::select! {
                    maybe_res = set.join_next() => {
                        match maybe_res {
                            Some(Ok(Ok(ans))) => {
                                set.abort_all();
                                return Ok(ans);
                            }
                            Some(Ok(Err(err))) => last_err = err,
                            Some(Err(_)) => {}
                            None => break,
                        }
                    }
                    _ = tokio::time::sleep(DOH_STAGGER_DELAY) => {}
                }
            } else {
                match set.join_next().await {
                    Some(Ok(Ok(ans))) => {
                        set.abort_all();
                        return Ok(ans);
                    }
                    Some(Ok(Err(err))) => last_err = err,
                    Some(Err(_)) => {}
                    None => break,
                }
            }
        }

        Err(last_err)
    }

    async fn send_doh_with_fallback(
        &self,
        bootstrap_ip: IpAddr,
        port: u16,
        sni_host: &str,
        path: &str,
        dns_wire: &[u8],
    ) -> Result<Vec<u8>, DohError> {
        send_doh_with_fallback_inner(
            &self.tls,
            &self.conn_pool,
            bootstrap_ip,
            port,
            sni_host,
            path,
            dns_wire,
        )
        .await
    }
}

async fn send_doh_with_fallback_inner(
    tls: &TlsConnector,
    pool: &DohConnPool,
    bootstrap_ip: IpAddr,
    port: u16,
    sni_host: &str,
    path: &str,
    dns_wire: &[u8],
) -> Result<Vec<u8>, DohError> {
    match send_doh_http_request(
        tls,
        pool,
        bootstrap_ip,
        port,
        sni_host,
        path,
        dns_wire,
        false,
    )
    .await
    {
        Ok(resp) => Ok(resp),
        Err(DohError::HttpStatus(405 | 415 | 501)) => {
            // Automatic RFC 8484 GET ?dns=<base64url> fallback for GET-only custom DoH servers.
            send_doh_http_request(
                tls,
                pool,
                bootstrap_ip,
                port,
                sni_host,
                path,
                dns_wire,
                true,
            )
            .await
        }
        Err(e) => Err(e),
    }
}

enum DohAttemptError {
    StalePooledStream,
    Fatal(DohError),
}

async fn connect_doh_tls_stream(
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

#[allow(clippy::too_many_arguments)]
async fn send_doh_http_request(
    tls: &TlsConnector,
    pool: &DohConnPool,
    bootstrap_ip: IpAddr,
    port: u16,
    sni_host: &str,
    path: &str,
    dns_wire: &[u8],
    use_get: bool,
) -> Result<Vec<u8>, DohError> {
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
enum HttpBodyFraming {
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

fn inspect_http_framing(header_bytes: &[u8]) -> Result<HttpBodyFraming, DohError> {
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
                let len = val_lc
                    .parse::<usize>()
                    .map_err(|_| DohError::Transport("invalid DoH Content-Length".into()))?;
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
        .and_then(|s| s.parse().ok())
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
                    let size_hex = size_line.split(';').next().unwrap_or("").trim();
                    let size = usize::from_str_radix(size_hex, 16)
                        .map_err(|_| DohError::Transport("invalid hex chunk size".into()))?;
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
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16)
            .map_err(|_| DohError::Transport("invalid hex chunk size".into()))?;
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

fn base64url_encode_no_pad(input: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(input)
}

/// Filters private/loopback/link-local/CGNAT/metadata IPs from answers returned by ALL DoH
/// endpoints (both built-in and custom providers) so public hostnames cannot rebind to local/LAN IPs.
fn filter_endpoint_ips(_provider_id: &str, ips: &mut Vec<IpAddr>) {
    ips.retain(|ip| !is_blocked_ip(*ip));
}

/// Decodes a DoH wire response accepting either the echoed `tx_id` or `0` (RFC 8484 §4.1),
/// validating answer RR names against `expected_host` and its CNAME chain.
fn decode_dns_response_doh(
    packet: &[u8],
    expected_tx_id: u16,
    expected_host: &str,
) -> Result<(Vec<IpAddr>, u32), DohError> {
    let tx_id = if packet.len() >= 2 && u16::from_be_bytes([packet[0], packet[1]]) == 0 {
        Some(0)
    } else {
        Some(expected_tx_id)
    };
    decode_dns_response_for_host(packet, tx_id, Some(expected_host))
}

/// Encodes an RFC 1035 DNS wire query for `(host, record_type)` with recursion desired (RD=1).
pub fn encode_dns_query(host: &str, record_type: u16, tx_id: u16) -> Result<Vec<u8>, DohError> {
    let trimmed = host.trim().trim_end_matches('.');
    if !is_valid_hostname(trimmed) {
        return Err(DohError::InvalidHost(
            "invalid hostname for DNS query".into(),
        ));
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

/// Decodes an RFC 1035 DNS wire response, validating answer RR names against the queried
/// domain (and any CNAME chain) and extracting `A` and `AAAA` IP addresses and the minimum TTL.
pub fn decode_dns_response(
    packet: &[u8],
    expected_tx_id: Option<u16>,
) -> Result<(Vec<IpAddr>, u32), DohError> {
    decode_dns_response_for_host(packet, expected_tx_id, None)
}

struct ParsedAnswer {
    owner: String,
    rtype: u16,
    rclass: u16,
    ttl: u32,
    rdata_start: usize,
    rdata_len: usize,
    cname_target: Option<String>,
}

fn decode_dns_response_for_host(
    packet: &[u8],
    expected_tx_id: Option<u16>,
    expected_host: Option<&str>,
) -> Result<(Vec<IpAddr>, u32), DohError> {
    if packet.len() < 12 {
        return Err(DohError::WireFormat(
            "DNS response shorter than 12 bytes".into(),
        ));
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

    let mut allowed_names: HashSet<String> = HashSet::new();
    let expected_norm = expected_host.map(normalize_dns_key);
    if let Some(ref exp) = expected_norm {
        allowed_names.insert(exp.clone());
    } else if qdcount == 0 {
        return Err(DohError::WireFormat(
            "DNS response missing question section".into(),
        ));
    }

    let mut pos = 12usize;
    for _ in 0..qdcount {
        let (qname, next_pos) = read_dns_name(packet, pos)?;
        pos = next_pos;
        if pos + 4 > packet.len() {
            return Err(DohError::WireFormat("truncated DNS question".into()));
        }
        pos += 4; // QTYPE + QCLASS
        if let Some(ref exp) = expected_norm {
            if &qname != exp {
                return Err(DohError::WireFormat("DNS question name mismatch".into()));
            }
        } else {
            allowed_names.insert(qname);
        }
    }

    let mut answers = Vec::with_capacity(ancount);
    for _ in 0..ancount {
        let (owner, next_pos) = read_dns_name(packet, pos)?;
        pos = next_pos;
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
        let rdata_start = pos;
        pos += rdlength;

        let cname_target = if rclass == DNS_CLASS_IN && rtype == DNS_RECORD_TYPE_CNAME {
            let (target, end_pos) = read_dns_name(packet, rdata_start)?;
            if end_pos > rdata_start + rdlength {
                return Err(DohError::WireFormat(
                    "DNS CNAME RDATA overflows record length".into(),
                ));
            }
            Some(target)
        } else {
            None
        };

        answers.push(ParsedAnswer {
            owner,
            rtype,
            rclass,
            ttl,
            rdata_start,
            rdata_len: rdlength,
            cname_target,
        });
    }

    // Follow valid CNAME chains rooted at the queried domain (handles out-of-order CNAMEs).
    for _ in 0..answers.len() {
        let mut grew = false;
        for ans in &answers {
            if let Some(ref target) = ans.cname_target {
                if allowed_names.contains(&ans.owner) && allowed_names.insert(target.clone()) {
                    grew = true;
                }
            }
        }
        if !grew {
            break;
        }
    }

    let mut ips = Vec::new();
    let mut min_ttl = u32::MAX;

    for ans in &answers {
        if ans.rclass == DNS_CLASS_IN {
            let rdata = &packet[ans.rdata_start..ans.rdata_start + ans.rdata_len];
            match ans.rtype {
                DNS_RECORD_TYPE_A if ans.rdata_len == 4 => {
                    if !allowed_names.contains(&ans.owner) {
                        return Err(DohError::WireFormat(
                            "DNS answer RR name does not match queried domain".into(),
                        ));
                    }
                    ips.push(IpAddr::V4(Ipv4Addr::new(
                        rdata[0], rdata[1], rdata[2], rdata[3],
                    )));
                    min_ttl = min_ttl.min(ans.ttl);
                }
                DNS_RECORD_TYPE_AAAA if ans.rdata_len == 16 => {
                    if !allowed_names.contains(&ans.owner) {
                        return Err(DohError::WireFormat(
                            "DNS answer RR name does not match queried domain".into(),
                        ));
                    }
                    let mut octets = [0u8; 16];
                    octets.copy_from_slice(rdata);
                    ips.push(IpAddr::V6(Ipv6Addr::from(octets)));
                    min_ttl = min_ttl.min(ans.ttl);
                }
                DNS_RECORD_TYPE_CNAME if !allowed_names.contains(&ans.owner) => {
                    return Err(DohError::WireFormat(
                        "DNS CNAME RR name does not match queried domain".into(),
                    ));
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

fn read_dns_name(packet: &[u8], mut pos: usize) -> Result<(String, usize), DohError> {
    let mut labels: Vec<String> = Vec::new();
    let mut end_pos: Option<usize> = None;
    let mut jumps = 0u8;

    loop {
        if pos >= packet.len() {
            return Err(DohError::WireFormat("DNS name out of bounds".into()));
        }
        let len = packet[pos];
        if (len & 0xC0) == 0xC0 {
            if pos + 1 >= packet.len() {
                return Err(DohError::WireFormat(
                    "truncated DNS compression pointer".into(),
                ));
            }
            let ptr = (((len & 0x3F) as usize) << 8) | (packet[pos + 1] as usize);
            if ptr >= packet.len() {
                return Err(DohError::WireFormat(
                    "DNS compression pointer out of bounds".into(),
                ));
            }
            if end_pos.is_none() {
                end_pos = Some(pos + 2);
            }
            jumps += 1;
            if jumps > 16 {
                return Err(DohError::WireFormat("DNS compression pointer loop".into()));
            }
            pos = ptr;
        } else if (len & 0xC0) != 0 {
            return Err(DohError::WireFormat("invalid DNS label prefix".into()));
        } else if len == 0 {
            let final_pos = end_pos.unwrap_or(pos + 1);
            return Ok((labels.join("."), final_pos));
        } else {
            let label_len = len as usize;
            let start = pos + 1;
            let next = start + label_len;
            if next > packet.len() {
                return Err(DohError::WireFormat("DNS label extends past packet".into()));
            }
            let label_str = std::str::from_utf8(&packet[start..next])
                .map_err(|_| DohError::WireFormat("non-UTF8 DNS label".into()))?
                .to_ascii_lowercase();
            let total_len: usize =
                labels.iter().map(|s| s.len() + 1).sum::<usize>() + label_str.len();
            if total_len > 255 {
                return Err(DohError::WireFormat("DNS name exceeds 255 bytes".into()));
            }
            labels.push(label_str);
            pos = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootstrap_ips_match_hardcoded_providers_including_google_and_ipv6() {
        let cf = DohEndpoint::from_config("cloudflare", "").unwrap();
        assert_eq!(cf.hostname, "cloudflare-dns.com");
        assert!(cf.bootstrap_ips.contains(&"1.1.1.1".parse().unwrap()));
        assert!(cf.bootstrap_ips.contains(&"1.0.0.1".parse().unwrap()));
        assert!(cf
            .bootstrap_ips
            .contains(&"2606:4700:4700::1111".parse().unwrap()));

        let q9 = DohEndpoint::from_config("quad9", "").unwrap();
        assert_eq!(q9.hostname, "dns.quad9.net");
        assert!(q9.bootstrap_ips.contains(&"9.9.9.9".parse().unwrap()));
        assert!(q9
            .bootstrap_ips
            .contains(&"149.112.112.112".parse().unwrap()));

        let gg = DohEndpoint::from_config("google", "").unwrap();
        assert_eq!(gg.provider_id, "google");
        assert_eq!(gg.hostname, "dns.google");
        assert!(gg.bootstrap_ips.contains(&"8.8.8.8".parse().unwrap()));
        assert!(gg.bootstrap_ips.contains(&"8.8.4.4".parse().unwrap()));
        assert!(gg
            .bootstrap_ips
            .contains(&"2001:4860:4860::8888".parse().unwrap()));

        let mv = DohEndpoint::from_config("mullvad", "").unwrap();
        assert!(mv.bootstrap_ips.contains(&"194.242.2.2".parse().unwrap()));

        let ag = DohEndpoint::from_config("adguard", "").unwrap();
        assert!(ag.bootstrap_ips.contains(&"94.140.14.14".parse().unwrap()));
        assert!(ag.bootstrap_ips.contains(&"94.140.15.15".parse().unwrap()));

        let nd = DohEndpoint::from_config("nextdns", "").unwrap();
        assert!(nd.bootstrap_ips.contains(&"45.90.28.0".parse().unwrap()));
        assert!(nd.bootstrap_ips.contains(&"45.90.30.0".parse().unwrap()));

        assert!(DohEndpoint::from_config("custom", "http://insecure.example/dns-query").is_err());
        let custom =
            DohEndpoint::from_config("custom", "https://doh.example.org/dns-query{?dns}").unwrap();
        assert_eq!(custom.hostname, "doh.example.org");
        assert_eq!(custom.path, "/dns-query");
        assert_eq!(custom.raw_custom_url, "https://doh.example.org/dns-query");
    }

    #[test]
    fn encodes_and_decodes_dns_wire_packets_and_base64url() {
        let query = encode_dns_query("example.com", DNS_RECORD_TYPE_A, 0x1234).unwrap();
        assert_eq!(&query[0..2], &[0x12, 0x34]);
        assert_eq!(&query[2..4], &[0x01, 0x00]); // RD=1
                                                 // Question: 7example3com0 + QTYPE(1) + QCLASS(1)
        assert_eq!(&query[12..], b"\x07example\x03com\x00\x00\x01\x00\x01");

        // RFC 4648 base64url no-padding vector
        assert_eq!(base64url_encode_no_pad(b""), "");
        assert_eq!(base64url_encode_no_pad(b"f"), "Zg");
        assert_eq!(base64url_encode_no_pad(b"fo"), "Zm8");
        assert_eq!(base64url_encode_no_pad(b"foo"), "Zm9v");
        assert_eq!(base64url_encode_no_pad(&[0xfb, 0xff]), "-_8");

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
            vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)), IpAddr::V6(v6),]
        );

        // RFC 8484 ID=0 normalization works via decode_dns_response_doh
        let mut resp_zero_id = resp.clone();
        resp_zero_id[0] = 0;
        resp_zero_id[1] = 0;
        let (ips_zero, _) = decode_dns_response_doh(&resp_zero_id, 0x1234, "example.com").unwrap();
        assert_eq!(ips_zero, ips);
    }

    #[test]
    fn cache_expires_entries_after_ttl_and_provider_switch_flushes() {
        let cache = DnsCache::new();
        let t0 = Instant::now();
        let ip = vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))];
        cache.insert_exact_at("Example.COM.", ip.clone(), Duration::from_secs(10), t0);

        assert_eq!(
            cache.get_at("example.com", t0 + Duration::from_secs(5)),
            Some(ip)
        );
        assert_eq!(
            cache.get_at("example.com", t0 + Duration::from_secs(10)),
            None
        );
        assert_eq!(
            cache.get_at("example.com", t0 + Duration::from_secs(15)),
            None
        );

        let resolver = DohResolver::new("cloudflare", "");
        resolver
            .cache
            .insert("cached.example", vec!["1.2.3.4".parse().unwrap()], 120);
        assert_eq!(resolver.stats_snapshot().cache_entries, 1);
        resolver.update_provider("google", "").unwrap();
        assert_eq!(resolver.provider_id(), "google");
        assert_eq!(resolver.stats_snapshot().cache_entries, 0);
    }

    #[test]
    fn in_flight_guard_removes_entry_on_drop_without_finish() {
        let map: Mutex<InFlightDnsMap> = Mutex::new(HashMap::new());
        {
            let (tx, rx) = watch::channel(None);
            let key = (1, "aborted.example".to_string());
            map.lock().unwrap().insert(key.clone(), rx);
            let _guard = InFlightGuard {
                map: &map,
                key,
                tx: Some(tx),
            };
            assert_eq!(map.lock().unwrap().len(), 1);
        }
        assert!(map.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn custom_doh_bootstrap_ips_use_dns_cache_and_filter_blocked_ips() {
        let resolver = DohResolver::new("custom", "https://doh.example.org/dns-query");
        let endpoint =
            DohEndpoint::from_config("custom", "https://doh.example.org/dns-query").unwrap();
        assert!(endpoint.bootstrap_ips.is_empty());

        let expected_ip: IpAddr = "93.184.216.34".parse().unwrap();
        let private_ip: IpAddr = "127.0.0.1".parse().unwrap();
        // Seed DnsCache with both a private IP (must be filtered) and public IP
        resolver
            .cache
            .insert("doh.example.org", vec![private_ip, expected_ip], 120);

        // Must resolve from DnsCache without touching external network
        let resolved = resolver.resolve_bootstrap_ips(&endpoint).await.unwrap();
        assert_eq!(resolved, vec![expected_ip]);
    }

    #[tokio::test]
    async fn resolve_host_rejects_lan_local_and_onion_hostnames() {
        let resolver = DohResolver::new("cloudflare", "");
        for host in [
            "printer.local",
            "router.lan",
            "server.internal",
            "nas.home.arpa",
            "intranet",
            "duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion",
        ] {
            let err = resolver.resolve_host(host).await.unwrap_err();
            assert!(
                matches!(err, DohError::InvalidHost(_)),
                "expected InvalidHost for {host}, got: {err:?}"
            );
        }
    }

    #[test]
    fn decode_dns_response_validates_cname_chain_rejects_mismatched_rr_and_filters_custom() {
        let encode_labels = |name: &str| -> Vec<u8> {
            let mut out = Vec::new();
            for label in name.split('.') {
                out.push(label.len() as u8);
                out.extend_from_slice(label.as_bytes());
            }
            out.push(0);
            out
        };

        // 1. Valid CNAME chain: www.example.com -> edge.cdn.example -> A 93.184.216.34
        let mut cname_resp =
            encode_dns_query("www.example.com", DNS_RECORD_TYPE_A, 0x4242).unwrap();
        cname_resp[2] = 0x81;
        cname_resp[3] = 0x80;
        cname_resp[6..8].copy_from_slice(&2u16.to_be_bytes());
        // Answer 1: www.example.com CNAME edge.cdn.example
        let target_wire = encode_labels("edge.cdn.example");
        cname_resp.extend_from_slice(&[0xC0, 0x0C]);
        cname_resp.extend_from_slice(&DNS_RECORD_TYPE_CNAME.to_be_bytes());
        cname_resp.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
        cname_resp.extend_from_slice(&120u32.to_be_bytes());
        cname_resp.extend_from_slice(&(target_wire.len() as u16).to_be_bytes());
        let cname_rdata_offset = cname_resp.len();
        cname_resp.extend_from_slice(&target_wire);
        // Answer 2: pointer to edge.cdn.example at cname_rdata_offset, A 93.184.216.34
        let ptr = 0xC000u16 | (cname_rdata_offset as u16);
        cname_resp.extend_from_slice(&ptr.to_be_bytes());
        cname_resp.extend_from_slice(&DNS_RECORD_TYPE_A.to_be_bytes());
        cname_resp.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
        cname_resp.extend_from_slice(&90u32.to_be_bytes());
        cname_resp.extend_from_slice(&4u16.to_be_bytes());
        cname_resp.extend_from_slice(&[93, 184, 216, 34]);

        let (ips, ttl) = decode_dns_response(&cname_resp, Some(0x4242)).unwrap();
        assert_eq!(ttl, 90);
        assert_eq!(ips, vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))]);

        // 2. Unrelated answer RR name (attacker.com) must be rejected
        let mut spoofed = encode_dns_query("example.com", DNS_RECORD_TYPE_A, 0x5555).unwrap();
        spoofed[2] = 0x81;
        spoofed[3] = 0x80;
        spoofed[6..8].copy_from_slice(&1u16.to_be_bytes());
        spoofed.extend_from_slice(&encode_labels("attacker.com"));
        spoofed.extend_from_slice(&DNS_RECORD_TYPE_A.to_be_bytes());
        spoofed.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
        spoofed.extend_from_slice(&60u32.to_be_bytes());
        spoofed.extend_from_slice(&4u16.to_be_bytes());
        spoofed.extend_from_slice(&[1, 2, 3, 4]);
        assert!(matches!(
            decode_dns_response(&spoofed, Some(0x5555)),
            Err(DohError::WireFormat(_))
        ));

        // 3. Built-in AND custom DoH endpoints filter blocked IPs from answer set
        for provider in ["cloudflare", "quad9", "google", "custom"] {
            let mut ips = vec![
                "127.0.0.1".parse().unwrap(),
                "10.0.0.1".parse().unwrap(),
                "100.64.0.1".parse().unwrap(),
                "169.254.169.254".parse().unwrap(),
                "93.184.216.34".parse().unwrap(),
            ];
            filter_endpoint_ips(provider, &mut ips);
            assert_eq!(ips, vec!["93.184.216.34".parse::<IpAddr>().unwrap()]);
        }
    }

    #[test]
    fn chunked_decoder_requires_crlf_terminator_and_rejects_conflicting_framing() {
        assert_eq!(
            decode_chunked_body(b"3\r\nabc\r\n0\r\n\r\n").unwrap(),
            b"abc"
        );
        assert_eq!(
            decode_chunked_body(b"3\r\nabc\r\n0\r\nX-Trailer: 1\r\nX-Two: 2\r\n\r\n").unwrap(),
            b"abc"
        );
        assert!(decode_chunked_body(b"3\r\nabcXX0\r\n\r\n").is_err());
        assert!(decode_chunked_body(b"3\r\nabc\r\n0\r\nXX").is_err());
        assert!(decode_chunked_body(b"3\r\nabc\r\n0\r\nInvalidTrailer\r\n\r\n").is_err());
        assert!(inspect_http_framing(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 3"
        )
        .is_err());

        // Incremental tracker validates partial chunks in O(N) without full re-decode
        let full = b"3\r\nabc\r\n2\r\nde\r\n0\r\nX-End: ok\r\n\r\n";
        let mut tracker = IncrementalChunkedTracker::new(MAX_DOH_RESPONSE_BYTES);
        for end in 1..full.len() {
            assert!(!tracker.advance(&full[..end]).unwrap());
        }
        assert!(tracker.advance(full).unwrap());
    }

    fn test_tls_connector_and_acceptor() -> (TlsConnector, tokio_rustls::TlsAcceptor) {
        use base64::Engine as _;
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

        const CA_B64: &str = "MIIBdDCCARqgAwIBAgIUBTHLdfiVm8ilf4p4e++NrUzXFPkwCgYIKoZIzj0EAwIwFzEVMBMGA1UEAwwMQWV0aGVyVGVzdENBMCAXDTI2MTIxNjEwNTUyMVoYDzIwNTQwNTAyMTA1NTIxWjAXMRUwEwYDVQQDDAxBZXRoZXJUZXN0Q0EwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAATw7wEb7BXVHzG4Y/OwKORUbSZBE1FOgIqItFDVUQZQ2oehwDxSnLPvKQAUO6kxUKX9ulvpgaHLr12bydQ6E4rUo0IwQDAPBgNVHRMBAf8EBTADAQH/MA4GA1UdDwEB/wQEAwIBBjAdBgNVHQ4EFgQU3/Daqf0EBSDOE1xS+XgDmxxP45swCgYIKoZIzj0EAwIDSAAwRQIgC6pusi3l/ue0HEuQXTxU8mOSQ7dUr0KB6aLBBd8/FXwCIQD8IANyjhpCpyRZt69J4v1gzKWEmQgPd5jpNjqIrueLtA==";
        const LEAF_B64: &str = "MIIBwjCCAWigAwIBAgIUGD+gJsztbYhgGbwCVyYhfO0ont0wCgYIKoZIzj0EAwIwFzEVMBMGA1UEAwwMQWV0aGVyVGVzdENBMCAXDTI2MTIxNjEwNTUyMloYDzIwNTQwNTAyMTA1NTIyWjAUMRIwEAYDVQQDDAlsb2NhbGhvc3QwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAAT/kUVuBEnoDzFFkeRbqmDaHCS/gSpG4eqPrtd9UTw2WjG5i9OBH+wcWZCjS7tZ3TXmTPuMZvFLANtQnGmApl7wo4GSMIGPMAwGA1UdEwEB/wQCMAAwDgYDVR0PAQH/BAQDAgeAMBMGA1UdJQQMMAoGCCsGAQUFBwMBMBoGA1UdEQQTMBGCCWxvY2FsaG9zdIcEfwAAATAdBgNVHQ4EFgQUTBLsofKgR8tn0IxeghQzC80ES8wwHwYDVR0jBBgwFoAU3/Daqf0EBSDOE1xS+XgDmxxP45swCgYIKoZIzj0EAwIDSAAwRQIgPHZ3oSak4aFxonjyfXGelKVGB0UDtUunSaRgA40T3owCIQDmD29rcn4clV3LRGr0zguK4SU/25F0SedscPGv+tx3hg==";
        const KEY_B64: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg4NhsoMl5EIB6WPprQ0UrIiGgIrG+Wg61iThqxUvvCA+hRANCAAT/kUVuBEnoDzFFkeRbqmDaHCS/gSpG4eqPrtd9UTw2WjG5i9OBH+wcWZCjS7tZ3TXmTPuMZvFLANtQnGmApl7w";

        ensure_rustls_ring_provider();
        let ca_der = base64::engine::general_purpose::STANDARD
            .decode(CA_B64)
            .unwrap();
        let leaf_der = base64::engine::general_purpose::STANDARD
            .decode(LEAF_B64)
            .unwrap();
        let key_der = base64::engine::general_purpose::STANDARD
            .decode(KEY_B64)
            .unwrap();
        let ca_cert = CertificateDer::from(ca_der);
        let leaf_cert = CertificateDer::from(leaf_der);
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_der));

        let server_cfg = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![leaf_cert], key)
        .unwrap();
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server_cfg));

        let mut root_store = rustls::RootCertStore::empty();
        root_store.add(ca_cert).unwrap();
        let client_cfg = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(root_store)
        .with_no_client_auth();
        let connector = TlsConnector::from(Arc::new(client_cfg));

        (connector, acceptor)
    }

    fn make_synthetic_dns_a_response(query: &[u8], ip: [u8; 4]) -> Vec<u8> {
        let mut resp = query.to_vec();
        resp[2] = 0x81;
        resp[3] = 0x80;
        resp[6..8].copy_from_slice(&1u16.to_be_bytes());
        resp.extend_from_slice(&[0xC0, 0x0C]);
        resp.extend_from_slice(&1u16.to_be_bytes());
        resp.extend_from_slice(&1u16.to_be_bytes());
        resp.extend_from_slice(&60u32.to_be_bytes());
        resp.extend_from_slice(&4u16.to_be_bytes());
        resp.extend_from_slice(&ip);
        resp
    }

    async fn read_one_http_request(
        stream: &mut tokio_rustls::server::TlsStream<TcpStream>,
    ) -> Option<(String, Vec<u8>)> {
        let mut buf = Vec::new();
        let mut tmp = [0u8; 2048];
        let header_end = loop {
            let n = stream.read(&mut tmp).await.ok()?;
            if n == 0 {
                return None;
            }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos;
            }
        };
        let headers = std::str::from_utf8(&buf[..header_end]).ok()?.to_string();
        let content_len = headers
            .split("\r\n")
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                if k.trim().eq_ignore_ascii_case("content-length") {
                    v.trim().parse::<usize>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(0);
        let mut body = buf[header_end + 4..].to_vec();
        while body.len() < content_len {
            let n = stream.read(&mut tmp).await.ok()?;
            if n == 0 {
                return None;
            }
            body.extend_from_slice(&tmp[..n]);
        }
        body.truncate(content_len);
        Some((headers, body))
    }

    #[tokio::test]
    async fn doh_conn_pool_reuses_keepalive_and_retries_stale_stream() {
        let (connector, acceptor) = test_tls_connector_and_acceptor();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server_ip: IpAddr = "127.0.0.1".parse().unwrap();

        let tcp_accepts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let tcp_accepts_srv = Arc::clone(&tcp_accepts);

        let srv_handle = tokio::spawn(async move {
            // Connection #1: serves 2 keep-alive requests (1 Content-Length, 1 chunked), then closes abruptly
            let (tcp1, _) = listener.accept().await.unwrap();
            tcp_accepts_srv.fetch_add(1, Ordering::Relaxed);
            let mut tls1 = acceptor.accept(tcp1).await.unwrap();

            // Req 1: Content-Length + Connection: keep-alive
            let (h1, q1) = read_one_http_request(&mut tls1).await.unwrap();
            assert!(h1.to_ascii_lowercase().contains("connection: keep-alive"));
            let r1 = make_synthetic_dns_a_response(&q1, [93, 184, 216, 34]);
            let resp1 = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/dns-message\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
                r1.len()
            );
            tls1.write_all(resp1.as_bytes()).await.unwrap();
            tls1.write_all(&r1).await.unwrap();
            tls1.flush().await.unwrap();

            // Req 2 (same TLS stream!): Chunked + keep-alive
            let (_h2, q2) = read_one_http_request(&mut tls1).await.unwrap();
            let r2 = make_synthetic_dns_a_response(&q2, [93, 184, 216, 35]);
            let chunk_hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/dns-message\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n",
                r2.len()
            );
            tls1.write_all(chunk_hdr.as_bytes()).await.unwrap();
            tls1.write_all(&r2).await.unwrap();
            tls1.write_all(b"\r\n0\r\n\r\n").await.unwrap();
            tls1.flush().await.unwrap();

            // Wait briefly for client to pool tls1, then close tls1 from server side to simulate stale keep-alive
            tokio::time::sleep(Duration::from_millis(30)).await;
            let _ = tls1.shutdown().await;
            drop(tls1);

            // Connection #2: triggered automatically when client discards stale stream & retries
            let (tcp2, _) = listener.accept().await.unwrap();
            tcp_accepts_srv.fetch_add(1, Ordering::Relaxed);
            let mut tls2 = acceptor.accept(tcp2).await.unwrap();
            let (_h3, q3) = read_one_http_request(&mut tls2).await.unwrap();
            let r3 = make_synthetic_dns_a_response(&q3, [93, 184, 216, 36]);
            let resp3 = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/dns-message\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                r3.len()
            );
            tls2.write_all(resp3.as_bytes()).await.unwrap();
            tls2.write_all(&r3).await.unwrap();
            tls2.flush().await.unwrap();
            let _ = tls2.shutdown().await;
        });

        let pool = DohConnPool::new();
        let key: DohPoolKey = (server_ip, port, "localhost".to_string());

        // Query 1 -> opens TCP+TLS #1, returns stream to pool
        let q1 = encode_dns_query("example.com", DNS_RECORD_TYPE_A, 0x1111).unwrap();
        let raw1 = send_doh_http_request(
            &connector,
            &pool,
            server_ip,
            port,
            "localhost",
            "/dns-query",
            &q1,
            false,
        )
        .await
        .unwrap();
        let (ips1, _) = decode_dns_response_doh(&raw1, 0x1111, "example.com").unwrap();
        assert_eq!(ips1, vec!["93.184.216.34".parse::<IpAddr>().unwrap()]);
        assert_eq!(tcp_accepts.load(Ordering::Relaxed), 1);
        assert_eq!(pool.idle_count(&key), 1);

        // Query 2 -> reuses pooled TLS stream #1 (still only 1 TCP accept!)
        let q2 = encode_dns_query("example.com", DNS_RECORD_TYPE_A, 0x2222).unwrap();
        let raw2 = send_doh_http_request(
            &connector,
            &pool,
            server_ip,
            port,
            "localhost",
            "/dns-query",
            &q2,
            false,
        )
        .await
        .unwrap();
        let (ips2, _) = decode_dns_response_doh(&raw2, 0x2222, "example.com").unwrap();
        assert_eq!(ips2, vec!["93.184.216.35".parse::<IpAddr>().unwrap()]);
        assert_eq!(tcp_accepts.load(Ordering::Relaxed), 1);
        assert_eq!(pool.idle_count(&key), 1);

        // Let server close idle stream #1 so it becomes stale
        tokio::time::sleep(Duration::from_millis(80)).await;

        // Query 3 -> takes stale stream, hits close/EOF, transparently retries on TCP+TLS #2!
        // Server responds with `Connection: close` -> NOT returned to pool.
        let q3 = encode_dns_query("example.com", DNS_RECORD_TYPE_A, 0x3333).unwrap();
        let raw3 = send_doh_http_request(
            &connector,
            &pool,
            server_ip,
            port,
            "localhost",
            "/dns-query",
            &q3,
            false,
        )
        .await
        .unwrap();
        let (ips3, _) = decode_dns_response_doh(&raw3, 0x3333, "example.com").unwrap();
        assert_eq!(ips3, vec!["93.184.216.36".parse::<IpAddr>().unwrap()]);
        assert_eq!(tcp_accepts.load(Ordering::Relaxed), 2);
        assert_eq!(pool.idle_count(&key), 0);

        srv_handle.await.unwrap();
    }

    #[tokio::test]
    async fn doh_conn_pool_caps_at_4_idle_and_expires_after_45s() {
        let (connector, acceptor) = test_tls_connector_and_acceptor();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server_ip: IpAddr = "127.0.0.1".parse().unwrap();

        let srv_handle = tokio::spawn(async move {
            for _ in 0..5 {
                let (tcp, _) = listener.accept().await.unwrap();
                let tls = acceptor.accept(tcp).await.unwrap();
                tokio::spawn(async move {
                    let _keep = tls;
                    tokio::time::sleep(Duration::from_secs(2)).await;
                });
            }
        });

        let pool = DohConnPool::new();
        let key: DohPoolKey = (server_ip, port, "localhost".to_string());
        let t0 = Instant::now();

        for _ in 0..5 {
            let s = connect_doh_tls_stream(&connector, server_ip, port, "localhost")
                .await
                .unwrap();
            pool.put_at(key.clone(), s, t0);
        }
        assert_eq!(pool.idle_count_at(&key, t0 + Duration::from_secs(10)), 4);
        assert_eq!(pool.idle_count_at(&key, t0 + Duration::from_secs(45)), 0);
        assert!(pool.take_at(&key, t0 + Duration::from_secs(45)).is_none());

        srv_handle.abort();
    }
}
