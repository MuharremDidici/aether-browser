mod cache;
mod http;
mod query;
mod wire;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_pool;

use std::collections::HashMap;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Instant;

use tokio::sync::watch;
use tokio_rustls::TlsConnector;

use crate::security::{is_lan_or_local_host, is_valid_hostname, validate_custom_doh_url};

use self::cache::normalize_dns_key;
use self::http::DohConnPool;

pub use self::cache::{
    CnameChainCache, DnsCache, EchConfigCache, EchConfigEntry, MAX_CNAME_CACHE_ENTRIES,
    MAX_ECH_CACHE_ENTRIES,
};
pub use self::http::decode_chunked_body;
pub(crate) use self::http::IncrementalChunkedTracker;
pub use self::wire::{
    decode_dns_response, decode_https_svcb_response, encode_dns_query, extract_ech_from_svcb_rdata,
    parse_svcb_rdata, validate_ech_config_list, HttpsSvcRecord, DNS_RECORD_TYPE_A,
    DNS_RECORD_TYPE_AAAA, DNS_RECORD_TYPE_CNAME, DNS_RECORD_TYPE_HTTPS, DNS_RECORD_TYPE_SVCB,
    SVCB_PARAM_ALPN, SVCB_PARAM_ECH, SVCB_PARAM_IPV4HINT, SVCB_PARAM_IPV6HINT,
    SVCB_PARAM_MANDATORY, SVCB_PARAM_NO_DEFAULT_ALPN, SVCB_PARAM_PORT,
};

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
            "" | "cloudflare" => Ok(Self::cloudflare()),
            other => Err(DohError::InvalidProviderUrl(format!(
                "unknown DoH provider '{other}'"
            ))),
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

/// Thread-safe DoH resolver with hardcoded dual-stack bootstrap IPs, strict TLS verification,
/// persistent HTTP/1.1 keep-alive TLS pooling, TTL cache, provider-generation isolation,
/// cancel-safe request coalescing, and telemetry.
///
/// Note: Current transport uses HTTP/1.1 DoH over TLS (RFC 8484). DoH3/DoQ and outbound TLS
/// ECH encryption are not yet wired into transport connectors.
pub struct DohResolver {
    endpoint: RwLock<DohEndpoint>,
    config_error: RwLock<Option<DohError>>,
    cache: DnsCache,
    bootstrap_cache: DnsCache,
    ech_cache: EchConfigCache,
    cname_cache: CnameChainCache,
    tls: TlsConnector,
    conn_pool: DohConnPool,
    tx_id_fallback: AtomicU16,
    enabled: AtomicBool,
    provider_generation: AtomicU64,
    in_flight: Mutex<InFlightDnsMap>,
    queries_total: AtomicU64,
    cache_hits: AtomicU64,
    last_latency_ms: AtomicU64,
}

impl DohResolver {
    /// Creates a validated `DohResolver`, failing closed on unknown provider IDs or invalid custom URLs.
    pub fn try_new(provider: &str, custom_url: &str) -> Result<Self, DohError> {
        let endpoint = DohEndpoint::from_config(provider, custom_url)?;
        Ok(Self {
            endpoint: RwLock::new(endpoint),
            config_error: RwLock::new(None),
            cache: DnsCache::new(),
            bootstrap_cache: DnsCache::new(),
            ech_cache: EchConfigCache::new(),
            cname_cache: CnameChainCache::new(),
            tls: build_strict_tls_connector(),
            conn_pool: DohConnPool::new(),
            tx_id_fallback: AtomicU16::new(1),
            enabled: AtomicBool::new(true),
            provider_generation: AtomicU64::new(1),
            in_flight: Mutex::new(HashMap::new()),
            queries_total: AtomicU64::new(0),
            cache_hits: AtomicU64::new(0),
            last_latency_ms: AtomicU64::new(u64::MAX),
        })
    }

    /// Backwards-compatible constructor that fails closed internally (returning `DohError` on
    /// every lookup) instead of silently falling back to Cloudflare on invalid configuration.
    pub fn new(provider: &str, custom_url: &str) -> Self {
        match DohEndpoint::from_config(provider, custom_url) {
            Ok(endpoint) => Self {
                endpoint: RwLock::new(endpoint),
                config_error: RwLock::new(None),
                cache: DnsCache::new(),
                bootstrap_cache: DnsCache::new(),
                ech_cache: EchConfigCache::new(),
                cname_cache: CnameChainCache::new(),
                tls: build_strict_tls_connector(),
                conn_pool: DohConnPool::new(),
                tx_id_fallback: AtomicU16::new(1),
                enabled: AtomicBool::new(true),
                provider_generation: AtomicU64::new(1),
                in_flight: Mutex::new(HashMap::new()),
                queries_total: AtomicU64::new(0),
                cache_hits: AtomicU64::new(0),
                last_latency_ms: AtomicU64::new(u64::MAX),
            },
            Err(err) => Self {
                endpoint: RwLock::new(DohEndpoint {
                    provider_id: provider.trim().to_ascii_lowercase(),
                    hostname: String::new(),
                    port: 443,
                    path: String::new(),
                    bootstrap_ips: Vec::new(),
                    raw_custom_url: custom_url.trim().to_string(),
                }),
                config_error: RwLock::new(Some(err)),
                cache: DnsCache::new(),
                bootstrap_cache: DnsCache::new(),
                ech_cache: EchConfigCache::new(),
                cname_cache: CnameChainCache::new(),
                tls: build_strict_tls_connector(),
                conn_pool: DohConnPool::new(),
                tx_id_fallback: AtomicU16::new(1),
                enabled: AtomicBool::new(false),
                provider_generation: AtomicU64::new(1),
                in_flight: Mutex::new(HashMap::new()),
                queries_total: AtomicU64::new(0),
                cache_hits: AtomicU64::new(0),
                last_latency_ms: AtomicU64::new(u64::MAX),
            },
        }
    }

    pub(super) fn next_random_tx_id(&self) -> u16 {
        let mut bytes = [0u8; 2];
        if rustls::crypto::ring::default_provider()
            .secure_random
            .fill(&mut bytes)
            .is_ok()
        {
            u16::from_be_bytes(bytes)
        } else {
            self.tx_id_fallback.fetch_add(1, Ordering::Relaxed)
        }
    }

    pub fn ech_cache(&self) -> &EchConfigCache {
        &self.ech_cache
    }

    pub fn cname_cache(&self) -> &CnameChainCache {
        &self.cname_cache
    }

    /// Records a bounded CNAME resolution chain (`[alias1, ..., canonical_target]`) for
    /// downstream `aether-shield` CNAME uncloaking lookups.
    pub fn record_cname_chain(&self, host: &str, chain: Vec<String>, ttl_secs: u32) {
        self.cname_cache.record_chain(host, chain, ttl_secs);
    }

    /// Looks up a cached, non-expired CNAME chain for `host` without performing network I/O.
    pub fn lookup_cname_chain(&self, host: &str) -> Option<Vec<String>> {
        self.cname_cache.lookup_chain(host)
    }

    /// Records a validated `ECHConfigList` entry for `host`.
    pub fn record_ech_config(&self, host: &str, entry: EchConfigEntry, ttl_secs: u32) {
        self.ech_cache.insert(host, entry, ttl_secs);
    }

    /// Looks up a cached, non-expired `ECHConfigList` entry for `host`.
    pub fn lookup_ech_config(&self, host: &str) -> Option<EchConfigEntry> {
        self.ech_cache.get(host)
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
        self.ech_cache.clear();
        self.cname_cache.clear();
    }

    pub fn update_provider(&self, provider: &str, custom_url: &str) -> Result<(), DohError> {
        let next = DohEndpoint::from_config(provider, custom_url)?;
        if let Ok(mut guard) = self.endpoint.write() {
            *guard = next;
        }
        if let Ok(mut err_guard) = self.config_error.write() {
            *err_guard = None;
        }
        self.enabled.store(true, Ordering::Release);
        self.provider_generation.fetch_add(1, Ordering::AcqRel);
        self.cache.clear();
        self.bootstrap_cache.clear();
        self.ech_cache.clear();
        self.cname_cache.clear();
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

        if let Ok(err_guard) = self.config_error.read() {
            if let Some(ref err) = *err_guard {
                return Err(err.clone());
            }
        }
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
        if let Ok(err_guard) = self.config_error.read() {
            if let Some(ref err) = *err_guard {
                return Err(err.clone());
            }
        }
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
}
