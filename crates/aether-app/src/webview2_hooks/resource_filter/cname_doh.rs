//! Async CNAME-cloaking DoH resolution, bounded TTL caches, and strict RFC 1035 wire parser.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{LazyLock, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

static WORKSPACE_PRIVATE_LANE_ACTIVE: AtomicBool = AtomicBool::new(false);
static ACTIVE_LANE_ROUTER: LazyLock<
    Mutex<Option<std::sync::Weak<aether_tunnel::WorkspaceLaneRouter>>>,
> = LazyLock::new(|| Mutex::new(None));

/// Updates whether any workspace currently has an active `Tor` or `CustomProxy` lane,
/// disabling clearnet CNAME DoH probes so workspace-tunneled hostnames never leak over ISP DNS.
pub(crate) fn set_workspace_private_lane_active(active: bool) {
    WORKSPACE_PRIVATE_LANE_ACTIVE.store(active, Ordering::Release);
}

/// Registers a weak handle to the active `WorkspaceLaneRouter` so CNAME DoH checks
/// observe per-workspace `Tor`/`CustomProxy` lane bindings immediately across all callers.
pub(crate) fn bind_cname_doh_lane_router(
    router: Option<std::sync::Weak<aether_tunnel::WorkspaceLaneRouter>>,
) {
    if let Ok(mut guard) = ACTIVE_LANE_ROUTER.lock() {
        *guard = router;
    }
}

const MAX_CNAME_CACHE_ENTRIES: usize = 2048;
pub(super) const CNAME_CACHE_TTL: Duration = Duration::from_secs(300);
const CNAME_NEGATIVE_ERROR_TTL: Duration = Duration::from_secs(60);
const MAX_PENDING_CNAME_LOOKUPS: usize = 256;
const MAX_CNAME_CHAIN_LEN: usize = 8;

/// Bounded TTL cache of resolved DNS CNAME chains (`host -> (chain, expires_at)`),
/// keeping `WebResourceRequested` strictly non-blocking on the WebView2 thread.
#[derive(Debug, Default)]
pub(crate) struct CnameCache {
    entries: RwLock<HashMap<String, (Vec<String>, Instant)>>,
    in_flight: Mutex<HashSet<String>>,
}

impl CnameCache {
    pub(crate) fn lookup_at(&self, host: &str, now: Instant) -> Option<Vec<String>> {
        let key = normalize_lookup_host(host);
        let guard = self.entries.read().ok()?;
        let (chain, expires_at) = guard.get(&key)?;
        if *expires_at > now {
            Some(chain.clone())
        } else {
            None
        }
    }

    pub(crate) fn insert_at(&self, host: &str, chain: Vec<String>, ttl: Duration, now: Instant) {
        let key = normalize_lookup_host(host);
        if key.is_empty() {
            return;
        }
        let clean_chain = sanitize_cname_chain(&key, chain);
        if let Ok(mut guard) = self.entries.write() {
            if guard.len() >= MAX_CNAME_CACHE_ENTRIES && !guard.contains_key(&key) {
                guard.retain(|_, (_, exp)| *exp > now);
                if guard.len() >= MAX_CNAME_CACHE_ENTRIES {
                    let evict_n = (guard.len() / 10).max(1);
                    let mut oldest: Vec<(Instant, String)> = guard
                        .iter()
                        .map(|(k, (_, exp))| (*exp, k.clone()))
                        .collect();
                    oldest.sort_by_key(|(exp, _)| *exp);
                    for (_, old_key) in oldest.into_iter().take(evict_n) {
                        guard.remove(&old_key);
                    }
                }
            }
            guard.insert(key, (clean_chain, now + ttl));
        }
    }

    fn try_mark_in_flight(&self, host: &str) -> bool {
        let key = normalize_lookup_host(host);
        if key.is_empty() {
            return false;
        }
        let Ok(mut guard) = self.in_flight.lock() else {
            return false;
        };
        if guard.len() >= MAX_PENDING_CNAME_LOOKUPS && !guard.contains(&key) {
            return false;
        }
        guard.insert(key)
    }

    fn clear_in_flight(&self, host: &str) {
        let key = normalize_lookup_host(host);
        if let Ok(mut guard) = self.in_flight.lock() {
            guard.remove(&key);
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.read().map(|g| g.len()).unwrap_or(0)
    }

    pub(crate) fn clear(&self) {
        if let Ok(mut guard) = self.entries.write() {
            guard.clear();
        }
        if let Ok(mut guard) = self.in_flight.lock() {
            guard.clear();
        }
    }
}

/// Tracks hosts tagged `should_strip_set_cookie` by CNAME uncloaking so outgoing `Cookie`
/// headers are stripped on subsequent requests to those hosts.
///
/// # WebView2 COM Limitation
/// `ICoreWebView2::WebResourceResponseReceived` exposes read-only response headers, so inbound
/// `Set-Cookie` headers cannot be stripped from CNAME-cloaked tracker responses via COM. In
/// addition, the first request to a newly seen host precedes async DoH completion.
#[derive(Debug, Default)]
pub(crate) struct CloakedCookieHostSet {
    hosts: RwLock<HashMap<String, Instant>>,
}

impl CloakedCookieHostSet {
    pub(crate) fn mark_at(&self, host: &str, ttl: Duration, now: Instant) {
        let key = normalize_lookup_host(host);
        if key.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.hosts.write() {
            if guard.len() >= MAX_CNAME_CACHE_ENTRIES && !guard.contains_key(&key) {
                guard.retain(|_, exp| *exp > now);
                if guard.len() >= MAX_CNAME_CACHE_ENTRIES {
                    let evict_n = (guard.len() / 10).max(1);
                    let mut oldest: Vec<(Instant, String)> =
                        guard.iter().map(|(k, exp)| (*exp, k.clone())).collect();
                    oldest.sort_by_key(|(exp, _)| *exp);
                    for (_, old_key) in oldest.into_iter().take(evict_n) {
                        guard.remove(&old_key);
                    }
                }
            }
            guard.insert(key, now + ttl);
        }
    }

    pub(crate) fn is_marked_at(&self, host: &str, now: Instant) -> bool {
        let key = normalize_lookup_host(host);
        self.hosts
            .read()
            .ok()
            .and_then(|g| g.get(&key).copied())
            .is_some_and(|exp| exp > now)
    }

    pub(crate) fn clear(&self) {
        if let Ok(mut guard) = self.hosts.write() {
            guard.clear();
        }
    }
}

pub(super) static CNAME_CACHE: LazyLock<CnameCache> = LazyLock::new(CnameCache::default);
pub(super) static CLOAKED_COOKIE_HOSTS: LazyLock<CloakedCookieHostSet> =
    LazyLock::new(CloakedCookieHostSet::default);

/// Clears the shared global CNAME resolution and cloaked-cookie host caches.
#[cfg_attr(not(test), allow(dead_code))]
pub fn clear_cname_caches() {
    CNAME_CACHE.clear();
    CLOAKED_COOKIE_HOSTS.clear();
}

struct CnameLookupJob {
    host: String,
    doh_enabled: bool,
    doh_provider: String,
    doh_custom_url: String,
}

static CNAME_WORKER_TX: OnceLock<SyncSender<CnameLookupJob>> = OnceLock::new();

fn normalize_lookup_host(host: &str) -> String {
    host.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

fn sanitize_cname_chain(origin_host: &str, chain: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    seen.insert(origin_host.to_string());
    let mut out = Vec::new();
    for raw in chain {
        let norm = normalize_lookup_host(&raw);
        if norm.is_empty()
            || norm.contains(['/', '?', '#', '@', ' ', ':'])
            || !seen.insert(norm.clone())
        {
            continue;
        }
        out.push(norm);
        if out.len() >= MAX_CNAME_CHAIN_LEN {
            break;
        }
    }
    out
}

pub(crate) fn should_skip_cname_lookup(host: &str) -> bool {
    let norm = normalize_lookup_host(host);
    if norm.is_empty() || norm.len() > 253 || !norm.contains('.') {
        return true;
    }
    if norm.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    if norm == "localhost"
        || norm.ends_with(".localhost")
        || norm.ends_with(".local")
        || norm.ends_with(".lan")
        || norm.ends_with(".internal")
        || norm.ends_with(".home.arpa")
        || norm.ends_with(".onion")
    {
        return true;
    }
    !norm
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
}

pub(crate) fn extract_uri_host(uri: &str) -> Option<String> {
    let parsed = url::Url::parse(uri).ok()?;
    let host = parsed.host_str()?;
    let norm = normalize_lookup_host(host);
    if norm.is_empty() {
        None
    } else {
        Some(norm)
    }
}

fn chain_cname_edges(origin_host: &str, edges: &[(String, String)]) -> Vec<String> {
    let mut cursor = normalize_lookup_host(origin_host);
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    seen.insert(cursor.clone());
    while let Some((_, target)) = edges.iter().find(|(owner, _)| owner == &cursor) {
        if target.is_empty()
            || target.contains(['/', '?', '#', '@', ' ', ':'])
            || !seen.insert(target.clone())
        {
            break;
        }
        chain.push(target.clone());
        cursor = target.clone();
        if chain.len() >= MAX_CNAME_CHAIN_LEN {
            break;
        }
    }
    chain
}

/// Parses a DoH JSON response (`application/dns-json`) into a sanitized CNAME chain,
/// requiring `Status == 0`, `TC != true`, and contiguous owner-name edge chaining from `origin_host`.
pub(crate) fn parse_doh_json_cname_chain(origin_host: &str, json_body: &str) -> Vec<String> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(json_body) else {
        return Vec::new();
    };
    if val.get("Status").and_then(|v| v.as_u64()) != Some(0) {
        return Vec::new();
    }
    if val.get("TC").and_then(|v| v.as_bool()).unwrap_or(false) {
        return Vec::new();
    }
    let Some(answers) = val.get("Answer").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut edges = Vec::new();
    for ans in answers {
        let rr_type = ans.get("type").and_then(|v| v.as_u64()).unwrap_or(0);
        if rr_type == u64::from(aether_tunnel::doh::DNS_RECORD_TYPE_CNAME) {
            if let (Some(owner), Some(target)) = (
                ans.get("name").and_then(|v| v.as_str()),
                ans.get("data").and_then(|v| v.as_str()),
            ) {
                edges.push((normalize_lookup_host(owner), normalize_lookup_host(target)));
            }
        }
    }
    chain_cname_edges(origin_host, &edges)
}

const MAX_DNS_ANSWERS: usize = 256;
const DNS_CLASS_IN: u16 = 1;

/// Reads an RFC 1035 DNS name mirroring `aether_tunnel::doh::wire` strict bounds:
/// backward-only compression pointers, visited-pointer cycle detection, jump cap, and 255-byte limit.
fn read_dns_name(packet: &[u8], start: usize) -> Option<(String, usize)> {
    let mut pos = start;
    let mut labels: Vec<String> = Vec::new();
    let mut end_pos = None;
    let mut visited_ptrs = HashSet::new();
    let mut jumps = 0u8;
    loop {
        if pos >= packet.len() {
            return None;
        }
        let len = packet[pos];
        if (len & 0xC0) == 0xC0 {
            if pos + 1 >= packet.len() {
                return None;
            }
            let ptr = (((len & 0x3F) as usize) << 8) | (packet[pos + 1] as usize);
            if ptr >= pos || ptr >= packet.len() || !visited_ptrs.insert(ptr) {
                return None;
            }
            if end_pos.is_none() {
                end_pos = Some(pos + 2);
            }
            jumps += 1;
            if jumps > 16 {
                return None;
            }
            pos = ptr;
            continue;
        }
        if (len & 0xC0) != 0 {
            return None;
        }
        if len == 0 {
            return Some((labels.join("."), end_pos.unwrap_or(pos + 1)));
        }
        let label_len = len as usize;
        let next = pos.checked_add(1)?.checked_add(label_len)?;
        if next > packet.len() {
            return None;
        }
        let label = std::str::from_utf8(&packet[pos + 1..next])
            .ok()?
            .to_ascii_lowercase();
        let total_len: usize = labels.iter().map(|s| s.len() + 1).sum::<usize>() + label.len();
        if total_len > 255 {
            return None;
        }
        labels.push(label);
        pos = next;
    }
}

/// Decodes CNAME records (`TYPE=5`, `CLASS=IN`) from an RFC 1035 DNS wire response,
/// enforcing `aether_tunnel::doh::wire` safety limits (`TC=1`, `qdcount`, `ancount` cap,
/// question match, RDATA bounds, and cycle detection).
pub(crate) fn parse_dns_wire_cname_chain(
    packet: &[u8],
    expected_tx_id: u16,
    origin_host: &str,
) -> Vec<String> {
    if packet.len() < 12 {
        return Vec::new();
    }
    let tx_id = u16::from_be_bytes([packet[0], packet[1]]);
    if tx_id != expected_tx_id {
        return Vec::new();
    }
    let flags = u16::from_be_bytes([packet[2], packet[3]]);
    // Require QR=1 (response), TC=0 (not truncated), and RCODE=0 (NOERROR).
    if (flags & 0x8000) == 0 || (flags & 0x0200) != 0 || (flags & 0x000F) != 0 {
        return Vec::new();
    }
    let qdcount = u16::from_be_bytes([packet[4], packet[5]]) as usize;
    let ancount = u16::from_be_bytes([packet[6], packet[7]]) as usize;
    if qdcount != 1 || ancount > MAX_DNS_ANSWERS {
        return Vec::new();
    }
    let expected_origin = normalize_lookup_host(origin_host);
    let mut pos = 12usize;
    for _ in 0..qdcount {
        let Some((qname, next)) = read_dns_name(packet, pos) else {
            return Vec::new();
        };
        if next + 4 > packet.len() || normalize_lookup_host(&qname) != expected_origin {
            return Vec::new();
        }
        pos = next + 4;
    }
    let mut edges: Vec<(String, String)> = Vec::new();
    for _ in 0..ancount {
        let Some((owner, next)) = read_dns_name(packet, pos) else {
            break;
        };
        if next + 10 > packet.len() {
            break;
        }
        let rtype = u16::from_be_bytes([packet[next], packet[next + 1]]);
        let rclass = u16::from_be_bytes([packet[next + 2], packet[next + 3]]);
        let rdlen = u16::from_be_bytes([packet[next + 8], packet[next + 9]]) as usize;
        let rdata_start = next + 10;
        let Some(rdata_end) = rdata_start.checked_add(rdlen) else {
            break;
        };
        if rdata_end > packet.len() {
            break;
        }
        if rclass == DNS_CLASS_IN && rtype == aether_tunnel::doh::DNS_RECORD_TYPE_CNAME {
            let Some((target, end_pos)) = read_dns_name(packet, rdata_start) else {
                break;
            };
            if end_pos > rdata_end {
                break;
            }
            edges.push((
                normalize_lookup_host(&owner),
                normalize_lookup_host(&target),
            ));
        }
        pos = rdata_end;
    }
    chain_cname_edges(&expected_origin, &edges)
}

const MAX_DOH_RESPONSE_BYTES: u64 = 65_536;

pub(super) fn random_dns_tx_id() -> u16 {
    let b = uuid::Uuid::new_v4().into_bytes();
    u16::from_ne_bytes([b[0], b[1]])
}

fn read_bounded_utf8_body(resp: ureq::Response, max_bytes: u64) -> Option<String> {
    use std::io::Read;
    let mut buf = Vec::new();
    resp.into_reader()
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() as u64 > max_bytes {
        return None;
    }
    String::from_utf8(buf).ok()
}

pub(super) fn build_blocked_204_headers() -> &'static str {
    "Access-Control-Allow-Origin: *\r\nCache-Control: no-store"
}

pub(crate) fn should_skip_cname_doh_for_proxy() -> bool {
    if crate::translator::is_proxy_or_tor_active()
        || WORKSPACE_PRIVATE_LANE_ACTIVE.load(Ordering::Acquire)
    {
        return true;
    }
    ACTIVE_LANE_ROUTER
        .lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|w| w.upgrade()))
        .is_some_and(|router| router.has_active_tor_or_proxy_lane())
}

/// Pins a `ureq::Agent` strictly to `DohEndpoint::bootstrap_ips` when configured (filtering
/// SSRF-blocked addresses) so built-in DoH providers and IP-literal custom URLs never leak
/// provider hostnames over OS DNS while preserving TLS SNI and certificate verification.
pub(super) struct BootstrapDohResolver {
    expected_host: String,
    port: u16,
    ips: Vec<std::net::IpAddr>,
}

impl BootstrapDohResolver {
    pub(super) fn from_endpoint(endpoint: &aether_tunnel::doh::DohEndpoint) -> Option<Self> {
        let ips: Vec<std::net::IpAddr> = endpoint
            .bootstrap_ips
            .iter()
            .copied()
            .filter(|ip| !aether_core::net::is_ssrf_blocked_ip(*ip))
            .collect();
        if ips.is_empty() {
            return None;
        }
        Some(Self {
            expected_host: normalize_lookup_host(&endpoint.hostname),
            port: endpoint.port,
            ips,
        })
    }
}

impl ureq::Resolver for BootstrapDohResolver {
    fn resolve(&self, netloc: &str) -> std::io::Result<Vec<std::net::SocketAddr>> {
        let host_part = if let Some(rest) = netloc.strip_prefix('[') {
            rest.split(']').next().unwrap_or("")
        } else {
            netloc.rsplit_once(':').map(|(h, _)| h).unwrap_or(netloc)
        };
        if normalize_lookup_host(host_part) != self.expected_host {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Blocked unexpected host for bootstrapped DoH resolver",
            ));
        }
        Ok(self
            .ips
            .iter()
            .copied()
            .map(|ip| std::net::SocketAddr::new(ip, self.port))
            .collect())
    }
}

fn build_doh_agent(endpoint: &aether_tunnel::doh::DohEndpoint) -> ureq::Agent {
    let builder = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(3))
        .timeout_read(Duration::from_secs(3))
        .timeout(Duration::from_secs(4))
        .redirects(0);
    if let Some(bootstrap) = BootstrapDohResolver::from_endpoint(endpoint) {
        builder.resolver(bootstrap).build()
    } else {
        builder
            .resolver(crate::translator::SsrfSafePublicResolver)
            .build()
    }
}

pub(super) fn resolve_cname_chain_via_doh(
    host: &str,
    doh_enabled: bool,
    doh_provider: &str,
    doh_custom_url: &str,
) -> Option<Vec<String>> {
    use std::io::Read;

    // Never issue CNAME DoH lookups when DoH is disabled or when Tor/custom proxy is active.
    if !doh_enabled || should_skip_cname_doh_for_proxy() {
        return None;
    }

    let provider = doh_provider.trim().to_ascii_lowercase();
    let encoded_host: String = url::form_urlencoded::byte_serialize(host.as_bytes()).collect();
    if provider.is_empty() || provider == "cloudflare" {
        let agent = build_doh_agent(&aether_tunnel::doh::DohEndpoint::cloudflare());
        let url = format!("https://cloudflare-dns.com/dns-query?name={encoded_host}&type=CNAME");
        let resp = agent
            .get(&url)
            .set("Accept", "application/dns-json")
            .call()
            .ok()?;
        let body = read_bounded_utf8_body(resp, MAX_DOH_RESPONSE_BYTES)?;
        return Some(parse_doh_json_cname_chain(host, &body));
    }
    if provider == "google" {
        let agent = build_doh_agent(&aether_tunnel::doh::DohEndpoint::google());
        let url = format!("https://dns.google/resolve?name={encoded_host}&type=CNAME");
        let resp = agent
            .get(&url)
            .set("Accept", "application/dns-json")
            .call()
            .ok()?;
        let body = read_bounded_utf8_body(resp, MAX_DOH_RESPONSE_BYTES)?;
        return Some(parse_doh_json_cname_chain(host, &body));
    }

    let endpoint = aether_tunnel::doh::DohEndpoint::from_config(&provider, doh_custom_url).ok()?;
    let agent = build_doh_agent(&endpoint);
    let tx_id: u16 = random_dns_tx_id();
    let query = aether_tunnel::doh::encode_dns_query(
        host,
        aether_tunnel::doh::DNS_RECORD_TYPE_CNAME,
        tx_id,
    )
    .ok()?;
    let url = if endpoint.port == 443 {
        format!("https://{}{}", endpoint.hostname, endpoint.path)
    } else {
        format!(
            "https://{}:{}{}",
            endpoint.hostname, endpoint.port, endpoint.path
        )
    };
    let resp = agent
        .post(&url)
        .set("Content-Type", "application/dns-message")
        .set("Accept", "application/dns-message")
        .send_bytes(query.as_slice())
        .ok()?;
    let mut wire_bytes = Vec::new();
    resp.into_reader()
        .take(MAX_DOH_RESPONSE_BYTES.saturating_add(1))
        .read_to_end(&mut wire_bytes)
        .ok()?;
    if wire_bytes.len() as u64 > MAX_DOH_RESPONSE_BYTES {
        return None;
    }
    Some(parse_dns_wire_cname_chain(&wire_bytes, tx_id, host))
}

fn spawn_cname_worker() -> SyncSender<CnameLookupJob> {
    let (tx, rx) = mpsc::sync_channel::<CnameLookupJob>(MAX_PENDING_CNAME_LOOKUPS);
    if let Err(err) = std::thread::Builder::new()
        .name("aether-cname-doh".into())
        .spawn(move || {
            while let Ok(job) = rx.recv() {
                let now = Instant::now();
                if CNAME_CACHE.lookup_at(&job.host, now).is_none() {
                    match resolve_cname_chain_via_doh(
                        &job.host,
                        job.doh_enabled,
                        &job.doh_provider,
                        &job.doh_custom_url,
                    ) {
                        Some(chain) => {
                            CNAME_CACHE.insert_at(&job.host, chain, CNAME_CACHE_TTL, Instant::now())
                        }
                        None => CNAME_CACHE.insert_at(
                            &job.host,
                            Vec::new(),
                            CNAME_NEGATIVE_ERROR_TTL,
                            Instant::now(),
                        ),
                    }
                }
                CNAME_CACHE.clear_in_flight(&job.host);
            }
        })
    {
        eprintln!("[aether-shield] failed to spawn aether-cname-doh worker thread: {err}");
    }
    tx
}

#[cfg(target_os = "windows")]
pub(super) fn enqueue_cname_lookup(
    host: &str,
    doh_enabled: bool,
    doh_provider: String,
    doh_custom_url: String,
) {
    if !doh_enabled
        || should_skip_cname_doh_for_proxy()
        || should_skip_cname_lookup(host)
        || !CNAME_CACHE.try_mark_in_flight(host)
    {
        return;
    }
    let tx = CNAME_WORKER_TX.get_or_init(spawn_cname_worker);
    if tx
        .try_send(CnameLookupJob {
            host: host.to_string(),
            doh_enabled,
            doh_provider,
            doh_custom_url,
        })
        .is_err()
    {
        CNAME_CACHE.clear_in_flight(host);
    }
}
