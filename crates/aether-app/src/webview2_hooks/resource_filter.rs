use super::AsWebViewRef;
use crate::app_runtime::SharedShield;
use crate::events::UserEvent;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};
use tao::event_loop::EventLoopProxy;

static GLOBAL_SHIELD_ENABLED: AtomicBool = AtomicBool::new(true);
static SHIELD_COSMETIC_GENERATION: AtomicU64 = AtomicU64::new(1);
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
const CNAME_CACHE_TTL: Duration = Duration::from_secs(300);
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
}

static CNAME_CACHE: LazyLock<CnameCache> = LazyLock::new(CnameCache::default);
static CLOAKED_COOKIE_HOSTS: LazyLock<CloakedCookieHostSet> =
    LazyLock::new(CloakedCookieHostSet::default);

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

/// Parses a DoH JSON response (`application/dns-json`) into a sanitized CNAME chain.
pub(crate) fn parse_doh_json_cname_chain(origin_host: &str, json_body: &str) -> Vec<String> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(json_body) else {
        return Vec::new();
    };
    let Some(answers) = val.get("Answer").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut raw = Vec::new();
    for ans in answers {
        let rr_type = ans.get("type").and_then(|v| v.as_u64()).unwrap_or(0);
        if rr_type == 5 {
            if let Some(target) = ans.get("data").and_then(|v| v.as_str()) {
                raw.push(target.to_string());
            }
        }
    }
    sanitize_cname_chain(&normalize_lookup_host(origin_host), raw)
}

fn read_dns_name(packet: &[u8], start: usize) -> Option<(String, usize)> {
    let mut pos = start;
    let mut labels = Vec::new();
    let mut end_pos = None;
    let mut jumps = 0u32;
    loop {
        if pos >= packet.len() || jumps > 16 {
            return None;
        }
        let len = packet[pos] as usize;
        if len == 0 {
            if end_pos.is_none() {
                end_pos = Some(pos + 1);
            }
            break;
        }
        if len & 0xC0 == 0xC0 {
            if pos + 1 >= packet.len() {
                return None;
            }
            let ptr = ((len & 0x3F) << 8) | (packet[pos + 1] as usize);
            if end_pos.is_none() {
                end_pos = Some(pos + 2);
            }
            pos = ptr;
            jumps += 1;
            continue;
        }
        if len & 0xC0 != 0 || pos + 1 + len > packet.len() {
            return None;
        }
        let label = std::str::from_utf8(&packet[pos + 1..pos + 1 + len]).ok()?;
        labels.push(label.to_ascii_lowercase());
        pos += 1 + len;
    }
    Some((labels.join("."), end_pos.unwrap_or(pos)))
}

/// Decodes CNAME records (`TYPE=5`) from an RFC 1035 DNS wire response.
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
    if (flags & 0x8000) == 0 || (flags & 0x000F) != 0 {
        return Vec::new();
    }
    let qdcount = u16::from_be_bytes([packet[4], packet[5]]) as usize;
    let ancount = u16::from_be_bytes([packet[6], packet[7]]) as usize;
    let mut pos = 12usize;
    for _ in 0..qdcount {
        let Some((_, next)) = read_dns_name(packet, pos) else {
            return Vec::new();
        };
        if next + 4 > packet.len() {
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
        let rdlen = u16::from_be_bytes([packet[next + 8], packet[next + 9]]) as usize;
        let rdata_start = next + 10;
        let rdata_end = rdata_start.saturating_add(rdlen);
        if rdata_end > packet.len() {
            break;
        }
        if rtype == 5 {
            if let Some((target, _)) = read_dns_name(packet, rdata_start) {
                edges.push((
                    normalize_lookup_host(&owner),
                    normalize_lookup_host(&target),
                ));
            }
        }
        pos = rdata_end;
    }
    let mut cursor = normalize_lookup_host(origin_host);
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    seen.insert(cursor.clone());
    while let Some((_, target)) = edges.iter().find(|(owner, _)| owner == &cursor) {
        if !seen.insert(target.clone()) {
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

const MAX_DOH_RESPONSE_BYTES: u64 = 65_536;

fn random_dns_tx_id() -> u16 {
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

fn build_blocked_204_headers() -> &'static str {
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

fn resolve_cname_chain_via_doh(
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

    let agent = ureq::AgentBuilder::new()
        .resolver(crate::translator::SsrfSafePublicResolver)
        .timeout_connect(Duration::from_secs(3))
        .timeout_read(Duration::from_secs(3))
        .timeout(Duration::from_secs(4))
        .redirects(0)
        .build();

    let provider = doh_provider.trim().to_ascii_lowercase();
    let encoded_host: String = url::form_urlencoded::byte_serialize(host.as_bytes()).collect();
    if provider.is_empty() || provider == "cloudflare" {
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
    let _ = std::thread::Builder::new()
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
        });
    tx
}

#[cfg(target_os = "windows")]
fn enqueue_cname_lookup(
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

/// Narrow `WebResourceRequested` URI filters so `data:`, `blob:`, and `about:` subresources
/// never cross the Chromium-to-Rust COM STA boundary.
///
/// # WebView2 COM Limitation
/// `ICoreWebView2::AddWebResourceRequestedFilter` only reliably intercepts `http://`, `https://`,
/// and registered custom schemes; `ws://` / `wss://` WebSocket upgrade traffic is not exposed
/// across all WebView2 runtimes and cannot be reliably filtered or stripped here. WebSocket
/// leak/exfiltration protection on tunneled lanes relies on the local proxy layer and CSP rules.
pub(crate) const WEB_RESOURCE_FILTER_PATTERNS: &[&str] =
    &["http://*", "https://*", "aether-chrome://*"];

/// Coalescing window matching `BrowserEngine`'s `COALESCE_WINDOW` (250 ms).
pub(crate) const SHIELD_STATS_COALESCE_WINDOW: Duration = Duration::from_millis(250);

/// Two-shot coalescer for `UserEvent::ShieldStatsChanged`: emits immediately on the first event
/// in a window, emits at most one trailing event to arm `BrowserEngine`'s dirty-flag flush, and
/// drops all intermediate burst notifications during the same 250 ms window.
#[derive(Debug, Default)]
pub(crate) struct ShieldStatsCoalescer {
    window_start: Option<Instant>,
    trailing_armed: bool,
}

impl ShieldStatsCoalescer {
    pub(crate) fn should_emit_at(&mut self, now: Instant) -> bool {
        match self.window_start {
            Some(start) if now.saturating_duration_since(start) < SHIELD_STATS_COALESCE_WINDOW => {
                if !self.trailing_armed {
                    self.trailing_armed = true;
                    true
                } else {
                    false
                }
            }
            _ => {
                self.window_start = Some(now);
                self.trailing_armed = false;
                true
            }
        }
    }
}

static SHIELD_STATS_COALESCER: LazyLock<Mutex<ShieldStatsCoalescer>> =
    LazyLock::new(|| Mutex::new(ShieldStatsCoalescer::default()));

#[cfg(target_os = "windows")]
pub(crate) fn emit_shield_stats_changed_coalesced(proxy: &EventLoopProxy<UserEvent>) {
    let should_send = SHIELD_STATS_COALESCER
        .lock()
        .map(|mut c| c.should_emit_at(Instant::now()))
        .unwrap_or(true);
    if should_send {
        let _ = proxy.send_event(UserEvent::ShieldStatsChanged);
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn current_shield_cosmetic_generation() -> u64 {
    SHIELD_COSMETIC_GENERATION.load(Ordering::Acquire)
}

#[cfg(target_os = "windows")]
pub(crate) fn bump_shield_cosmetic_generation() {
    SHIELD_COSMETIC_GENERATION.fetch_add(1, Ordering::AcqRel);
}

pub fn set_shield_enabled_hint(enabled: bool) {
    GLOBAL_SHIELD_ENABLED.store(enabled, Ordering::Release);
}

#[cfg(test)]
pub fn shield_enabled_hint() -> bool {
    GLOBAL_SHIELD_ENABLED.load(Ordering::Acquire)
}

/// Returns `true` for `data:`, `blob:`, and `about:` URIs that never hit the network
/// and can bypass `WebResourceRequested` COM header/source inspection.
pub(crate) fn is_fast_bypass_uri(uri: &str) -> bool {
    let bytes = uri.as_bytes();
    let starts_icase = |prefix: &[u8]| -> bool {
        bytes.len() >= prefix.len() && bytes[..prefix.len()].eq_ignore_ascii_case(prefix)
    };
    starts_icase(b"data:") || starts_icase(b"blob:") || starts_icase(b"about:")
}

/// Returns `true` when a subresource request is heavy media/video eligible for Eco `block_heavy_media`.
pub(crate) fn is_heavy_media_request(res_type: &str, uri: &str) -> bool {
    if res_type == "media" {
        return true;
    }
    if !matches!(res_type, "fetch" | "xhr" | "other") {
        return false;
    }
    let path_end = uri.find(['?', '#']).unwrap_or(uri.len());
    let lower = uri[..path_end].to_ascii_lowercase();
    matches!(
        lower.rsplit('.').next(),
        Some("mp4" | "webm" | "m3u8" | "mpd" | "m4s" | "m4v" | "mov" | "mkv" | "avi" | "flv")
    )
}

/// Breaks `http://` -> `https://` -> `http://` 307 downgrade loops within a short window.
#[derive(Debug, Default)]
pub(crate) struct HttpsUpgradeLoopGuard {
    recent: HashMap<String, (u32, Instant)>,
}

impl HttpsUpgradeLoopGuard {
    pub(crate) fn allow_upgrade_at(&mut self, uri: &str, now: Instant) -> bool {
        let key = uri
            .split('#')
            .next()
            .unwrap_or(uri)
            .trim()
            .to_ascii_lowercase();
        self.recent
            .retain(|_, (_, ts)| now.saturating_duration_since(*ts) <= Duration::from_secs(10));
        let entry = self.recent.entry(key).or_insert((0, now));
        if now.saturating_duration_since(entry.1) > Duration::from_secs(10) {
            *entry = (1, now);
            return true;
        }
        if entry.0 >= 2 {
            return false;
        }
        entry.0 += 1;
        true
    }
}

/// Tracks in-flight main-frame navigation URLs and HTTP 3xx redirect targets for a tab so
/// `WebResourceRequested` accurately identifies cross-site main-frame redirects before
/// `NavigationStarting` updates `current_top_url`.
#[derive(Debug, Default)]
pub(crate) struct PendingMainFrameNav {
    urls: VecDeque<(String, Instant)>,
}

impl PendingMainFrameNav {
    fn normalize_key(uri: &str) -> &str {
        uri.split('#').next().unwrap_or(uri).trim()
    }

    pub(crate) fn start_navigation(&mut self, uri: &str, is_redirected: bool, now: Instant) {
        self.urls
            .retain(|(_, ts)| now.saturating_duration_since(*ts) <= Duration::from_secs(30));
        if !is_redirected {
            self.urls.clear();
        }
        let key = Self::normalize_key(uri);
        if key.is_empty() {
            return;
        }
        if !self.urls.iter().any(|(existing, _)| existing == key) {
            if self.urls.len() >= 16 {
                self.urls.pop_front();
            }
            self.urls.push_back((key.to_string(), now));
        }
    }

    pub(crate) fn is_main_frame_candidate(
        &self,
        req_uri: &str,
        current_top_url: &str,
        now: Instant,
    ) -> bool {
        let req_key = Self::normalize_key(req_uri);
        if req_key.is_empty() {
            return false;
        }
        let top_key = Self::normalize_key(current_top_url);
        if !top_key.is_empty() && req_key == top_key {
            return true;
        }
        self.urls.iter().any(|(u, ts)| {
            now.saturating_duration_since(*ts) <= Duration::from_secs(30) && u == req_key
        })
    }

    pub(crate) fn record_redirect_if_main_frame(
        &mut self,
        req_uri: &str,
        current_top_url: &str,
        location: &str,
        now: Instant,
    ) -> Option<String> {
        self.urls
            .retain(|(_, ts)| now.saturating_duration_since(*ts) <= Duration::from_secs(30));
        let req_key = Self::normalize_key(req_uri);
        let top_key = Self::normalize_key(current_top_url);
        let is_main = (!top_key.is_empty() && req_key == top_key)
            || self.urls.iter().any(|(u, _)| u == req_key);
        if !is_main {
            return None;
        }
        let loc_trimmed = location.trim();
        if loc_trimmed.is_empty() {
            return None;
        }
        let resolved = url::Url::parse(req_uri)
            .ok()
            .and_then(|base| base.join(loc_trimmed).ok())
            .map(|u| u.to_string())?;
        let target_key = Self::normalize_key(&resolved).to_string();
        if target_key.is_empty() {
            return None;
        }
        self.start_navigation(&target_key, true, now);
        Some(target_key)
    }

    pub(crate) fn contains(&mut self, uri: &str, now: Instant) -> bool {
        self.urls
            .retain(|(_, ts)| now.saturating_duration_since(*ts) <= Duration::from_secs(30));
        let key = Self::normalize_key(uri);
        self.urls.iter().any(|(u, _)| u == key)
    }

    pub(crate) fn clear(&mut self) {
        self.urls.clear();
    }
}

/// Determines whether a `WebResourceRequested` request belongs to the top-level main document
/// (including cross-site HTTP 302 main-frame redirects) vs an embedded `subdocument`/iframe.
pub(crate) fn classify_document_is_main_frame(
    res_type: &str,
    uri_no_frag: &str,
    nav_top_no_frag: &str,
    pending_main_nav_hit: bool,
    referer: Option<&str>,
    source_no_frag: Option<&str>,
) -> bool {
    if res_type != "document" {
        return false;
    }
    if !nav_top_no_frag.is_empty() && uri_no_frag == nav_top_no_frag {
        return true;
    }
    if pending_main_nav_hit {
        return true;
    }
    if referer.is_none() {
        let src = source_no_frag.unwrap_or("");
        return src.is_empty() || src == "about:blank" || src == uri_no_frag;
    }
    false
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::cell::RefCell;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2Environment, ICoreWebView2HttpRequestHeaders,
        ICoreWebView2WebResourceRequestedEventArgs, ICoreWebView2_2, ICoreWebView2_22,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST,
        COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
    };
    use webview2_com::{
        take_pwstr, AddScriptToExecuteOnDocumentCreatedCompletedHandler,
        WebResourceRequestedEventHandler, WebResourceResponseReceivedEventHandler,
    };
    use windows::core::{w, Interface, HSTRING, PWSTR};
    use windows::Win32::Foundation::{GlobalFree, HGLOBAL};
    use windows::Win32::System::Com::IStream;
    use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

    #[derive(Default)]
    struct ScriptSlot {
        generation: u64,
        script_id: Option<String>,
    }

    thread_local! {
        static TAB_GENERIC_SCRIPTS: RefCell<HashMap<String, ScriptSlot>> = RefCell::new(HashMap::new());
    }

    pub(crate) fn cleanup_tab_generic_script(tab_id: &str) {
        TAB_GENERIC_SCRIPTS.with(|m| {
            m.borrow_mut().remove(tab_id);
        });
    }

    /// Creates a COM `IStream` owning a copy of `bytes` for serving `$redirect` surrogate responses.
    fn bytes_to_istream(bytes: &[u8]) -> Option<IStream> {
        // SAFETY: Allocates an `HGLOBAL` of exact `bytes.len()`, copies `bytes` into the locked
        // region, unlocks before transferring ownership to `CreateStreamOnHGlobal(..., true)`, and
        // frees `hglobal` on every failure path.
        unsafe {
            if bytes.is_empty() {
                return CreateStreamOnHGlobal(HGLOBAL::default(), true).ok();
            }
            let hglobal = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
            let ptr = GlobalLock(hglobal) as *mut u8;
            if ptr.is_null() {
                let _ = GlobalFree(Some(hglobal));
                return None;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
            let _ = GlobalUnlock(hglobal);
            match CreateStreamOnHGlobal(hglobal, true) {
                Ok(stream) => {
                    let _ = stream.SetSize(bytes.len() as u64);
                    Some(stream)
                }
                Err(_) => {
                    let _ = GlobalFree(Some(hglobal));
                    None
                }
            }
        }
    }

    fn resource_context_to_str(ctx: COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> &'static str {
        if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT {
            "document"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT {
            "script"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE {
            "image"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET {
            "stylesheet"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST {
            "xhr"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH {
            "fetch"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA {
            "media"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT {
            "font"
        } else {
            "other"
        }
    }

    /// Registers or clears the per-tab generic Shield cosmetic/anti-fingerprint script with a
    /// generation counter to avoid async COM script-ID races, and removes `<style id="aether-cosmetic-shield">`
    /// immediately on the live document when disabled/whitelisted.
    pub fn refresh_tab_shield_script_with_js<W: AsWebViewRef + ?Sized>(
        webview: &W,
        tab_id: &str,
        cosmetic_js: &str,
    ) {
        bump_shield_cosmetic_generation();
        // SAFETY: Invokes WebView2 COM document-script management on the UI STA thread.
        unsafe {
            let Some(core) = webview.wv_core() else {
                return;
            };
            let active = !cosmetic_js.trim().is_empty();
            let (my_gen, prev_id) = TAB_GENERIC_SCRIPTS.with(|m| {
                let mut map = m.borrow_mut();
                let slot = map.entry(tab_id.to_string()).or_default();
                slot.generation = slot.generation.wrapping_add(1);
                (slot.generation, slot.script_id.take())
            });
            if let Some(old_id) = prev_id {
                let _ = core.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(old_id));
            }
            if !active {
                let _ = webview.wv_eval(
                    "(() => { const el = document.getElementById('aether-cosmetic-shield'); if (el) el.remove(); })()",
                );
                return;
            }
            let tid = tab_id.to_string();
            let core_cb = core.clone();
            let done = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
                move |_hr, id_str| {
                    if !id_str.is_empty() {
                        let stale = TAB_GENERIC_SCRIPTS.with(|m| {
                            let mut map = m.borrow_mut();
                            if let Some(slot) = map.get_mut(&tid) {
                                if slot.generation == my_gen {
                                    slot.script_id = Some(id_str.clone());
                                    return false;
                                }
                            }
                            true
                        });
                        if stale {
                            let _ = core_cb
                                .RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id_str));
                        }
                    }
                    Ok(())
                },
            ));
            let _ = core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(cosmetic_js), &done);
        }
    }

    /// Attaches narrowed `WebResourceRequested` (`http://*`, `https://*`, `aether-chrome://*`)
    /// and fast-gated `WebResourceResponseReceived` COM handlers on a tab WebView2.
    ///
    /// # Safety
    /// Must be called on the WebView2 UI STA thread with a valid `ICoreWebView2` interface pointer.
    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn attach_resource_filter(
        core: &ICoreWebView2,
        tab_id: &str,
        shield: Arc<SharedShield>,
        current_top_url: Arc<Mutex<String>>,
        pending_main_nav: Arc<Mutex<PendingMainFrameNav>>,
        main_nav_active: Arc<AtomicBool>,
        https_loop_guard: Arc<Mutex<HttpsUpgradeLoopGuard>>,
        block_heavy_media: Arc<AtomicBool>,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        if let Ok(guard) = shield.read() {
            set_shield_enabled_hint(guard.config().enabled);
        }
        // Narrow WebResourceRequested filters so data:/blob:/about: never cross the COM STA boundary.
        let core22_opt = core.cast::<ICoreWebView2_22>().ok();
        for pattern in WEB_RESOURCE_FILTER_PATTERNS {
            let pattern_h = HSTRING::from(*pattern);
            if let Some(ref core22) = core22_opt {
                let _ = core22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                    &pattern_h,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                );
            } else {
                let _ = core.AddWebResourceRequestedFilter(
                    &pattern_h,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                );
            }
        }
        let env = core
            .cast::<ICoreWebView2_2>()
            .ok()
            .and_then(|c2| c2.Environment().ok());

        if let Ok(core2) = core.cast::<ICoreWebView2_2>() {
            let top_url_resp = current_top_url.clone();
            let pending_nav_resp = pending_main_nav.clone();
            let main_nav_active_resp = main_nav_active.clone();
            let resp_handler =
                WebResourceResponseReceivedEventHandler::create(Box::new(move |_sender, args| {
                    // Fast zero-COM-call bypass for all steady-state subresource responses when no
                    // main-frame navigation is currently in flight.
                    if !main_nav_active_resp.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let Ok(resp) = args.Response() else {
                        return Ok(());
                    };
                    let mut status_code = 0i32;
                    if resp.StatusCode(&mut status_code).is_err()
                        || !matches!(status_code, 301 | 302 | 303 | 307 | 308)
                    {
                        return Ok(());
                    }
                    let Ok(req) = args.Request() else {
                        return Ok(());
                    };
                    let mut req_uri_raw = PWSTR::null();
                    if req.Uri(&mut req_uri_raw).is_err() {
                        return Ok(());
                    }
                    let req_uri = take_pwstr(req_uri_raw);
                    let now = Instant::now();
                    let nav_top = top_url_resp.lock().map(|s| s.clone()).unwrap_or_default();
                    let is_candidate = pending_nav_resp
                        .lock()
                        .map(|p| p.is_main_frame_candidate(&req_uri, &nav_top, now))
                        .unwrap_or(false);
                    if !is_candidate {
                        return Ok(());
                    }
                    let Ok(headers) = resp.Headers() else {
                        return Ok(());
                    };
                    let mut loc_raw = PWSTR::null();
                    if headers.GetHeader(w!("Location"), &mut loc_raw).is_err() {
                        return Ok(());
                    }
                    let location = take_pwstr(loc_raw);
                    if let Ok(mut pending) = pending_nav_resp.lock() {
                        pending.record_redirect_if_main_frame(&req_uri, &nav_top, &location, now);
                    }
                    Ok(())
                }));
            let mut resp_tok = 0i64;
            let _ = core2.add_WebResourceResponseReceived(&resp_handler, &mut resp_tok);
        }

        let tab_id_req = tab_id.to_string();
        let shield_req = shield;
        let proxy_req = proxy;
        let top_url_req = current_top_url;
        let pending_nav_req = pending_main_nav;
        let main_nav_active_req = main_nav_active;
        let block_heavy_media_req = block_heavy_media;

        let req_handler = WebResourceRequestedEventHandler::create(Box::new(
            move |sender, args| {
                enum ReqAction {
                    Allow,
                    HttpsUpgrade,
                    Block(aether_shield::BlockDecision),
                    CnameBlock(aether_shield::CnameUncloakDecision),
                    HeavyMediaBlock,
                }

                let Some(args) = args else {
                    return Ok(());
                };
                let Ok(request) = args.Request() else {
                    return Ok(());
                };
                let mut uri_raw = PWSTR::null();
                if request.Uri(&mut uri_raw).is_err() {
                    return Ok(());
                }
                let uri = take_pwstr(uri_raw);
                if super::super::navigation_gate::is_chrome_scheme_uri(&uri) {
                    if let Some(ref env) = env {
                        if let Ok(resp) = env.CreateWebResourceResponse(
                            None,
                            403,
                            w!("Forbidden"),
                            w!("Content-Type: text/plain\r\nCache-Control: no-store"),
                        ) {
                            let _ = args.SetResponse(&resp);
                        }
                    }
                    return Ok(());
                }

                let shield_enabled = GLOBAL_SHIELD_ENABLED.load(Ordering::Acquire);
                let heavy_media_enabled = block_heavy_media_req.load(Ordering::Relaxed);
                if !shield_enabled && !heavy_media_enabled {
                    return Ok(());
                }
                let is_http = uri.starts_with("http://");
                if !is_http && !uri.starts_with("https://") {
                    return Ok(());
                }
                if is_fast_bypass_uri(&uri) {
                    return Ok(());
                }

                let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
                let _ = args.ResourceContext(&mut ctx);
                let res_type = resource_context_to_str(ctx);

                let send_204_blocked =
                    |env_ref: &ICoreWebView2Environment,
                     args_ref: &ICoreWebView2WebResourceRequestedEventArgs| {
                        let headers_h = HSTRING::from(build_blocked_204_headers());
                        if let Ok(resp) = env_ref.CreateWebResourceResponse(
                            None,
                            204,
                            w!("No Content"),
                            &headers_h,
                        ) {
                            let _ = args_ref.SetResponse(&resp);
                        }
                    };

                if !shield_enabled {
                    if heavy_media_enabled && is_heavy_media_request(res_type, &uri) {
                        if let Some(ref env) = env {
                            send_204_blocked(env, &args);
                        }
                    }
                    return Ok(());
                }

                let nav_top = top_url_req.lock().map(|s| s.clone()).unwrap_or_default();

                let uri_no_frag = uri.split('#').next().unwrap_or(&uri);
                let nav_top_no_frag = nav_top.split('#').next().unwrap_or(&nav_top);

                let mut req_headers_cache: Option<Option<ICoreWebView2HttpRequestHeaders>> = None;
                let mut referer_loaded = false;
                let mut referer_cache: Option<String> = None;
                let mut source_loaded = false;
                let mut source_cache = String::new();

                let is_main_frame = if res_type == "document" {
                    let pending_hit =
                        if !nav_top_no_frag.is_empty() && uri_no_frag == nav_top_no_frag {
                            false
                        } else {
                            pending_nav_req
                                .lock()
                                .map(|mut p| p.contains(uri_no_frag, Instant::now()))
                                .unwrap_or(false)
                        };
                    if !pending_hit
                        && (nav_top_no_frag.is_empty() || uri_no_frag != nav_top_no_frag)
                    {
                        if !referer_loaded {
                            referer_loaded = true;
                            let hdrs = req_headers_cache
                                .get_or_insert_with(|| request.Headers().ok())
                                .as_ref();
                            referer_cache = hdrs
                                .and_then(|h| {
                                    let mut ref_raw = PWSTR::null();
                                    h.GetHeader(w!("Referer"), &mut ref_raw)
                                        .ok()
                                        .map(|_| take_pwstr(ref_raw))
                                })
                                .filter(|s| !s.is_empty());
                        }
                        if referer_cache.is_none() && !source_loaded {
                            source_loaded = true;
                            source_cache = sender
                                .as_ref()
                                .and_then(|s| {
                                    let mut src_raw = PWSTR::null();
                                    s.Source(&mut src_raw).ok().map(|_| take_pwstr(src_raw))
                                })
                                .unwrap_or_default();
                        }
                    }
                    let src_no_frag = source_cache.split('#').next().unwrap_or(&source_cache);
                    classify_document_is_main_frame(
                        res_type,
                        uri_no_frag,
                        nav_top_no_frag,
                        pending_hit,
                        referer_cache.as_deref(),
                        Some(src_no_frag),
                    )
                } else {
                    false
                };

                let source_url: std::borrow::Cow<'_, str> = if is_main_frame {
                    std::borrow::Cow::Borrowed(uri.as_str())
                } else if !nav_top.is_empty() {
                    std::borrow::Cow::Owned(nav_top)
                } else {
                    if !source_loaded {
                        source_cache = sender
                            .as_ref()
                            .and_then(|s| {
                                let mut src_raw = PWSTR::null();
                                s.Source(&mut src_raw).ok().map(|_| take_pwstr(src_raw))
                            })
                            .unwrap_or_default();
                    }
                    if !source_cache.is_empty() && source_cache != "about:blank" {
                        std::borrow::Cow::Owned(source_cache)
                    } else {
                        if !referer_loaded {
                            let hdrs = req_headers_cache
                                .get_or_insert_with(|| request.Headers().ok())
                                .as_ref();
                            referer_cache = hdrs
                                .and_then(|h| {
                                    let mut ref_raw = PWSTR::null();
                                    h.GetHeader(w!("Referer"), &mut ref_raw)
                                        .ok()
                                        .map(|_| take_pwstr(ref_raw))
                                })
                                .filter(|s| !s.is_empty());
                        }
                        std::borrow::Cow::Owned(referer_cache.unwrap_or_default())
                    }
                };

                let is_heavy_media =
                    heavy_media_enabled && !is_main_frame && is_heavy_media_request(res_type, &uri);
                let req_host = extract_uri_host(&uri);
                let now_instant = Instant::now();
                let cached_cname_chain = req_host
                    .as_deref()
                    .filter(|h| !should_skip_cname_lookup(h))
                    .and_then(|h| CNAME_CACHE.lookup_at(h, now_instant));
                let mut strip_cookie_hdr = req_host
                    .as_deref()
                    .is_some_and(|h| CLOAKED_COOKIE_HOSTS.is_marked_at(h, now_instant));
                let mut cname_miss_doh: Option<(String, String, String)> = None;

                let (send_gpc, action) = shield_req
                    .read()
                    .ok()
                    .map(|s| {
                        let gpc = res_type == "document" && s.should_send_gpc_for(&uri);
                        if is_main_frame && is_http && s.is_https_only_for(&uri) {
                            let allow_upgrade = https_loop_guard
                                .lock()
                                .map(|mut lg| lg.allow_upgrade_at(&uri, now_instant))
                                .unwrap_or(false);
                            if allow_upgrade {
                                s.record_https_upgrade();
                                return (gpc, ReqAction::HttpsUpgrade);
                            }
                        }
                        let dec = s.check_request_with_frame(
                            &uri,
                            res_type,
                            &source_url,
                            Some(&tab_id_req),
                            is_main_frame,
                        );
                        if dec.blocked {
                            return (gpc, ReqAction::Block(dec));
                        }
                        if let Some(ref host) = req_host {
                            if !should_skip_cname_lookup(host) {
                                match cached_cname_chain.as_deref() {
                                    Some(chain) if !chain.is_empty() => {
                                        let refs: Vec<&str> =
                                            chain.iter().map(String::as_str).collect();
                                        let cname_dec = s.evaluate_cname_chain(
                                            &uri,
                                            &source_url,
                                            res_type,
                                            &refs,
                                        );
                                        if cname_dec.should_strip_set_cookie {
                                            strip_cookie_hdr = true;
                                            CLOAKED_COOKIE_HOSTS.mark_at(
                                                host,
                                                CNAME_CACHE_TTL,
                                                now_instant,
                                            );
                                        }
                                        if cname_dec.blocked {
                                            return (gpc, ReqAction::CnameBlock(cname_dec));
                                        }
                                    }
                                    Some(_) => {}
                                    None if s.config().doh_enabled => {
                                        cname_miss_doh = Some((
                                            host.clone(),
                                            s.config().doh_provider.clone(),
                                            s.config().doh_custom_url.clone(),
                                        ));
                                    }
                                    None => {}
                                }
                            }
                        }
                        if is_heavy_media
                            && !s.is_whitelisted(&source_url)
                            && !s.is_whitelisted(&uri)
                        {
                            return (gpc, ReqAction::HeavyMediaBlock);
                        }
                        (gpc, ReqAction::Allow)
                    })
                    .unwrap_or((false, ReqAction::Allow));

                if let Some((host, provider, custom_url)) = cname_miss_doh {
                    enqueue_cname_lookup(&host, true, provider, custom_url);
                }

                if send_gpc || strip_cookie_hdr {
                    if let Some(hdrs) = req_headers_cache
                        .get_or_insert_with(|| request.Headers().ok())
                        .as_ref()
                    {
                        if send_gpc {
                            let _ = hdrs.SetHeader(w!("Sec-GPC"), w!("1"));
                        }
                        if strip_cookie_hdr {
                            let _ = hdrs.RemoveHeader(w!("Cookie"));
                        }
                    }
                }

                match action {
                    ReqAction::Allow => {}
                    ReqAction::HttpsUpgrade => {
                        if let Some(ref env) = env {
                            let upgraded = format!("https://{}", &uri[7..]);
                            if let Ok(mut pending) = pending_nav_req.lock() {
                                pending.start_navigation(&upgraded, true, Instant::now());
                                main_nav_active_req.store(true, Ordering::Release);
                            }
                            let headers_h = HSTRING::from(format!(
                                "Location: {upgraded}\r\nCache-Control: no-store"
                            ));
                            if let Ok(resp) = env.CreateWebResourceResponse(
                                None,
                                307,
                                w!("Temporary Redirect"),
                                &headers_h,
                            ) {
                                let _ = args.SetResponse(&resp);
                                emit_shield_stats_changed_coalesced(&proxy_req);
                            }
                        }
                    }
                    ReqAction::HeavyMediaBlock => {
                        if let Some(ref env) = env {
                            send_204_blocked(env, &args);
                        }
                    }
                    ReqAction::CnameBlock(cname_dec) => {
                        if let Some(ref env) = env {
                            send_204_blocked(env, &args);
                        }
                        let matched_cname = cname_dec
                            .matched_cname
                            .unwrap_or_else(|| "unknown".to_string());
                        let rule_desc = match cname_dec.rule {
                            Some(rule) => format!("cname-uncloak:{matched_cname} ({rule})"),
                            None => format!("cname-uncloak:{matched_cname}"),
                        };
                        let _ = proxy_req.send_event(UserEvent::ShieldBlockedRequest {
                            tab_id: tab_id_req.clone(),
                            url: uri,
                            resource_type: if !is_main_frame && res_type == "document" {
                                "subdocument".to_string()
                            } else {
                                res_type.to_string()
                            },
                            category: cname_dec.category.unwrap_or_else(|| "tracker".to_string()),
                            rule_matched: rule_desc,
                            timestamp: aether_core::models::now_millis(),
                        });
                        emit_shield_stats_changed_coalesced(&proxy_req);
                    }
                    ReqAction::Block(dec) => {
                        if let Some(ref env) = env {
                            let mut served_surrogate = false;
                            if let (Some(mime), Some(bytes)) =
                                (dec.redirect_mime.as_deref(), dec.redirect_bytes())
                            {
                                if let Some(stream) = bytes_to_istream(&bytes) {
                                    let headers_h = HSTRING::from(format!(
                                        "Content-Type: {mime}\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store"
                                    ));
                                    if let Ok(resp) = env.CreateWebResourceResponse(
                                        &stream,
                                        200,
                                        w!("OK"),
                                        &headers_h,
                                    ) {
                                        let _ = args.SetResponse(&resp);
                                        served_surrogate = true;
                                    }
                                }
                            }
                            if !served_surrogate {
                                send_204_blocked(env, &args);
                            }
                        }
                        let _ = proxy_req.send_event(UserEvent::ShieldBlockedRequest {
                            tab_id: tab_id_req.clone(),
                            url: uri,
                            resource_type: if !is_main_frame && res_type == "document" {
                                "subdocument".to_string()
                            } else {
                                res_type.to_string()
                            },
                            category: dec.category.unwrap_or_else(|| "ad".to_string()),
                            rule_matched: dec.rule.unwrap_or_else(|| "filter".to_string()),
                            timestamp: aether_core::models::now_millis(),
                        });
                        emit_shield_stats_changed_coalesced(&proxy_req);
                    }
                }
                Ok(())
            },
        ));
        let mut token = 0i64;
        let _ = core.add_WebResourceRequested(&req_handler, &mut token);
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;
    pub fn refresh_tab_shield_script_with_js<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _tab_id: &str,
        _cosmetic_js: &str,
    ) {
    }
}

pub use imp::refresh_tab_shield_script_with_js;
#[cfg(target_os = "windows")]
pub(crate) use imp::{attach_resource_filter, cleanup_tab_generic_script};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_upgrade_loop_guard_breaks_307_downgrade_loops() {
        let mut guard = HttpsUpgradeLoopGuard::default();
        let t0 = Instant::now();
        assert!(guard.allow_upgrade_at("http://downgrade.example/login", t0));
        assert!(guard.allow_upgrade_at(
            "http://downgrade.example/login",
            t0 + Duration::from_secs(1)
        ));
        assert!(!guard.allow_upgrade_at(
            "http://downgrade.example/login",
            t0 + Duration::from_secs(2)
        ));
        // After 10s cooldown it allows again
        assert!(guard.allow_upgrade_at(
            "http://downgrade.example/login",
            t0 + Duration::from_secs(12)
        ));
    }

    #[test]
    fn fast_bypass_uri_matches_data_blob_about_case_insensitively() {
        assert!(is_fast_bypass_uri("data:image/png;base64,AAAA"));
        assert!(is_fast_bypass_uri("DATA:text/plain,hello"));
        assert!(is_fast_bypass_uri("blob:https://example.com/123"));
        assert!(is_fast_bypass_uri("about:blank"));
        assert!(is_fast_bypass_uri("ABOUT:srcdoc"));
        assert!(!is_fast_bypass_uri("https://example.com/data:1"));
        assert!(!is_fast_bypass_uri("http://example.com/app.js"));
    }

    #[test]
    fn pending_main_frame_nav_tracks_cross_site_302_redirects_without_contaminating_iframes() {
        let mut tracker = PendingMainFrameNav::default();
        let t0 = Instant::now();

        // User clicks link on a.example to b.example/go (non-empty Referer: https://a.example/)
        tracker.start_navigation("https://b.example/go", false, t0);
        assert!(classify_document_is_main_frame(
            "document",
            "https://b.example/go",
            "https://b.example/go",
            tracker.contains("https://b.example/go", t0),
            Some("https://a.example/"),
            Some("https://a.example/"),
        ));

        // b.example/go responds with HTTP 302 Location: http://c.example/landing
        let resolved = tracker
            .record_redirect_if_main_frame(
                "https://b.example/go",
                "https://b.example/go",
                "http://c.example/landing#top",
                t0,
            )
            .expect("302 from main frame should register redirect target");
        assert_eq!(resolved, "http://c.example/landing");

        // Before NavigationStarting updates current_top_url, WebResourceRequested runs for
        // http://c.example/landing with non-empty Referer: https://a.example/
        let hit = tracker.contains("http://c.example/landing", t0);
        assert!(hit);
        assert!(classify_document_is_main_frame(
            "document",
            "http://c.example/landing",
            "https://b.example/go",
            hit,
            Some("https://a.example/"),
            Some("https://a.example/"),
        ));

        // Relative redirect from c.example -> /home also tracks as main frame
        let rel = tracker
            .record_redirect_if_main_frame(
                "http://c.example/landing",
                "https://b.example/go",
                "/home",
                t0,
            )
            .expect("chained main-frame redirect should resolve relative Location");
        assert_eq!(rel, "http://c.example/home");
        assert!(tracker.contains("http://c.example/home", t0));

        // Embedded iframe on the page must still classify as subdocument (false) even if it 302s
        assert!(tracker
            .record_redirect_if_main_frame(
                "https://ads.example/frame",
                "http://c.example/home",
                "https://ads2.example/frame",
                t0,
            )
            .is_none());
        assert!(!classify_document_is_main_frame(
            "document",
            "https://ads2.example/frame",
            "http://c.example/home",
            tracker.contains("https://ads2.example/frame", t0),
            Some("http://c.example/home"),
            Some("http://c.example/home"),
        ));

        tracker.clear();
        assert!(!tracker.contains("http://c.example/home", t0));
    }

    #[test]
    fn web_resource_filters_exclude_data_blob_about_and_coalescer_throttles_bursts() {
        assert_eq!(
            WEB_RESOURCE_FILTER_PATTERNS,
            &["http://*", "https://*", "aether-chrome://*"]
        );
        assert!(!WEB_RESOURCE_FILTER_PATTERNS.contains(&"*"));

        let mut coalescer = ShieldStatsCoalescer::default();
        let t0 = Instant::now();
        // First event in window emits immediately
        assert!(coalescer.should_emit_at(t0));
        // Second event inside window emits once to arm BrowserEngine trailing flush
        assert!(coalescer.should_emit_at(t0 + Duration::from_millis(20)));
        // Subsequent burst events in same window are coalesced (dropped)
        assert!(!coalescer.should_emit_at(t0 + Duration::from_millis(40)));
        assert!(!coalescer.should_emit_at(t0 + Duration::from_millis(200)));
        // After window expires, emits immediately again
        assert!(coalescer.should_emit_at(t0 + SHIELD_STATS_COALESCE_WINDOW));
        assert!(
            coalescer.should_emit_at(t0 + SHIELD_STATS_COALESCE_WINDOW + Duration::from_millis(10))
        );
        assert!(!coalescer
            .should_emit_at(t0 + SHIELD_STATS_COALESCE_WINDOW + Duration::from_millis(20)));

        let mut pending = PendingMainFrameNav::default();
        pending.start_navigation("https://example.com/start", false, t0);
        assert!(pending.is_main_frame_candidate("https://example.com/start#frag", "", t0));
        assert!(!pending.is_main_frame_candidate("https://cdn.example/pixel.gif", "", t0));
    }

    #[test]
    fn cname_cache_respects_ttl_bounds_and_skips_local_hosts() {
        let cache = CnameCache::default();
        let t0 = Instant::now();

        assert!(should_skip_cname_lookup("localhost"));
        assert!(should_skip_cname_lookup("127.0.0.1"));
        assert!(should_skip_cname_lookup("[::1]"));
        assert!(should_skip_cname_lookup("printer.local"));
        assert!(should_skip_cname_lookup("hiddenservice.onion"));
        assert!(!should_skip_cname_lookup("metrics.publisher.example"));

        cache.insert_at(
            "metrics.publisher.example.",
            vec![
                "edge.cdn.example.".into(),
                "www.google-analytics.com.".into(),
                "metrics.publisher.example".into(),
            ],
            Duration::from_secs(60),
            t0,
        );
        assert_eq!(cache.len(), 1);
        assert_eq!(
            cache.lookup_at("METRICS.publisher.example", t0 + Duration::from_secs(30)),
            Some(vec![
                "edge.cdn.example".to_string(),
                "www.google-analytics.com".to_string()
            ])
        );
        assert!(cache
            .lookup_at("metrics.publisher.example", t0 + Duration::from_secs(61))
            .is_none());

        let cookie_hosts = CloakedCookieHostSet::default();
        cookie_hosts.mark_at("metrics.publisher.example", Duration::from_secs(30), t0);
        assert!(cookie_hosts.is_marked_at("metrics.publisher.example", t0 + Duration::from_secs(1)));
        assert!(
            !cookie_hosts.is_marked_at("metrics.publisher.example", t0 + Duration::from_secs(31))
        );
    }

    #[test]
    fn doh_json_and_wire_cname_parsers_decode_chains_safely() {
        let json_body = r#"{
            "Status": 0,
            "Answer": [
                {"name": "metrics.site.example.", "type": 5, "TTL": 300, "data": "alias.tracker.net."},
                {"name": "alias.tracker.net.", "type": 5, "TTL": 300, "data": "www.google-analytics.com."},
                {"name": "www.google-analytics.com.", "type": 1, "TTL": 300, "data": "142.250.1.1"}
            ]
        }"#;
        let json_chain = parse_doh_json_cname_chain("metrics.site.example", json_body);
        assert_eq!(
            json_chain,
            vec!["alias.tracker.net", "www.google-analytics.com"]
        );

        // Minimal DNS wire response: metrics.example -> analytics.tracker.example
        let mut pkt = Vec::new();
        pkt.extend_from_slice(&0xAE74u16.to_be_bytes()); // tx id
        pkt.extend_from_slice(&0x8180u16.to_be_bytes()); // response, NOERROR
        pkt.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT=1
        pkt.extend_from_slice(&1u16.to_be_bytes()); // ANCOUNT=1
        pkt.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT=0
        pkt.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT=0
                                                    // Question: metrics.example. CNAME IN
        pkt.extend_from_slice(b"\x07metrics\x07example\x00");
        pkt.extend_from_slice(&5u16.to_be_bytes()); // CNAME
        pkt.extend_from_slice(&1u16.to_be_bytes()); // IN
                                                    // Answer: ptr(12) CNAME IN TTL=300 RDATA="analytics.tracker.example."
        pkt.extend_from_slice(&[0xC0, 0x0C]);
        pkt.extend_from_slice(&5u16.to_be_bytes());
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&300u32.to_be_bytes());
        let rdata = b"\x09analytics\x07tracker\x07example\x00";
        pkt.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        pkt.extend_from_slice(rdata);

        assert_eq!(
            parse_dns_wire_cname_chain(&pkt, 0xAE74, "metrics.example"),
            vec!["analytics.tracker.example"]
        );
        assert!(parse_dns_wire_cname_chain(&pkt, 0x1234, "metrics.example").is_empty());
    }

    static CNAME_DOH_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn cname_doh_skips_when_proxy_or_tor_active_uses_random_tx_id_and_safe_204_headers() {
        let _serial = CNAME_DOH_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        struct ProxyReset;
        impl Drop for ProxyReset {
            fn drop(&mut self) {
                crate::translator::set_active_proxy_mode(None, false);
            }
        }
        let _reset = ProxyReset;

        let hdrs = build_blocked_204_headers();
        assert!(hdrs.contains("Access-Control-Allow-Origin: *"));
        assert!(!hdrs.contains("Access-Control-Allow-Credentials"));

        // Multiple generated tx IDs are unlikely to all equal the old fixed 0xAE74 constant.
        let ids: std::collections::HashSet<u16> = (0..16).map(|_| random_dns_tx_id()).collect();
        assert!(ids.len() > 1);

        assert!(resolve_cname_chain_via_doh("tracker.example", false, "cloudflare", "").is_none());

        crate::translator::set_active_proxy_mode(Some("http://127.0.0.1:9999".into()), true);
        assert!(should_skip_cname_doh_for_proxy());
        assert!(resolve_cname_chain_via_doh("tracker.example", true, "cloudflare", "").is_none());

        crate::translator::set_active_proxy_mode(Some("http://127.0.0.1:8888".into()), false);
        assert!(should_skip_cname_doh_for_proxy());
        assert!(resolve_cname_chain_via_doh("tracker.example", true, "google", "").is_none());

        crate::translator::set_active_proxy_mode(None, false);
        assert!(!should_skip_cname_doh_for_proxy());
    }

    #[test]
    fn cname_doh_skips_when_any_workspace_has_active_tor_or_custom_proxy_lane() {
        use aether_tunnel::{WorkspaceLaneRouter, WorkspaceRouteMode, WorkspaceRoutePolicy};

        let _serial = CNAME_DOH_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        struct ResetGuard;
        impl Drop for ResetGuard {
            fn drop(&mut self) {
                crate::translator::set_active_proxy_mode(None, false);
                set_workspace_private_lane_active(false);
                bind_cname_doh_lane_router(None);
            }
        }
        let _reset = ResetGuard;

        crate::translator::set_active_proxy_mode(None, false);
        set_workspace_private_lane_active(false);
        let router = Arc::new(WorkspaceLaneRouter::new());
        bind_cname_doh_lane_router(Some(Arc::downgrade(&router)));

        assert!(!should_skip_cname_doh_for_proxy());

        // Direct / DoH3-only lanes do not force CNAME DoH skip on their own.
        router
            .set_workspace_mode("ws-work", WorkspaceRouteMode::Doh3Only)
            .unwrap();
        assert!(!should_skip_cname_doh_for_proxy());

        // Binding a Tor workspace lane immediately skips clearnet CNAME DoH even with global mode Off.
        router
            .set_workspace_mode("ws-research", WorkspaceRouteMode::Tor)
            .unwrap();
        assert!(should_skip_cname_doh_for_proxy());
        assert!(resolve_cname_chain_via_doh("tracker.example", true, "cloudflare", "").is_none());

        router.unbind_workspace("ws-research");
        assert!(!should_skip_cname_doh_for_proxy());

        // Binding a CustomProxy workspace lane also skips clearnet CNAME DoH.
        let mut custom =
            WorkspaceRoutePolicy::new("ws-dev", WorkspaceRouteMode::CustomProxy).unwrap();
        custom.custom_proxy_url = Some("socks5h://proxy.example.net:1080".into());
        router.bind_workspace(custom).unwrap();
        assert!(should_skip_cname_doh_for_proxy());

        router.unbind_workspace("ws-dev");
        assert!(!should_skip_cname_doh_for_proxy());

        // Explicit flag fallback also works independently.
        set_workspace_private_lane_active(true);
        assert!(should_skip_cname_doh_for_proxy());
    }
}
