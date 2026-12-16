//! Real native in-place page & selection translator, hardened image downloader,
//! and privacy-first AI Assistant proxy (Ollama / OpenAI / Anthropic BYOK)
//! powered by `ureq` (pure-Rust TLS).

use crate::limiter;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

const MAX_CACHE_ENTRIES: usize = 4000;
const BATCH_CHAR_LIMIT: usize = 1800;
const BATCH_DELIM: &str = "\n⟪AETHER_77⟫\n";
const MAX_IMAGE_BYTES: u64 = 30 * 1024 * 1024;
const MAX_AI_RESPONSE_BYTES: u64 = 1024 * 1024;
const MAX_AI_STREAM_LINE_BYTES: usize = 64 * 1024;
const MAX_AI_STREAM_BYTES: usize = 2 * 1024 * 1024;
const MAX_THINK_FALLBACK_BYTES: usize = 64 * 1024;
const AI_STREAM_COALESCE_WINDOW: Duration = Duration::from_millis(16);
const AI_STREAM_COALESCE_BYTES: usize = 32;

static CACHE_CLOCK: AtomicU64 = AtomicU64::new(1);

type TranslationCacheMap = HashMap<(String, String), (String, u64)>;

// Maps (target_lang, source_text) -> (translated_text, last_used_tick) for LRU half-eviction
static TRANSLATION_CACHE: LazyLock<Mutex<TranslationCacheMap>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static ACTIVE_PROXY_URL: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));
static ACTIVE_PROXY_IS_TOR: AtomicBool = AtomicBool::new(false);

type ProxyAgentKey = (String, u64, u32);
static PROXY_AGENT_CACHE: LazyLock<Mutex<HashMap<ProxyAgentKey, ureq::Agent>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Updates the process-wide local HTTP tunnel proxy URL (`http://127.0.0.1:<port>`) and whether
/// it routes through Tor (`is_tor`) used by native `ureq` agents.
pub fn set_active_proxy_mode(proxy_url: Option<String>, is_tor: bool) {
    let cleaned = proxy_url.filter(|s| !s.trim().is_empty());
    let tor_flag = cleaned.is_some() && is_tor;
    ACTIVE_PROXY_IS_TOR.store(tor_flag, Ordering::Release);
    if let Ok(mut g) = ACTIVE_PROXY_URL.lock() {
        *g = cleaned;
    }
}

/// Updates the process-wide local HTTP tunnel proxy URL (`http://127.0.0.1:<port>`) used by
/// native `ureq` agents (translator, image downloader, remote AI, updater, HIBP, shield).
#[allow(dead_code)]
pub fn set_active_proxy_url(proxy_url: Option<String>) {
    set_active_proxy_mode(proxy_url, false);
}

/// Returns `true` when the active local proxy routes through Tor (so DNS must not leak locally).
pub fn active_proxy_is_tor() -> bool {
    ACTIVE_PROXY_IS_TOR.load(Ordering::Acquire)
}

/// Returns the active local tunnel proxy URL, if any.
pub fn active_proxy_url() -> Option<String> {
    ACTIVE_PROXY_URL.lock().ok().and_then(|g| g.clone())
}

/// Builds or retrieves a cached `ureq::Agent` optionally routed through `proxy_url`,
/// with explicit redirect limit.
pub fn build_proxy_ureq_agent(
    proxy_url: Option<&str>,
    timeout_secs: u64,
    redirects: u32,
) -> ureq::Agent {
    if let Some(raw_proxy) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        let key = (raw_proxy.to_string(), timeout_secs, redirects);
        if let Ok(guard) = PROXY_AGENT_CACHE.lock() {
            if let Some(cached) = guard.get(&key) {
                return cached.clone();
            }
        }
        if let Ok(proxy) = ureq::Proxy::new(raw_proxy) {
            let agent = ureq::AgentBuilder::new()
                .redirects(redirects)
                .timeout_connect(Duration::from_secs(timeout_secs.clamp(4, 10)))
                .timeout_read(Duration::from_secs(timeout_secs.max(5)))
                .timeout_write(Duration::from_secs(8))
                .timeout(Duration::from_secs(timeout_secs.max(5)))
                .proxy(proxy)
                .build();
            if let Ok(mut guard) = PROXY_AGENT_CACHE.lock() {
                if guard.len() >= 16 {
                    guard.clear();
                }
                guard.insert(key, agent.clone());
            }
            return agent;
        }
    }
    ureq::AgentBuilder::new()
        .redirects(redirects)
        .timeout_connect(Duration::from_secs(timeout_secs.clamp(4, 10)))
        .timeout_read(Duration::from_secs(timeout_secs.max(5)))
        .timeout_write(Duration::from_secs(8))
        .timeout(Duration::from_secs(timeout_secs.max(5)))
        .resolver(crate::updater::Ipv4FirstResolver)
        .build()
}

/// Clears all cached translations from the in-memory LRU translation cache.
pub fn clear_translation_cache() {
    if let Ok(mut map) = TRANSLATION_CACHE.lock() {
        map.clear();
    }
}

fn cache_get(lang: &str, text: &str) -> Option<String> {
    let mut map = TRANSLATION_CACHE.lock().ok()?;
    let entry = map.get_mut(&(lang.to_string(), text.to_string()))?;
    entry.1 = CACHE_CLOCK.fetch_add(1, Ordering::Relaxed);
    Some(entry.0.clone())
}

fn cache_put(lang: &str, text: &str, translated: String) {
    if let Ok(mut map) = TRANSLATION_CACHE.lock() {
        if map.len() >= MAX_CACHE_ENTRIES {
            // Half-evict the oldest entries by LRU touch counter (no sudden full-cache cliff)
            let mut ticks: Vec<u64> = map.values().map(|(_, t)| *t).collect();
            ticks.sort_unstable();
            let cutoff = ticks.get(ticks.len() / 2).copied().unwrap_or(u64::MAX);
            map.retain(|_, (_, t)| *t > cutoff);
        }
        let tick = CACHE_CLOCK.fetch_add(1, Ordering::Relaxed);
        map.insert((lang.to_string(), text.to_string()), (translated, tick));
    }
}

/// Verifies that all resolved socket addresses for a local/loopback target are strictly
/// loopback IPs (`IpAddr::is_loopback()`), blocking hosts-file or DNS rebinding to LAN/cloud IPs.
pub fn validate_loopback_socket_addrs(addrs: Vec<SocketAddr>) -> std::io::Result<Vec<SocketAddr>> {
    if addrs.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AddrNotAvailable,
            "Loopback host resolved to no IP addresses",
        ));
    }
    for sock in &addrs {
        if !sock.ip().is_loopback() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Blocked non-loopback destination IP for local endpoint",
            ));
        }
    }
    Ok(addrs)
}

struct LoopbackOnlyResolver;

impl ureq::Resolver for LoopbackOnlyResolver {
    fn resolve(&self, netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
        let addrs = crate::updater::resolve_netloc_ipv4_first(netloc)?;
        validate_loopback_socket_addrs(addrs)
    }
}

struct SsrfSafePublicResolver;

impl ureq::Resolver for SsrfSafePublicResolver {
    fn resolve(&self, netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
        let addrs = crate::updater::resolve_netloc_ipv4_first(netloc)?;
        if addrs.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AddrNotAvailable,
                "Host resolved to no IP addresses",
            ));
        }
        for sock in &addrs {
            if is_forbidden_ssrf_ip(sock.ip()) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "Blocked private/loopback/link-local destination IP",
                ));
            }
        }
        Ok(addrs)
    }
}

fn translate_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .resolver(SsrfSafePublicResolver)
            .redirects(0)
            .timeout_connect(Duration::from_secs(6))
            .timeout_read(Duration::from_secs(12))
            .timeout_write(Duration::from_secs(6))
            .timeout(Duration::from_secs(12))
            .build()
    })
}

fn image_download_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .resolver(SsrfSafePublicResolver)
            .redirects(0)
            .timeout_connect(Duration::from_secs(8))
            .timeout_read(Duration::from_secs(20))
            .timeout(Duration::from_secs(20))
            .build()
    })
}

fn ai_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .resolver(SsrfSafePublicResolver)
            .redirects(0)
            .timeout_connect(Duration::from_secs(8))
            .timeout_read(Duration::from_secs(60))
            .timeout_write(Duration::from_secs(8))
            .timeout(Duration::from_secs(60))
            .build()
    })
}

fn ai_local_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .resolver(LoopbackOnlyResolver)
            .redirects(0)
            .timeout_connect(Duration::from_secs(8))
            .timeout_read(Duration::from_secs(115))
            .timeout_write(Duration::from_secs(10))
            .timeout(Duration::from_secs(115))
            .build()
    })
}

fn ai_tags_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .resolver(LoopbackOnlyResolver)
            .redirects(0)
            .timeout_connect(Duration::from_secs(3))
            .timeout_read(Duration::from_secs(5))
            .timeout_write(Duration::from_secs(3))
            .timeout(Duration::from_secs(5))
            .build()
    })
}

fn ai_public_tags_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .resolver(SsrfSafePublicResolver)
            .redirects(0)
            .timeout_connect(Duration::from_secs(3))
            .timeout_read(Duration::from_secs(5))
            .timeout_write(Duration::from_secs(3))
            .timeout(Duration::from_secs(5))
            .build()
    })
}

fn active_translate_agent() -> ureq::Agent {
    match active_proxy_url() {
        Some(p) => build_proxy_ureq_agent(Some(&p), 12, 0),
        None => translate_agent().clone(),
    }
}

fn active_image_download_agent() -> ureq::Agent {
    match active_proxy_url() {
        Some(p) => build_proxy_ureq_agent(Some(&p), 20, 0),
        None => image_download_agent().clone(),
    }
}

fn active_ai_agent(is_loopback: bool) -> ureq::Agent {
    if is_loopback {
        return ai_local_agent().clone();
    }
    match active_proxy_url() {
        Some(p) => build_proxy_ureq_agent(Some(&p), 60, 0),
        None => ai_agent().clone(),
    }
}

/// Splits a batch-translated string back into individual segments, tolerating whitespace or
/// bracket variations inserted by translation backends around `AETHER_77`.
pub fn split_batch_translation(blob: &str, expected_count: usize) -> Option<Vec<String>> {
    if expected_count == 0 {
        return Some(Vec::new());
    }
    let exact: Vec<&str> = blob.split("⟪AETHER_77⟫").collect();
    if exact.len() == expected_count {
        return Some(exact.into_iter().map(|s| s.trim().to_string()).collect());
    }

    // Fallback: tolerate spaces inside delimiter, e.g. `⟪ AETHER_77 ⟫` or `<<AETHER_77>>` or `AETHER_77`
    let mut parts = Vec::new();
    let mut rest = blob;
    while let Some(pos) = rest.find("AETHER_77") {
        let before = rest[..pos].trim_end_matches(|c: char| {
            c.is_whitespace() || c == '⟪' || c == '<' || c == '[' || c == '('
        });
        parts.push(before.trim().to_string());
        let after = &rest[pos + "AETHER_77".len()..];
        rest = after.trim_start_matches(|c: char| {
            c.is_whitespace() || c == '⟫' || c == '>' || c == ']' || c == ')'
        });
    }
    parts.push(rest.trim().to_string());
    if parts.len() == expected_count {
        Some(parts)
    } else {
        None
    }
}

/// Sends text via POST form body (avoids 414 URI Too Long and URL/proxy query logging).
fn call_google_translate(text: &str, target_lang: &str) -> Result<String, String> {
    let encoded_tl: String = url::form_urlencoded::byte_serialize(target_lang.as_bytes()).collect();
    let endpoint = format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={encoded_tl}&dt=t"
    );

    let response = active_translate_agent()
        .post(&endpoint)
        .set(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
        )
        .set("X-Aether-No-Lan", "1")
        .send_form(&[("q", text)])
        .map_err(|e| {
            format!(
                "Translation request failed: {}",
                format_ureq_error(&endpoint, e)
            )
        })?;

    let mut body = String::new();
    response
        .into_reader()
        .take(512 * 1024)
        .read_to_string(&mut body)
        .map_err(|e| format!("Failed reading translation response: {e}"))?;

    let json: Value =
        serde_json::from_str(&body).map_err(|e| format!("Invalid translation JSON: {e}"))?;

    let mut out = String::new();
    if let Some(sentences) = json.get(0).and_then(|v| v.as_array()) {
        for seg in sentences {
            if let Some(piece) = seg.get(0).and_then(|v| v.as_str()) {
                out.push_str(piece);
            }
        }
    }
    if out.is_empty() {
        Ok(text.to_string())
    } else {
        Ok(out)
    }
}

const PRIVATE_TRANSLATION_BLOCKED_ERR: &str =
    "External translation is disabled in Private mode to prevent page text from leaving your device.";

/// Translates a single text snippet. Blocked in Private mode to prevent page text egress.
pub fn translate_single_scoped(
    text: &str,
    target_lang: &str,
    is_private: bool,
) -> Result<String, String> {
    if is_private {
        return Err(PRIVATE_TRANSLATION_BLOCKED_ERR.into());
    }
    let trimmed = text.trim();
    if trimmed.is_empty() || target_lang.trim().is_empty() {
        return Ok(text.to_string());
    }
    if let Some(cached) = cache_get(target_lang, trimmed) {
        return Ok(cached);
    }
    let translated = call_google_translate(trimmed, target_lang)?;
    cache_put(target_lang, trimmed, translated.clone());
    Ok(translated)
}

/// Translates a batch of DOM text strings in order, batching up to ~1800 chars per POST request.
/// Blocked in Private mode to prevent page text egress.
pub fn translate_batch_scoped(
    texts: Vec<String>,
    target_lang: &str,
    is_private: bool,
) -> Result<Vec<String>, String> {
    if is_private {
        return Err(PRIVATE_TRANSLATION_BLOCKED_ERR.into());
    }
    if texts.is_empty() || target_lang.trim().is_empty() {
        return Ok(texts);
    }

    let mut results = vec![String::new(); texts.len()];
    let mut pending_indices: Vec<usize> = Vec::new();

    for (idx, text) in texts.iter().enumerate() {
        let trimmed = text.trim();
        if trimmed.len() < 2 {
            results[idx] = text.clone();
            continue;
        }
        if let Some(cached) = cache_get(target_lang, trimmed) {
            results[idx] = cached;
            continue;
        }
        pending_indices.push(idx);
    }

    let mut chunk_indices: Vec<usize> = Vec::new();
    let mut chunk_chars = 0usize;

    let flush_chunk = |indices: &[usize], results: &mut [String]| -> Result<(), String> {
        if indices.is_empty() {
            return Ok(());
        }
        if indices.len() == 1 {
            let i = indices[0];
            let translated = translate_single_scoped(&texts[i], target_lang, is_private)?;
            results[i] = translated;
            return Ok(());
        }

        let joined = indices
            .iter()
            .map(|&i| texts[i].trim())
            .collect::<Vec<_>>()
            .join(BATCH_DELIM);

        let translated_blob = call_google_translate(&joined, target_lang)?;

        if let Some(parts) = split_batch_translation(&translated_blob, indices.len()) {
            for (&i, clean) in indices.iter().zip(parts) {
                cache_put(target_lang, texts[i].trim(), clean.clone());
                results[i] = clean;
            }
        } else {
            let mut failed_count = 0usize;
            let mut last_err: Option<String> = None;
            for &i in indices {
                match translate_single_scoped(&texts[i], target_lang, is_private) {
                    Ok(single) => results[i] = single,
                    Err(err) => {
                        failed_count += 1;
                        last_err = Some(err);
                    }
                }
            }
            if failed_count > 0 {
                return Err(format!(
                    "Batch translation fallback failed for {failed_count}/{} segments: {}",
                    indices.len(),
                    last_err.unwrap_or_else(|| "unknown error".into())
                ));
            }
        }
        Ok(())
    };

    for idx in pending_indices {
        let len = texts[idx].trim().len() + BATCH_DELIM.len();
        if !chunk_indices.is_empty() && chunk_chars + len > BATCH_CHAR_LIMIT {
            flush_chunk(&chunk_indices, &mut results)?;
            chunk_indices.clear();
            chunk_chars = 0;
        }
        chunk_indices.push(idx);
        chunk_chars += len;
    }
    flush_chunk(&chunk_indices, &mut results)?;

    Ok(results)
}

fn is_forbidden_ssrf_v4(ip: Ipv4Addr) -> bool {
    let oct = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        // 0.0.0.0/8 ("this network")
        || oct[0] == 0
        // Carrier-grade NAT 100.64.0.0/10
        || (oct[0] == 100 && (oct[1] & 0xC0) == 64)
        // IETF protocol assignments 192.0.0.0/24 & TEST-NET-1 192.0.2.0/24
        || (oct[0] == 192 && oct[1] == 0 && (oct[2] == 0 || oct[2] == 2))
        // Benchmarking 198.18.0.0/15
        || (oct[0] == 198 && (oct[1] == 18 || oct[1] == 19))
        // TEST-NET-2 198.51.100.0/24 & TEST-NET-3 203.0.113.0/24
        || (oct[0] == 198 && oct[1] == 51 && oct[2] == 100)
        || (oct[0] == 203 && oct[1] == 0 && oct[2] == 113)
        // Reserved / Future use 240.0.0.0/4
        || oct[0] >= 240
}

fn is_forbidden_ssrf_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_forbidden_ssrf_v4(v4);
    }
    let seg = ip.segments();
    let seg0 = seg[0];
    // IPv4-compatible / loopback / unspecified ::/96
    if seg[0..6] == [0, 0, 0, 0, 0, 0] {
        return true;
    }
    // NAT64 well-known prefix 64:ff9b::/96 (check embedded IPv4)
    if seg[0] == 0x0064 && seg[1] == 0xff9b && seg[2..6] == [0, 0, 0, 0] {
        let embedded = Ipv4Addr::new(
            (seg[6] >> 8) as u8,
            seg[6] as u8,
            (seg[7] >> 8) as u8,
            seg[7] as u8,
        );
        return is_forbidden_ssrf_v4(embedded);
    }
    // NAT64 local-use prefix 64:ff9b:1::/48
    if seg[0] == 0x0064 && seg[1] == 0xff9b && seg[2] == 0x0001 {
        return true;
    }
    // 6to4 prefix 2002::/16 (check embedded IPv4)
    if seg0 == 0x2002 {
        let embedded = Ipv4Addr::new(
            (seg[1] >> 8) as u8,
            seg[1] as u8,
            (seg[2] >> 8) as u8,
            seg[2] as u8,
        );
        return is_forbidden_ssrf_v4(embedded);
    }
    // Teredo 2001:0000::/32
    if seg0 == 0x2001 && seg[1] == 0x0000 {
        return true;
    }
    // Documentation 2001:db8::/32 & Benchmarking 2001:2::/48 & Discard 0100::/64
    if (seg0 == 0x2001 && (seg[1] == 0x0db8 || (seg[1] == 0x0002 && seg[2] == 0x0000)))
        || (seg0 == 0x0100 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0)
    {
        return true;
    }

    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        // Unique local fc00::/7
        || (seg0 & 0xFE00) == 0xFC00
        // Link-local fe80::/10
        || (seg0 & 0xFFC0) == 0xFE80
        // Deprecated site-local fec0::/10
        || (seg0 & 0xFFC0) == 0xFEC0
}

pub fn is_forbidden_ssrf_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_ssrf_v4(v4),
        IpAddr::V6(v6) => is_forbidden_ssrf_v6(v6),
    }
}

fn is_loopback_url_host(parsed: &url::Url) -> bool {
    match parsed.host() {
        Some(url::Host::Ipv4(v4)) => v4.is_loopback(),
        Some(url::Host::Ipv6(v6)) => v6.is_loopback(),
        Some(url::Host::Domain(d)) => {
            let dl = d.trim_end_matches('.').to_ascii_lowercase();
            dl == "localhost" || dl == "ip6-localhost"
        }
        None => false,
    }
}

fn validate_loopback_url_resolution(parsed: &url::Url) -> Result<(), String> {
    match parsed.host() {
        Some(url::Host::Ipv4(v4)) if v4.is_loopback() => Ok(()),
        Some(url::Host::Ipv6(v6)) if v6.is_loopback() => Ok(()),
        Some(url::Host::Domain(dom)) => {
            let port = parsed.port_or_known_default().unwrap_or(80);
            let addrs = crate::updater::resolve_host_port_ipv4_first(dom, port)
                .map_err(|e| format!("Loopback host resolution failed: {e}"))?;
            validate_loopback_socket_addrs(addrs)
                .map(|_| ())
                .map_err(|e| format!("Loopback SSRF validation failed: {e}"))
        }
        _ => Err("Endpoint host is not a valid loopback address".into()),
    }
}

fn validate_public_http_url(raw_url: &str) -> Result<url::Url, String> {
    validate_public_http_url_with_proxy(raw_url, active_proxy_url().is_some())
}

fn validate_public_http_url_with_proxy(
    raw_url: &str,
    proxy_configured: bool,
) -> Result<url::Url, String> {
    let parsed = url::Url::parse(raw_url).map_err(|_| "Invalid URL".to_string())?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return Err(format!("Blocked non-HTTP(S) URL scheme: {scheme}"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("URL credentials are not allowed".into());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "URL missing host".to_string())?;
    let host_lower = host.trim_end_matches('.').to_ascii_lowercase();
    if host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".internal")
        || host_lower.ends_with(".arpa")
        || matches!(
            host_lower.as_str(),
            "metadata.google.internal" | "metadata.goog" | "instance-data" | "metadata.azure.com"
        )
        || host_lower.ends_with(".metadata.google.internal")
        || host_lower.ends_with(".metadata.goog")
        || host_lower.ends_with(".instance-data")
        || host_lower.ends_with(".metadata.azure.com")
    {
        return Err("Blocked private/local host".into());
    }

    match parsed.host() {
        Some(url::Host::Ipv4(v4)) => {
            if is_forbidden_ssrf_v4(v4) {
                return Err("Blocked private/loopback/link-local IPv4".into());
            }
            return Ok(parsed);
        }
        Some(url::Host::Ipv6(v6)) => {
            if is_forbidden_ssrf_v6(v6) {
                return Err("Blocked private/loopback/link-local/NAT64 IPv6".into());
            }
            return Ok(parsed);
        }
        _ => {}
    }

    // Whenever ANY proxy is configured, skip local OS DNS resolution (literal IP checks above
    // still run) and rely on `X-Aether-No-Lan: 1` for tunnel-side SSRF enforcement without OS DNS leaks.
    if proxy_configured {
        return Ok(parsed);
    }

    let port = parsed.port_or_known_default().unwrap_or(443);
    let addrs = crate::updater::resolve_host_port_ipv4_first(host, port)
        .map_err(|e| format!("DNS resolution failed: {e}"))?;
    let mut resolved_any = false;
    for sock in addrs {
        resolved_any = true;
        if is_forbidden_ssrf_ip(sock.ip()) {
            return Err("Blocked private/loopback/link-local destination IP".into());
        }
    }
    if !resolved_any {
        return Err("Host resolved to no IP addresses".into());
    }
    Ok(parsed)
}

const SAFE_RASTER_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "avif", "bmp", "ico"];

fn safe_raster_ext_for_content_type(content_type: &str) -> Option<&'static str> {
    let ct = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match ct.as_str() {
        "image/png" => Some("png"),
        "image/jpeg" | "image/jpg" => Some("jpg"),
        "image/webp" => Some("webp"),
        "image/gif" => Some("gif"),
        "image/avif" => Some("avif"),
        "image/bmp" => Some("bmp"),
        "image/x-icon" | "image/vnd.microsoft.icon" => Some("ico"),
        _ => None, // Explicitly rejects image/svg+xml and all non-image types
    }
}

fn force_safe_image_filename(raw_name: &str, default_ext: &str) -> String {
    let safe_base = limiter::sanitize_filename(raw_name);
    let existing_ext = Path::new(&safe_base)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    if let Some(ext) = existing_ext {
        if SAFE_RASTER_EXTS.contains(&ext.as_str()) {
            return safe_base;
        }
    }
    let stem = Path::new(&safe_base)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("aether-image");
    format!("{stem}.{default_ext}")
}

/// Downloads an image URL to the user's Downloads folder with hop-by-hop SSRF protection
/// (`redirects(0)` + pre-hop validation), strict raster `image/*` validation (blocks SVG/executables),
/// hardened filename sanitization, and Windows MOTW.
pub fn download_image_to_dir(
    image_url: &str,
    download_dir: &Path,
) -> Result<(PathBuf, u64), String> {
    const MAX_REDIRECTS: usize = 5;
    let agent = active_image_download_agent();

    let mut current_url = validate_public_http_url(image_url)?;
    let mut final_resp = None;

    for _hop in 0..=MAX_REDIRECTS {
        let resp = match agent
            .get(current_url.as_str())
            .set(
                "User-Agent",
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
            )
            .set("X-Aether-No-Lan", "1")
            .call()
        {
            Ok(r) => r,
            Err(ureq::Error::Status(code, _)) => {
                return Err(format!("Image download failed with HTTP {code}"));
            }
            Err(e) => return Err(format!("Image download failed: {e}")),
        };

        let status = resp.status();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let loc = resp
                .header("Location")
                .ok_or_else(|| "Redirect missing Location header".to_string())?;
            let next_url = current_url
                .join(loc)
                .map_err(|_| "Invalid redirect Location URL".to_string())?;
            // Validate destination IP/host BEFORE making the redirected HTTP request
            current_url = validate_public_http_url(next_url.as_str())?;
            continue;
        }

        final_resp = Some(resp);
        break;
    }

    let resp = final_resp.ok_or_else(|| "Too many image redirects".to_string())?;

    let content_type = resp.content_type().to_ascii_lowercase();
    let Some(default_ext) = safe_raster_ext_for_content_type(&content_type) else {
        return Err(format!(
            "Refused unsafe or non-raster image Content-Type: {}",
            if content_type.is_empty() {
                "unknown"
            } else {
                &content_type
            }
        ));
    };

    let raw_name = current_url
        .path_segments()
        .and_then(|mut segs| segs.next_back().map(String::from))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            format!(
                "aether-image-{}.{default_ext}",
                aether_core::models::now_millis()
            )
        });

    let safe_name = force_safe_image_filename(&raw_name, default_ext);

    let _ = std::fs::create_dir_all(download_dir);

    if let Some(content_len) = resp
        .header("Content-Length")
        .and_then(|s| s.parse::<u64>().ok())
    {
        if content_len > MAX_IMAGE_BYTES {
            return Err("Image exceeds maximum allowed size (30 MB)".into());
        }
    }

    let mut bytes = Vec::new();
    resp.into_reader()
        .take(MAX_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Failed reading image bytes: {e}"))?;
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        return Err("Image exceeds maximum allowed size (30 MB)".into());
    }

    let (target, mut file) = create_unique_image_file(download_dir, &safe_name, default_ext)
        .map_err(|e| format!("Failed saving image: {e}"))?;
    file.write_all(&bytes)
        .map_err(|e| format!("Failed saving image: {e}"))?;
    drop(file);
    limiter::write_motw(&target, current_url.as_str());
    Ok((target, bytes.len() as u64))
}

fn create_unique_image_file(
    dir: &Path,
    safe_name: &str,
    default_ext: &str,
) -> std::io::Result<(PathBuf, std::fs::File)> {
    let stem = Path::new(safe_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("image");
    let ext = Path::new(safe_name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or(default_ext);
    let mut candidate = dir.join(safe_name);
    for counter in 1u32..=1000 {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                candidate = dir.join(format!("{stem} ({counter}).{ext}"));
            }
            Err(err) => return Err(err),
        }
    }
    let fallback = dir.join(format!(
        "{stem}-{}.{ext}",
        &uuid::Uuid::new_v4().to_string()[..8]
    ));
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&fallback)?;
    Ok((fallback, file))
}

const MAX_AI_ERROR_BODY_BYTES: u64 = 4096;

fn normalize_ollama_base_url(endpoint: &str) -> Result<(String, bool), String> {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return Ok(("http://127.0.0.1:11434".to_string(), true));
    }
    let mut parsed = url::Url::parse(trimmed).map_err(|_| "Invalid Ollama endpoint".to_string())?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Ollama endpoint must not include credentials".into());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("Ollama endpoint must not include query parameters or fragments".into());
    }
    let is_loopback = is_loopback_url_host(&parsed);
    if parsed.scheme() == "http" && !is_loopback {
        return Err(
            "Ollama http:// endpoints are restricted to loopback hosts; use https:// for remote hosts"
                .into(),
        );
    }
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("Ollama endpoint must use http (loopback) or https".into());
    }
    let trimmed_path = parsed.path().trim_end_matches('/');
    let base_path = trimmed_path
        .strip_suffix("/api/chat")
        .or_else(|| trimmed_path.strip_suffix("/api/tags"))
        .unwrap_or(trimmed_path)
        .trim_end_matches('/')
        .to_string();
    parsed.set_path(&base_path);
    let normalized = parsed.as_str().trim_end_matches('/').to_string();
    if is_loopback {
        validate_loopback_url_resolution(&parsed)?;
    } else {
        let _ = validate_public_http_url(&normalized)?;
    }
    Ok((normalized, is_loopback))
}

fn normalize_ai_chat_endpoint(provider: &str, endpoint: &str) -> Result<(String, bool), String> {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return match provider {
            "anthropic" => Ok(("https://api.anthropic.com/v1/messages".to_string(), false)),
            _ => Ok((
                "https://api.openai.com/v1/chat/completions".to_string(),
                false,
            )),
        };
    }
    let err_label = if provider == "anthropic" {
        "Invalid Anthropic endpoint"
    } else {
        "Invalid AI endpoint"
    };
    let mut parsed = url::Url::parse(trimmed).map_err(|_| err_label.to_string())?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(format!("{err_label}: credentials are not allowed"));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(format!(
            "{err_label}: query parameters and fragments are not allowed"
        ));
    }
    let is_local = is_loopback_url_host(&parsed);
    if provider == "anthropic" {
        if parsed.scheme() != "https" {
            return Err("Anthropic endpoint must use https://".into());
        }
        let path = parsed.path().trim_end_matches('/');
        let new_path = if path.ends_with("/v1/messages") {
            path.to_string()
        } else {
            format!("{path}/v1/messages")
        };
        parsed.set_path(&new_path);
    } else {
        if parsed.scheme() != "https" && !(parsed.scheme() == "http" && is_local) {
            return Err("Remote AI endpoints must use https://".into());
        }
        let path = parsed.path().trim_end_matches('/');
        let new_path = if path.ends_with("/chat/completions") {
            path.to_string()
        } else if path.ends_with("/v1") {
            format!("{path}/chat/completions")
        } else {
            format!("{path}/v1/chat/completions")
        };
        parsed.set_path(&new_path);
    }
    let target = parsed.to_string();
    if is_local {
        validate_loopback_url_resolution(&parsed)?;
    } else {
        let _ = validate_public_http_url(&target)?;
    }
    Ok((target, is_local))
}

fn read_ureq_status_body(resp: ureq::Response) -> String {
    let mut body = String::new();
    let _ = resp
        .into_reader()
        .take(MAX_AI_ERROR_BODY_BYTES)
        .read_to_string(&mut body);
    body
}

fn sanitize_url_for_error(raw_url: &str) -> String {
    if let Ok(mut parsed) = url::Url::parse(raw_url.trim()) {
        let _ = parsed.set_username("");
        let _ = parsed.set_password(None);
        parsed.set_query(None);
        parsed.set_fragment(None);
        return parsed.to_string();
    }
    let no_query = raw_url.split(['?', '#']).next().unwrap_or("").trim();
    if let Some((scheme, rest)) = no_query.split_once("://") {
        if let Some((_, host_and_path)) = rest.split_once('@') {
            return format!("{scheme}://{host_and_path}");
        }
    }
    no_query.to_string()
}

fn looks_like_html_body(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    (trimmed.starts_with('<') && trimmed.contains('>'))
        || lower.contains("<!doctype")
        || lower.contains("<html")
        || lower.contains("<head")
        || lower.contains("<body")
        || lower.contains("<script")
        || lower.contains("<title")
}

fn redact_sensitive_error_text(raw: &str) -> String {
    let mut out = raw.to_string();

    // Redact Bearer tokens and explicit Authorization / x-api-key header echoes
    for prefix in [
        "Bearer ",
        "bearer ",
        "Authorization:",
        "authorization:",
        "x-api-key:",
        "X-Api-Key:",
    ] {
        let mut search_from = 0usize;
        while let Some(rel) = out[search_from..].find(prefix) {
            let start = search_from + rel + prefix.len();
            let rest = &out[start..];
            let trimmed_ws = rest.len() - rest.trim_start().len();
            let val_start = start + trimmed_ws;
            let val_end = out[val_start..]
                .find(['\r', '\n', '"', '\'', ','])
                .map(|i| val_start + i)
                .unwrap_or(out.len());
            out.replace_range(val_start..val_end, "[REDACTED]");
            search_from = val_start + "[REDACTED]".len();
        }
    }

    // Redact query-style secret parameters such as ?key=..., api_key=..., token=..., secret=...
    for param in [
        "api_key=",
        "apikey=",
        "key=",
        "token=",
        "secret=",
        "password=",
    ] {
        let mut search_from = 0usize;
        while let Some(rel) = out[search_from..].to_ascii_lowercase().find(param) {
            let abs = search_from + rel;
            let prev_ok = abs == 0
                || out[..abs]
                    .chars()
                    .last()
                    .is_some_and(|c| !c.is_ascii_alphanumeric() && c != '_');
            if !prev_ok {
                search_from = abs + param.len();
                continue;
            }
            let val_start = abs + param.len();
            let val_end = out[val_start..]
                .find(|c: char| c.is_whitespace() || matches!(c, '&' | '"' | '\'' | ')' | ']'))
                .map(|i| val_start + i)
                .unwrap_or(out.len());
            out.replace_range(val_start..val_end, "[REDACTED]");
            search_from = val_start + "[REDACTED]".len();
        }
    }

    // Redact sk-... / sk-ant-... API keys
    let mut search_from = 0usize;
    while let Some(rel) = out[search_from..].find("sk-") {
        let start = search_from + rel;
        let tail = &out[start + 3..];
        let token_len = tail
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
            .unwrap_or(tail.len());
        if token_len >= 12 {
            out.replace_range(start..start + 3 + token_len, "[REDACTED_KEY]");
            search_from = start + "[REDACTED_KEY]".len();
        } else {
            search_from = start + 3;
        }
    }

    out
}

fn extract_error_detail_from_body(body: &str) -> Option<String> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        let candidate = v
            .get("error")
            .and_then(|e| e.as_str())
            .or_else(|| {
                v.get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(|m| m.as_str())
            })
            .or_else(|| v.get("message").and_then(|m| m.as_str()))
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(msg) = candidate {
            if looks_like_html_body(msg) {
                return None;
            }
            let clean: String = redact_sensitive_error_text(msg).chars().take(240).collect();
            return (!clean.is_empty()).then_some(clean);
        }
    }
    if looks_like_html_body(trimmed) {
        return None;
    }
    let clean: String = redact_sensitive_error_text(trimmed)
        .chars()
        .take(240)
        .collect();
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

fn format_http_status_error(url: &str, code: u16, reason: Option<&str>, body: &str) -> String {
    let safe_url = sanitize_url_for_error(url);
    let status_part = match reason.map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) => format!("HTTP {code} {r}"),
        None => format!("HTTP {code}"),
    };
    match extract_error_detail_from_body(body) {
        Some(detail) => format!("AI request to {safe_url} failed ({status_part}): {detail}"),
        None => format!("AI request to {safe_url} failed ({status_part})"),
    }
}

fn format_ureq_error(url: &str, err: ureq::Error) -> String {
    let safe_url = sanitize_url_for_error(url);
    match err {
        ureq::Error::Status(code, resp) => {
            let reason = resp.status_text().to_string();
            let body = read_ureq_status_body(resp);
            format_http_status_error(&safe_url, code, Some(&reason), &body)
        }
        ureq::Error::Transport(t) => {
            let sanitized = redact_sensitive_error_text(&t.to_string());
            format!("AI request to {safe_url} failed: {sanitized}")
        }
    }
}

/// Strips `<think>...</think>` reasoning blocks emitted by reasoning models.
/// If stripping leaves nothing non-whitespace, returns the trimmed original input.
fn strip_think_tags(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;
    while pos < input.len() {
        let Some(rel_start) = lower[pos..].find("<think>") else {
            out.push_str(&input[pos..]);
            break;
        };
        let start = pos + rel_start;
        out.push_str(&input[pos..start]);
        let after_open = start + "<think>".len();
        if let Some(rel_end) = lower[after_open..].find("</think>") {
            pos = after_open + rel_end + "</think>".len();
        } else {
            // Unclosed <think> tag: omit the trailing thinking block unless nothing preceded it
            break;
        }
    }
    let cleaned = out.trim();
    if !cleaned.is_empty() {
        cleaned.to_string()
    } else {
        input.trim().to_string()
    }
}

fn extract_ai_reply_text(parsed: &Value) -> Result<String, String> {
    if let Some(msg) = parsed.get("message") {
        if let Some(text) = msg.get("content").and_then(|v| v.as_str()) {
            let cleaned = strip_think_tags(text);
            if !cleaned.trim().is_empty() {
                return Ok(cleaned);
            }
        }
        if let Some(thinking) = msg.get("thinking").and_then(|v| v.as_str()) {
            let trimmed = thinking.trim();
            if !trimmed.is_empty() {
                return Ok(trimmed.to_string());
            }
        }
        return Err("AI returned an empty response".into());
    }

    if let Some(msg) = parsed
        .get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("message"))
    {
        if let Some(text) = msg.get("content").and_then(|v| v.as_str()) {
            let cleaned = strip_think_tags(text);
            if !cleaned.trim().is_empty() {
                return Ok(cleaned);
            }
        }
        if let Some(blocks) = msg.get("content").and_then(|v| v.as_array()) {
            if let Some(joined) = extract_text_from_blocks(blocks) {
                return Ok(joined);
            }
        }
        if let Some(reasoning) = msg
            .get("reasoning_content")
            .or_else(|| msg.get("reasoning"))
            .and_then(|v| v.as_str())
        {
            let trimmed = reasoning.trim();
            if !trimmed.is_empty() {
                return Ok(trimmed.to_string());
            }
        }
        return Err("AI returned an empty response".into());
    }

    if let Some(blocks) = parsed.get("content").and_then(|v| v.as_array()) {
        return extract_text_from_blocks(blocks)
            .ok_or_else(|| "AI returned an empty response".to_string());
    }

    fn extract_text_from_blocks(blocks: &[Value]) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        for blk in blocks {
            let blk_type = blk.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if !blk_type.is_empty() && blk_type != "text" {
                continue;
            }
            if let Some(text) = blk.get("text").and_then(|v| v.as_str()) {
                let cleaned = strip_think_tags(text);
                if !cleaned.trim().is_empty() {
                    parts.push(cleaned);
                }
            }
        }
        if !parts.is_empty() {
            return Some(parts.join("\n"));
        }
        for blk in blocks {
            if let Some(text) = blk.get("text").and_then(|v| v.as_str()) {
                let cleaned = strip_think_tags(text);
                if !cleaned.trim().is_empty() {
                    parts.push(cleaned);
                }
            }
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join("\n"))
        }
    }

    Err("AI response did not contain assistant text".into())
}

fn parse_ollama_tags_response(raw: &str) -> Result<Vec<String>, String> {
    let parsed: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid Ollama tags JSON response: {e}"))?;
    let mut models = Vec::new();
    if let Some(arr) = parsed.get("models").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
                let trimmed = name.trim();
                if !trimmed.is_empty() && !models.iter().any(|existing| existing == trimmed) {
                    models.push(trimmed.to_string());
                }
            }
        }
    }
    Ok(models)
}

fn apply_no_lan_header(req: ureq::Request, is_loopback: bool) -> ureq::Request {
    if is_loopback {
        req
    } else {
        req.set("X-Aether-No-Lan", "1")
    }
}

/// Discovers installed models from a local/remote Ollama instance (`/api/tags`).
pub fn list_ollama_models_sync(endpoint: &str) -> Result<Vec<String>, String> {
    let (base, is_loopback) = normalize_ollama_base_url(endpoint)?;
    let target = format!("{base}/api/tags");
    let agent = if is_loopback {
        ai_tags_agent().clone()
    } else if let Some(p) = active_proxy_url() {
        build_proxy_ureq_agent(Some(&p), 5, 0)
    } else {
        ai_public_tags_agent().clone()
    };

    let response = apply_no_lan_header(agent.get(&target), is_loopback)
        .call()
        .map_err(|e| format_ureq_error(&target, e))?;

    let mut raw = String::new();
    response
        .into_reader()
        .take(MAX_AI_RESPONSE_BYTES)
        .read_to_string(&mut raw)
        .map_err(|e| format!("Failed reading Ollama models response: {e}"))?;

    parse_ollama_tags_response(&raw)
}

/// Privacy-first AI Assistant proxy supporting local Ollama and BYOK OpenAI-compatible / Anthropic endpoints.
/// Enforces strict 115s local / 60s remote timeout and 1 MB response cap.
#[cfg_attr(not(test), allow(dead_code))]
pub fn ai_chat_sync(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[(String, String)],
) -> Result<String, String> {
    ai_chat_sync_cancellable(provider, endpoint, model, api_key, messages, None)
}

/// Resolves the default model name for a provider when `model` is empty.
pub fn effective_ai_model(provider: &str, model: &str) -> String {
    let trimmed = model.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    match provider.trim().to_ascii_lowercase().as_str() {
        "ollama" => "llama3.2".to_string(),
        "anthropic" => "claude-sonnet-4-20250514".to_string(),
        _ => "gpt-4o-mini".to_string(),
    }
}

/// Validates AI provider, endpoint, API key, and message list before starting a request.
pub fn validate_ai_chat_preflight(
    provider: &str,
    endpoint: &str,
    api_key: &str,
    messages: &[(String, String)],
    allow_empty_messages: bool,
) -> Result<(), String> {
    if !allow_empty_messages && messages.is_empty() {
        return Err("No messages provided".into());
    }
    let prov = provider.trim().to_ascii_lowercase();
    let trimmed_ep = endpoint.trim().trim_end_matches('/');
    match prov.as_str() {
        "ollama" => {
            let _ = normalize_ollama_base_url(endpoint)?;
        }
        "anthropic" => {
            let _ = normalize_ai_chat_endpoint("anthropic", trimmed_ep)?;
            if api_key.trim().is_empty() {
                return Err("Anthropic API key is required".into());
            }
            if !allow_empty_messages && !messages.iter().any(|(r, _)| r != "system") {
                return Err(
                    "At least one user or assistant message is required for Anthropic".into(),
                );
            }
        }
        _ => {
            let (target, is_local) = normalize_ai_chat_endpoint("openai", trimmed_ep)?;
            if !is_local && api_key.trim().is_empty() && target.contains("api.openai.com") {
                return Err("OpenAI API key is required".into());
            }
        }
    }
    Ok(())
}

fn open_ai_chat_response(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[(String, String)],
    stream: bool,
) -> Result<ureq::Response, String> {
    validate_ai_chat_preflight(provider, endpoint, api_key, messages, false)?;
    let prov = provider.trim().to_ascii_lowercase();
    let trimmed_ep = endpoint.trim().trim_end_matches('/');
    let model_name = effective_ai_model(&prov, model);

    match prov.as_str() {
        "ollama" => {
            let (base, is_loopback) = normalize_ollama_base_url(endpoint)?;
            let target = format!("{base}/api/chat");
            let msg_json: Vec<Value> = messages
                .iter()
                .map(|(r, c)| json!({ "role": r, "content": c }))
                .collect();
            let agent = active_ai_agent(is_loopback);
            let body_with_think = json!({
                "model": model_name,
                "messages": msg_json,
                "stream": stream,
                "think": false,
            });
            match apply_no_lan_header(agent.post(&target), is_loopback)
                .set("Content-Type", "application/json")
                .send_json(body_with_think)
            {
                Ok(resp) => Ok(resp),
                Err(ureq::Error::Status(400, resp)) => {
                    let reason = resp.status_text().to_string();
                    let err_body = read_ureq_status_body(resp);
                    if err_body.to_ascii_lowercase().contains("think") {
                        let fallback_body = json!({
                            "model": model_name,
                            "messages": msg_json,
                            "stream": stream,
                        });
                        apply_no_lan_header(agent.post(&target), is_loopback)
                            .set("Content-Type", "application/json")
                            .send_json(fallback_body)
                            .map_err(|e| format_ureq_error(&target, e))
                    } else {
                        Err(format_http_status_error(
                            &target,
                            400,
                            Some(&reason),
                            &err_body,
                        ))
                    }
                }
                Err(e) => Err(format_ureq_error(&target, e)),
            }
        }
        "anthropic" => {
            let (target, is_local) = normalize_ai_chat_endpoint("anthropic", trimmed_ep)?;
            let mut system_parts = Vec::new();
            let mut conv_msgs = Vec::new();
            for (r, c) in messages {
                if r == "system" {
                    system_parts.push(c.as_str());
                } else {
                    conv_msgs.push(json!({ "role": r, "content": c }));
                }
            }
            let mut req = apply_no_lan_header(active_ai_agent(is_local).post(&target), is_local)
                .set("Content-Type", "application/json")
                .set("x-api-key", api_key.trim())
                .set("anthropic-version", "2023-06-01");
            if stream {
                req = req.set("Accept", "text/event-stream");
            }
            let mut body = json!({
                "model": model_name,
                "max_tokens": 1024,
                "messages": conv_msgs,
            });
            if stream {
                body["stream"] = json!(true);
            }
            if !system_parts.is_empty() {
                body["system"] = json!(system_parts.join("\n"));
            }
            req.send_json(body)
                .map_err(|e| format_ureq_error(&target, e))
        }
        _ => {
            let (target, is_local) = normalize_ai_chat_endpoint("openai", trimmed_ep)?;
            let mut req = apply_no_lan_header(active_ai_agent(is_local).post(&target), is_local)
                .set("Content-Type", "application/json");
            if stream {
                req = req.set("Accept", "text/event-stream");
            }
            if !api_key.trim().is_empty() {
                req = req.set("Authorization", &format!("Bearer {}", api_key.trim()));
            }
            let msg_json: Vec<Value> = messages
                .iter()
                .map(|(r, c)| json!({ "role": r, "content": c }))
                .collect();
            let body = json!({
                "model": model_name,
                "messages": msg_json,
                "stream": stream,
            });
            req.send_json(body)
                .map_err(|e| format_ureq_error(&target, e))
        }
    }
}

/// Stateful streaming sanitizer that suppresses `<think>...</think>` blocks across
/// arbitrary chunk boundaries while capturing reasoning text for reasoning-only fallback.
#[derive(Default)]
pub(crate) struct StreamingThinkFilter {
    in_think: bool,
    tag_tail: String,
    visible: String,
    thinking: String,
    trim_next_ws: bool,
}

impl StreamingThinkFilter {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    fn push_thinking(&mut self, text: &str) {
        if text.is_empty() || self.thinking.len() >= MAX_THINK_FALLBACK_BYTES {
            return;
        }
        let remaining = MAX_THINK_FALLBACK_BYTES - self.thinking.len();
        if text.len() <= remaining {
            self.thinking.push_str(text);
        } else {
            let mut cut = remaining;
            while cut > 0 && !text.is_char_boundary(cut) {
                cut -= 1;
            }
            self.thinking.push_str(&text[..cut]);
        }
    }

    fn emit_visible(&mut self, out: &mut String, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.trim_next_ws {
            let should_trim = self.visible.trim().is_empty()
                || self
                    .visible
                    .chars()
                    .last()
                    .is_some_and(|c| c.is_whitespace());
            if should_trim {
                let trimmed = text.trim_start();
                if trimmed.is_empty() {
                    return;
                }
                self.trim_next_ws = false;
                self.visible.push_str(trimmed);
                out.push_str(trimmed);
                return;
            }
            self.trim_next_ws = false;
        }
        self.visible.push_str(text);
        out.push_str(text);
    }

    pub(crate) fn push_reasoning(&mut self, text: &str) {
        self.push_thinking(text);
    }

    pub(crate) fn push(&mut self, chunk: &str) -> String {
        if chunk.is_empty() {
            return String::new();
        }
        self.tag_tail.push_str(chunk);
        let mut out = String::new();

        while !self.tag_tail.is_empty() {
            let target_tag = if self.in_think { "</think>" } else { "<think>" };
            let Some(lt_idx) = self.tag_tail.find('<') else {
                let rest = std::mem::take(&mut self.tag_tail);
                if self.in_think {
                    self.push_thinking(&rest);
                } else {
                    self.emit_visible(&mut out, &rest);
                }
                break;
            };

            if lt_idx > 0 {
                let prefix = self.tag_tail[..lt_idx].to_string();
                self.tag_tail.drain(..lt_idx);
                if self.in_think {
                    self.push_thinking(&prefix);
                } else {
                    self.emit_visible(&mut out, &prefix);
                }
            }

            if self.tag_tail.len() < target_tag.len() {
                if target_tag[..self.tag_tail.len()].eq_ignore_ascii_case(&self.tag_tail) {
                    break;
                }
                self.tag_tail.drain(..1);
                if self.in_think {
                    self.push_thinking("<");
                } else {
                    self.emit_visible(&mut out, "<");
                }
            } else if self.tag_tail[..target_tag.len()].eq_ignore_ascii_case(target_tag) {
                self.tag_tail.drain(..target_tag.len());
                if self.in_think {
                    self.in_think = false;
                    self.trim_next_ws = true;
                } else {
                    self.in_think = true;
                }
            } else {
                self.tag_tail.drain(..1);
                if self.in_think {
                    self.push_thinking("<");
                } else {
                    self.emit_visible(&mut out, "<");
                }
            }
        }

        out
    }

    /// Flushes any buffered partial tag tail and resolves final text (or reasoning-only fallback).
    pub(crate) fn finish(mut self) -> Result<(String, String), String> {
        let mut trailing = String::new();
        if !self.tag_tail.is_empty() {
            let tail = std::mem::take(&mut self.tag_tail);
            if self.in_think {
                self.push_thinking(&tail);
            } else {
                self.emit_visible(&mut trailing, &tail);
            }
        }
        let cleaned = self.visible.trim();
        if !cleaned.is_empty() {
            return Ok((trailing, cleaned.to_string()));
        }
        let fallback = self.thinking.trim();
        if !fallback.is_empty() {
            return Ok((fallback.to_string(), fallback.to_string()));
        }
        Err("AI returned an empty response".into())
    }
}

struct StreamBatcher<F: FnMut(&str, &str)> {
    pending_delta: String,
    full_text: String,
    last_flush: Instant,
    emitted_any: bool,
    on_chunk: F,
}

impl<F: FnMut(&str, &str)> StreamBatcher<F> {
    fn new(on_chunk: F) -> Self {
        Self {
            pending_delta: String::new(),
            full_text: String::new(),
            last_flush: Instant::now(),
            emitted_any: false,
            on_chunk,
        }
    }

    fn push(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        self.pending_delta.push_str(delta);
        self.full_text.push_str(delta);
        if !self.emitted_any
            || self.pending_delta.len() >= AI_STREAM_COALESCE_BYTES
            || self.last_flush.elapsed() >= AI_STREAM_COALESCE_WINDOW
        {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if self.pending_delta.is_empty() {
            return;
        }
        (self.on_chunk)(&self.pending_delta, &self.full_text);
        self.pending_delta.clear();
        self.last_flush = Instant::now();
        self.emitted_any = true;
    }
}

fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    max_line_bytes: usize,
    total_bytes: &mut usize,
    max_total_bytes: usize,
) -> Result<Option<String>, String> {
    let mut buf = Vec::new();
    loop {
        let available = reader
            .fill_buf()
            .map_err(|e| format!("Failed reading AI stream: {e}"))?;
        if available.is_empty() {
            if buf.is_empty() {
                return Ok(None);
            }
            break;
        }
        if let Some(nl_pos) = available.iter().position(|&b| b == b'\n') {
            let take_len = nl_pos + 1;
            if buf.len() + take_len > max_line_bytes {
                return Err(format!(
                    "AI stream line exceeded {} KiB limit",
                    max_line_bytes / 1024
                ));
            }
            if *total_bytes + take_len > max_total_bytes {
                return Err(format!(
                    "AI stream response exceeded {} MiB limit",
                    max_total_bytes / (1024 * 1024)
                ));
            }
            buf.extend_from_slice(&available[..take_len]);
            *total_bytes += take_len;
            reader.consume(take_len);
            break;
        } else {
            let take_len = available.len();
            if buf.len() + take_len > max_line_bytes {
                return Err(format!(
                    "AI stream line exceeded {} KiB limit",
                    max_line_bytes / 1024
                ));
            }
            if *total_bytes + take_len > max_total_bytes {
                return Err(format!(
                    "AI stream response exceeded {} MiB limit",
                    max_total_bytes / (1024 * 1024)
                ));
            }
            buf.extend_from_slice(available);
            *total_bytes += take_len;
            reader.consume(take_len);
        }
    }
    let line = String::from_utf8(buf).map_err(|e| format!("Invalid UTF-8 in AI stream: {e}"))?;
    Ok(Some(line))
}

fn extract_stream_error_message(parsed: &Value) -> Option<String> {
    if let Some(err) = parsed.get("error") {
        if let Some(msg) = err.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            return Some(msg.to_string());
        }
        if let Some(msg) = err
            .get("message")
            .and_then(|m| m.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(msg.to_string());
        }
        return Some("AI provider returned a stream error".to_string());
    }
    None
}

fn parse_ollama_ndjson_stream<R: BufRead, F: FnMut(&str, &str)>(
    mut reader: R,
    cancel_flag: Option<&AtomicBool>,
    on_chunk: F,
) -> Result<String, String> {
    let mut filter = StreamingThinkFilter::new();
    let mut batcher = StreamBatcher::new(on_chunk);
    let mut total_bytes = 0usize;

    loop {
        if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
            return Err("Request cancelled".into());
        }
        let Some(line) = read_bounded_line(
            &mut reader,
            MAX_AI_STREAM_LINE_BYTES,
            &mut total_bytes,
            MAX_AI_STREAM_BYTES,
        )?
        else {
            break;
        };
        if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
            return Err("Request cancelled".into());
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parsed: Value = serde_json::from_str(trimmed)
            .map_err(|e| format!("Invalid Ollama stream JSON: {e}"))?;
        if let Some(err) = extract_stream_error_message(&parsed) {
            return Err(err);
        }
        if let Some(thinking) = parsed
            .get("message")
            .and_then(|m| m.get("thinking"))
            .or_else(|| parsed.get("thinking"))
            .and_then(|t| t.as_str())
        {
            filter.push_reasoning(thinking);
        }
        if let Some(text) = parsed
            .get("message")
            .and_then(|m| m.get("content"))
            .or_else(|| parsed.get("response"))
            .and_then(|c| c.as_str())
        {
            let visible = filter.push(text);
            batcher.push(&visible);
        }
        if parsed.get("done").and_then(|d| d.as_bool()) == Some(true) {
            break;
        }
    }

    let (trailing, final_text) = filter.finish()?;
    batcher.push(&trailing);
    batcher.flush();
    Ok(final_text)
}

fn parse_openai_sse_stream<R: BufRead, F: FnMut(&str, &str)>(
    mut reader: R,
    cancel_flag: Option<&AtomicBool>,
    on_chunk: F,
) -> Result<String, String> {
    let mut filter = StreamingThinkFilter::new();
    let mut batcher = StreamBatcher::new(on_chunk);
    let mut total_bytes = 0usize;

    loop {
        if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
            return Err("Request cancelled".into());
        }
        let Some(line) = read_bounded_line(
            &mut reader,
            MAX_AI_STREAM_LINE_BYTES,
            &mut total_bytes,
            MAX_AI_STREAM_BYTES,
        )?
        else {
            break;
        };
        if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
            return Err("Request cancelled".into());
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() || trimmed.starts_with(':') {
            continue;
        }
        let Some(rest) = trimmed.strip_prefix("data:") else {
            continue;
        };
        let payload = rest.trim();
        if payload.is_empty() {
            continue;
        }
        if payload == "[DONE]" {
            break;
        }
        let parsed: Value = serde_json::from_str(payload)
            .map_err(|e| format!("Invalid OpenAI stream JSON: {e}"))?;
        if let Some(err) = extract_stream_error_message(&parsed) {
            return Err(err);
        }
        if let Some(choice) = parsed.get("choices").and_then(|c| c.get(0)) {
            if let Some(delta) = choice.get("delta") {
                if let Some(reasoning) = delta
                    .get("reasoning_content")
                    .or_else(|| delta.get("reasoning"))
                    .and_then(|v| v.as_str())
                {
                    filter.push_reasoning(reasoning);
                }
                if let Some(text) = delta.get("content").and_then(|v| v.as_str()) {
                    let visible = filter.push(text);
                    batcher.push(&visible);
                } else if let Some(blocks) = delta.get("content").and_then(|v| v.as_array()) {
                    for blk in blocks {
                        let blk_type = blk.get("type").and_then(|v| v.as_str()).unwrap_or("");
                        if !blk_type.is_empty() && blk_type != "text" {
                            continue;
                        }
                        if let Some(text) = blk.get("text").and_then(|v| v.as_str()) {
                            let visible = filter.push(text);
                            batcher.push(&visible);
                        }
                    }
                }
            } else if let Some(msg) = choice.get("message") {
                if let Some(text) = msg.get("content").and_then(|v| v.as_str()) {
                    let visible = filter.push(text);
                    batcher.push(&visible);
                }
            }
        }
    }

    let (trailing, final_text) = filter.finish()?;
    batcher.push(&trailing);
    batcher.flush();
    Ok(final_text)
}

fn parse_anthropic_sse_stream<R: BufRead, F: FnMut(&str, &str)>(
    mut reader: R,
    cancel_flag: Option<&AtomicBool>,
    on_chunk: F,
) -> Result<String, String> {
    let mut filter = StreamingThinkFilter::new();
    let mut batcher = StreamBatcher::new(on_chunk);
    let mut total_bytes = 0usize;
    let mut current_event = String::new();

    loop {
        if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
            return Err("Request cancelled".into());
        }
        let Some(line) = read_bounded_line(
            &mut reader,
            MAX_AI_STREAM_LINE_BYTES,
            &mut total_bytes,
            MAX_AI_STREAM_BYTES,
        )?
        else {
            break;
        };
        if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
            return Err("Request cancelled".into());
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            current_event.clear();
            continue;
        }
        if trimmed.starts_with(':') {
            continue;
        }
        if let Some(ev) = trimmed.strip_prefix("event:") {
            current_event = ev.trim().to_string();
            continue;
        }
        let Some(rest) = trimmed.strip_prefix("data:") else {
            continue;
        };
        let payload = rest.trim();
        if payload.is_empty() {
            continue;
        }
        let parsed: Value = serde_json::from_str(payload)
            .map_err(|e| format!("Invalid Anthropic stream JSON: {e}"))?;
        let ev_type = parsed
            .get("type")
            .and_then(|t| t.as_str())
            .unwrap_or(current_event.as_str());
        if ev_type == "error" || parsed.get("error").is_some() {
            let err_msg = extract_stream_error_message(&parsed)
                .unwrap_or_else(|| "Anthropic stream error".to_string());
            return Err(err_msg);
        }
        if ev_type == "content_block_delta" {
            if let Some(delta) = parsed.get("delta") {
                let delta_type = delta.get("type").and_then(|t| t.as_str()).unwrap_or("");
                if delta_type == "text_delta" {
                    if let Some(text) = delta.get("text").and_then(|t| t.as_str()) {
                        let visible = filter.push(text);
                        batcher.push(&visible);
                    }
                } else if delta_type == "thinking_delta" {
                    if let Some(thinking) = delta.get("thinking").and_then(|t| t.as_str()) {
                        filter.push_reasoning(thinking);
                    }
                }
            }
        } else if ev_type == "message_stop" {
            break;
        }
    }

    let (trailing, final_text) = filter.finish()?;
    batcher.push(&trailing);
    batcher.flush();
    Ok(final_text)
}

/// Streaming variant of [`ai_chat_sync_cancellable`] parsing Ollama NDJSON and
/// OpenAI/Anthropic SSE line-by-line, filtering `<think>...</think>` blocks safely across
/// chunk boundaries, coalescing high-frequency tokens, and honoring `cancel_flag`.
pub fn ai_chat_stream_cancellable<F>(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[(String, String)],
    cancel_flag: Option<&AtomicBool>,
    on_chunk: F,
) -> Result<String, String>
where
    F: FnMut(&str, &str),
{
    if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
        return Err("Request cancelled".into());
    }
    let response = open_ai_chat_response(provider, endpoint, model, api_key, messages, true)?;
    let reader = BufReader::new(response.into_reader());
    match provider.trim().to_ascii_lowercase().as_str() {
        "ollama" => parse_ollama_ndjson_stream(reader, cancel_flag, on_chunk),
        "anthropic" => parse_anthropic_sse_stream(reader, cancel_flag, on_chunk),
        _ => parse_openai_sse_stream(reader, cancel_flag, on_chunk),
    }
}

/// Cancellable variant of [`ai_chat_sync`] checking `cancel_flag` before the HTTP call
/// and between response body read chunks so `ai:cancel` aborts in-flight requests cleanly.
pub fn ai_chat_sync_cancellable(
    provider: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    messages: &[(String, String)],
    cancel_flag: Option<&AtomicBool>,
) -> Result<String, String> {
    if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
        return Err("Request cancelled".into());
    }

    let response = open_ai_chat_response(provider, endpoint, model, api_key, messages, false)?;

    let mut reader = response.into_reader().take(MAX_AI_RESPONSE_BYTES);
    let mut raw_bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if cancel_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
            return Err("Request cancelled".into());
        }
        let n = reader
            .read(&mut chunk)
            .map_err(|e| format!("Failed reading AI response: {e}"))?;
        if n == 0 {
            break;
        }
        raw_bytes.extend_from_slice(&chunk[..n]);
    }
    let raw =
        String::from_utf8(raw_bytes).map_err(|e| format!("Failed reading AI response: {e}"))?;

    let parsed: Value =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid AI response JSON: {e}"))?;

    extract_ai_reply_text(&parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_svg_and_forces_safe_raster_extension() {
        assert_eq!(
            safe_raster_ext_for_content_type("image/png; charset=utf-8"),
            Some("png")
        );
        assert_eq!(safe_raster_ext_for_content_type("image/jpeg"), Some("jpg"));
        assert_eq!(safe_raster_ext_for_content_type("image/svg+xml"), None);
        assert_eq!(safe_raster_ext_for_content_type("text/html"), None);

        assert_eq!(
            force_safe_image_filename("dropper.exe", "png"),
            "dropper.png"
        );
        assert_eq!(
            force_safe_image_filename("payload.svg", "webp"),
            "payload.webp"
        );
        assert_eq!(force_safe_image_filename("photo.jpg", "png"), "photo.jpg");
    }

    #[test]
    fn blocks_ssrf_loopback_and_private_ips() {
        assert!(validate_public_http_url("http://127.0.0.1:11434/api").is_err());
        assert!(validate_public_http_url("http://localhost:8080/a.png").is_err());
        assert!(validate_public_http_url("http://169.254.169.254/latest/meta-data/").is_err());
        assert!(validate_public_http_url("file:///C:/Windows/win.ini").is_err());
        // Extended IPv4/IPv6/NAT64 SSRF checks
        assert!(validate_public_http_url("http://0.0.0.1/a.png").is_err());
        assert!(validate_public_http_url("http://198.18.0.1/a.png").is_err());
        assert!(validate_public_http_url("http://[64:ff9b::127.0.0.1]/a.png").is_err());
        assert!(validate_public_http_url("http://[64:ff9b::169.254.169.254]/a.png").is_err());
        assert!(validate_public_http_url("http://[64:ff9b:1::1]/a.png").is_err());
        assert!(validate_public_http_url("http://[2002:7f00:0001::]/a.png").is_err());
        assert!(validate_public_http_url("http://[fc00::1]/a.png").is_err());
        assert!(!is_forbidden_ssrf_ip("8.8.8.8".parse().unwrap()));
        assert!(!is_forbidden_ssrf_ip("64:ff9b::0808:0808".parse().unwrap()));
        // Cloud metadata hostnames must be blocked explicitly before proxy check
        assert!(
            validate_public_http_url("http://metadata.google.internal/computeMetadata/v1/")
                .is_err()
        );
        assert!(validate_public_http_url("http://metadata.goog/computeMetadata/v1/").is_err());
        assert!(validate_public_http_url("http://instance-data/latest/meta-data/").is_err());
        assert!(validate_public_http_url("https://metadata.azure.com/metadata/instance").is_err());
    }

    #[test]
    fn ssrf_safe_public_resolver_blocks_private_loopback_and_allows_public_ip() {
        use ureq::Resolver;
        let resolver = SsrfSafePublicResolver;

        for blocked in [
            "127.0.0.1:443",
            "169.254.169.254:80",
            "[::1]:443",
            "localhost:80",
        ] {
            let err = resolver
                .resolve(blocked)
                .expect_err("expected private/loopback target to be rejected");
            assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        }

        let allowed = resolver
            .resolve("93.184.216.34:443")
            .expect("public IP literal should resolve");
        assert_eq!(
            allowed,
            vec!["93.184.216.34:443".parse::<SocketAddr>().unwrap()]
        );
    }

    #[test]
    fn ollama_rejects_remote_http_and_splits_mutated_batch_delimiters() {
        let msgs = vec![("user".to_string(), "hi".to_string())];
        let err = ai_chat_sync("ollama", "http://192.168.1.50:11434", "llama3.2", "", &msgs);
        assert!(err.is_err());

        let parts = split_batch_translation("Merhaba ⟪ AETHER_77 ⟫ Dünya\n<<AETHER_77>>Test", 3)
            .expect("should parse whitespace-mutated batch delimiters");
        assert_eq!(parts, vec!["Merhaba", "Dünya", "Test"]);
    }

    #[test]
    fn reuses_persistent_ureq_agents_across_calls() {
        assert!(std::ptr::eq(translate_agent(), translate_agent()));
        assert!(std::ptr::eq(image_download_agent(), image_download_agent()));
        assert!(std::ptr::eq(ai_agent(), ai_agent()));
        assert!(std::ptr::eq(ai_local_agent(), ai_local_agent()));
        assert!(std::ptr::eq(ai_tags_agent(), ai_tags_agent()));
    }

    #[test]
    fn extracts_ai_reply_text_across_thinking_and_empty_variants() {
        let normal = json!({ "message": { "role": "assistant", "content": "Merhaba!" } });
        assert_eq!(extract_ai_reply_text(&normal).unwrap(), "Merhaba!");

        let with_think = json!({
            "message": { "content": "<think>internal reasoning</think>\nFinal answer." }
        });
        assert_eq!(extract_ai_reply_text(&with_think).unwrap(), "Final answer.");

        let thinking_fallback = json!({
            "message": { "content": "   ", "thinking": "Step 1: consider options." }
        });
        assert_eq!(
            extract_ai_reply_text(&thinking_fallback).unwrap(),
            "Step 1: consider options."
        );

        let empty_both = json!({ "message": { "content": "", "thinking": "  " } });
        assert!(extract_ai_reply_text(&empty_both).is_err());

        let openai_reasoning = json!({
            "choices": [{ "message": { "content": "", "reasoning_content": "Reasoned reply" } }]
        });
        assert_eq!(
            extract_ai_reply_text(&openai_reasoning).unwrap(),
            "Reasoned reply"
        );

        let openai_blocks = json!({
            "choices": [{
                "message": {
                    "content": [
                        { "type": "reasoning", "text": "internal" },
                        { "type": "text", "text": "OpenAI block reply" }
                    ]
                }
            }]
        });
        assert_eq!(
            extract_ai_reply_text(&openai_blocks).unwrap(),
            "OpenAI block reply"
        );

        let anthropic_blocks = json!({
            "content": [
                { "type": "thinking", "thinking": "hidden" },
                { "type": "text", "text": "Visible Claude text" }
            ]
        });
        assert_eq!(
            extract_ai_reply_text(&anthropic_blocks).unwrap(),
            "Visible Claude text"
        );
    }

    #[test]
    fn ai_chat_sync_validates_provider_preflight_requirements() {
        let sys_only = vec![("system".to_string(), "Be concise".to_string())];
        let err_key = ai_chat_sync("anthropic", "", "", "", &sys_only).unwrap_err();
        assert!(err_key.contains("Anthropic API key"));

        let err_msg = ai_chat_sync("anthropic", "", "", "sk-test", &sys_only).unwrap_err();
        assert!(err_msg.contains("user or assistant message"));

        let user_msg = vec![("user".to_string(), "Hello".to_string())];
        let err_openai = ai_chat_sync("openai", "", "", "", &user_msg).unwrap_err();
        assert!(err_openai.contains("OpenAI API key"));
    }

    #[test]
    fn parses_ollama_tags_and_error_bodies_and_normalizes_endpoint() {
        let raw_tags = r#"{"models":[{"name":"qwen3.5:9b"},{"name":"moondream:latest"},{"name":"qwen3.5:9b"},{"name":""}]}"#;
        assert_eq!(
            parse_ollama_tags_response(raw_tags).unwrap(),
            vec!["qwen3.5:9b".to_string(), "moondream:latest".to_string()]
        );
        assert!(parse_ollama_tags_response(r#"{"models":[]}"#)
            .unwrap()
            .is_empty());

        assert_eq!(
            extract_error_detail_from_body(r#"{"error":"model 'llama3.2' not found"}"#),
            Some("model 'llama3.2' not found".to_string())
        );
        assert_eq!(
            extract_error_detail_from_body(r#"{"error":{"message":"invalid api key"}}"#),
            Some("invalid api key".to_string())
        );
        assert_eq!(
            extract_error_detail_from_body("Gateway timeout"),
            Some("Gateway timeout".to_string())
        );

        assert_eq!(
            normalize_ollama_base_url("").unwrap(),
            ("http://127.0.0.1:11434".to_string(), true)
        );
        assert_eq!(
            normalize_ollama_base_url("http://localhost:11434/api/chat/").unwrap(),
            ("http://localhost:11434".to_string(), true)
        );
        assert_eq!(
            normalize_ollama_base_url("http://127.0.0.1:11434/api/tags").unwrap(),
            ("http://127.0.0.1:11434".to_string(), true)
        );
        assert!(normalize_ollama_base_url("http://192.168.1.50:11434").is_err());
    }

    #[test]
    fn ai_endpoints_and_public_validator_reject_ssrf_userinfo_and_query_smuggling() {
        assert!(validate_public_http_url("https://user:pass@8.8.8.8/image.png").is_err());
        assert!(validate_public_http_url("https://user@8.8.8.8/image.png").is_err());

        assert!(normalize_ollama_base_url("https://10.0.0.1:11434").is_err());
        assert!(normalize_ollama_base_url("https://169.254.169.254/latest").is_err());
        assert!(normalize_ollama_base_url("https://metadata.internal").is_err());
        assert!(normalize_ollama_base_url("http://localhost:11434?x=1").is_err());
        assert!(normalize_ollama_base_url("http://user@localhost:11434").is_err());

        assert!(normalize_ai_chat_endpoint("anthropic", "http://api.anthropic.com").is_err());
        assert!(normalize_ai_chat_endpoint("anthropic", "https://169.254.169.254").is_err());
        assert!(normalize_ai_chat_endpoint("anthropic", "https://127.0.0.1:8443/v1?x=1").is_err());
        assert!(normalize_ai_chat_endpoint("anthropic", "https://user@8.8.8.8").is_err());
        assert_eq!(
            normalize_ai_chat_endpoint("anthropic", "").unwrap(),
            ("https://api.anthropic.com/v1/messages".to_string(), false)
        );
        assert_eq!(
            normalize_ai_chat_endpoint("anthropic", "https://127.0.0.1:8443/proxy").unwrap(),
            ("https://127.0.0.1:8443/proxy/v1/messages".to_string(), true)
        );

        assert!(normalize_ai_chat_endpoint("openai", "https://192.168.1.10/v1").is_err());
        assert!(normalize_ai_chat_endpoint("openai", "http://127.0.0.1:8080/#frag").is_err());
        assert_eq!(
            normalize_ai_chat_endpoint("openai", "http://127.0.0.1:1234/v1").unwrap(),
            (
                "http://127.0.0.1:1234/v1/chat/completions".to_string(),
                true
            )
        );
    }

    #[test]
    fn private_mode_blocks_single_and_batch_external_translation() {
        let err_single = translate_single_scoped("Hello world", "tr", true).unwrap_err();
        assert!(err_single.contains("Private mode"));

        let err_empty = translate_single_scoped("", "tr", true).unwrap_err();
        assert!(err_empty.contains("Private mode"));

        let err_batch =
            translate_batch_scoped(vec!["Hello".into(), "World".into()], "tr", true).unwrap_err();
        assert!(err_batch.contains("Private mode"));
    }

    #[test]
    fn strip_think_tags_handles_multiple_mixed_case_utf8_and_unclosed() {
        assert_eq!(
            strip_think_tags("<THINK>step 1</THINK>Merhaba <think>step 2</think>Dünya!"),
            "Merhaba Dünya!"
        );
        assert_eq!(
            strip_think_tags("Answer prefix <think>unclosed reasoning"),
            "Answer prefix"
        );
        assert_eq!(
            strip_think_tags("<think>only thinking</think>"),
            "<think>only thinking</think>"
        );
    }

    #[test]
    fn caches_proxy_ureq_agents_by_proxy_and_timeout() {
        let _a1 = build_proxy_ureq_agent(Some("http://127.0.0.1:19999"), 12, 0);
        let _a2 = build_proxy_ureq_agent(Some("http://127.0.0.1:19999"), 12, 0);
        let _a3 = build_proxy_ureq_agent(Some("http://127.0.0.1:19999"), 20, 0);
        let cache = PROXY_AGENT_CACHE.lock().unwrap();
        assert!(cache.contains_key(&("http://127.0.0.1:19999".to_string(), 12, 0)));
        assert!(cache.contains_key(&("http://127.0.0.1:19999".to_string(), 20, 0)));
    }

    #[test]
    fn ai_chat_sync_cancellable_aborts_immediately_when_flag_is_set() {
        let cancel = AtomicBool::new(true);
        let err = ai_chat_sync_cancellable(
            "openai",
            "https://api.openai.com",
            "gpt-4o-mini",
            "sk-test",
            &[("user".into(), "hello".into())],
            Some(&cancel),
        )
        .unwrap_err();
        assert!(err.contains("cancelled"));
        // Non-cancellable wrapper validates empty messages without hitting network
        assert!(ai_chat_sync("openai", "", "", "", &[]).is_err());
    }

    #[test]
    fn create_unique_image_file_avoids_toctou_overwrite() {
        let dir = std::env::temp_dir().join(format!("aether-img-toctou-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let (p1, f1) = create_unique_image_file(&dir, "photo.png", "png").unwrap();
        drop(f1);
        assert_eq!(p1.file_name().and_then(|s| s.to_str()), Some("photo.png"));

        let (p2, f2) = create_unique_image_file(&dir, "photo.png", "png").unwrap();
        drop(f2);
        assert_eq!(
            p2.file_name().and_then(|s| s.to_str()),
            Some("photo (1).png")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn streaming_think_filter_strips_across_chunk_boundaries_and_preserves_fallback() {
        let mut filter = StreamingThinkFilter::new();
        let mut visible = String::new();
        for chunk in [
            "<Th",
            "InK>secret ",
            "thought</th",
            "ink>\n\nHello ",
            "<b>world</b>!",
        ] {
            visible.push_str(&filter.push(chunk));
        }
        let (trailing, final_text) = filter.finish().unwrap();
        visible.push_str(&trailing);
        assert_eq!(visible, "Hello <b>world</b>!");
        assert_eq!(final_text, "Hello <b>world</b>!");

        // Reasoning-only fallback emits captured thinking when visible output is empty
        let mut think_only = StreamingThinkFilter::new();
        assert_eq!(think_only.push("<think>only reasoning</think>   "), "");
        let (fb_delta, fb_final) = think_only.finish().unwrap();
        assert_eq!(fb_delta, "only reasoning");
        assert_eq!(fb_final, "only reasoning");

        // Empty both -> error
        let empty = StreamingThinkFilter::new();
        assert!(empty.finish().is_err());
    }

    #[test]
    fn parses_ollama_ndjson_openai_sse_and_anthropic_sse_streams() {
        use std::io::Cursor;

        let ollama_body = concat!(
            "\n",
            r#"{"message":{"content":"<thi"},"done":false}"#,
            "\n",
            r#"{"message":{"content":"nk>hidden</think>\nMerhaba "},"done":false}"#,
            "\n",
            r#"{"message":{"content":"Dünya!"},"done":true}"#,
            "\n",
        );
        let mut chunks = Vec::new();
        let ollama_out =
            parse_ollama_ndjson_stream(Cursor::new(ollama_body.as_bytes()), None, |d, _f| {
                chunks.push(d.to_string())
            })
            .unwrap();
        assert_eq!(ollama_out, "Merhaba Dünya!");
        assert_eq!(chunks.concat(), "Merhaba Dünya!");

        let openai_body = concat!(
            ": keep-alive\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"secret\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hello \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":[{\"type\":\"text\",\"text\":\"OpenAI\"}]}}]}\n\n",
            "data: [DONE]\n",
        );
        let mut openai_chunks = Vec::new();
        let openai_out =
            parse_openai_sse_stream(Cursor::new(openai_body.as_bytes()), None, |d, _f| {
                openai_chunks.push(d.to_string())
            })
            .unwrap();
        assert_eq!(openai_out, "Hello OpenAI");
        assert_eq!(openai_chunks.concat(), "Hello OpenAI");

        let openai_err = "data: {\"error\":{\"message\":\"rate limit exceeded\"}}\n";
        assert!(
            parse_openai_sse_stream(Cursor::new(openai_err.as_bytes()), None, |_, _| {})
                .unwrap_err()
                .contains("rate limit exceeded")
        );

        let anthropic_body = concat!(
            "event: message_start\n",
            "data: {\"type\":\"message_start\"}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"skip me\"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{}\"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Claude \"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"streams!\"}}\n\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n",
        );
        let mut anth_chunks = Vec::new();
        let anth_out =
            parse_anthropic_sse_stream(Cursor::new(anthropic_body.as_bytes()), None, |d, _f| {
                anth_chunks.push(d.to_string())
            })
            .unwrap();
        assert_eq!(anth_out, "Claude streams!");
        assert_eq!(anth_chunks.concat(), "Claude streams!");

        let anth_err =
            "event: error\ndata: {\"type\":\"error\",\"error\":{\"message\":\"overloaded\"}}\n\n";
        assert!(
            parse_anthropic_sse_stream(Cursor::new(anth_err.as_bytes()), None, |_, _| {})
                .unwrap_err()
                .contains("overloaded")
        );
    }

    #[test]
    fn stream_line_reader_enforces_line_and_total_byte_caps_and_cancellation() {
        use std::io::Cursor;

        let big_line = format!("{}\n", "a".repeat(MAX_AI_STREAM_LINE_BYTES + 16));
        let mut total = 0usize;
        let err = read_bounded_line(
            &mut Cursor::new(big_line.as_bytes()),
            MAX_AI_STREAM_LINE_BYTES,
            &mut total,
            MAX_AI_STREAM_BYTES,
        )
        .unwrap_err();
        assert!(err.contains("64 KiB"));

        let cancel = AtomicBool::new(true);
        let ndjson = "{\"message\":{\"content\":\"hi\"},\"done\":true}\n";
        let cancel_err =
            parse_ollama_ndjson_stream(Cursor::new(ndjson.as_bytes()), Some(&cancel), |_, _| {})
                .unwrap_err();
        assert!(cancel_err.contains("cancelled"));
    }

    #[test]
    fn ai_chat_stream_cancellable_handles_ollama_400_think_fallback_over_loopback() {
        use std::io::{BufRead, BufReader};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            for attempt in 0..2 {
                let (mut sock, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(sock.try_clone().unwrap());
                let mut content_len = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some((k, v)) = line.split_once(':') {
                        if k.eq_ignore_ascii_case("content-length") {
                            content_len = v.trim().parse().unwrap_or(0);
                        }
                    }
                }
                let mut body_buf = vec![0u8; content_len];
                reader.read_exact(&mut body_buf).unwrap();
                let req_body = String::from_utf8_lossy(&body_buf);

                if attempt == 0 {
                    assert!(req_body.contains("\"think\":false"));
                    assert!(req_body.contains("\"stream\":true"));
                    let err_json = r#"{"error":"unknown field: think"}"#;
                    let resp = format!(
                        "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        err_json.len(),
                        err_json
                    );
                    sock.write_all(resp.as_bytes()).unwrap();
                } else {
                    assert!(!req_body.contains("\"think\""));
                    assert!(req_body.contains("\"stream\":true"));
                    let ndjson = concat!(
                        r#"{"message":{"content":"Local "},"done":false}"#,
                        "\n",
                        r#"{"message":{"content":"Ollama"},"done":true}"#,
                        "\n",
                    );
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        ndjson.len(),
                        ndjson
                    );
                    sock.write_all(resp.as_bytes()).unwrap();
                }
            }
        });

        let endpoint = format!("http://{}", addr);
        let mut received = String::new();
        let out = ai_chat_stream_cancellable(
            "ollama",
            &endpoint,
            "llama3.2",
            "",
            &[("user".into(), "hi".into())],
            None,
            |delta, _full| received.push_str(delta),
        )
        .unwrap();
        assert_eq!(out, "Local Ollama");
        assert_eq!(received, "Local Ollama");
        handle.join().unwrap();
    }

    #[test]
    fn clear_translation_cache_purges_cached_entries() {
        clear_translation_cache();
        cache_put("tr", "hello-cache-test", "merhaba".to_string());
        assert_eq!(
            cache_get("tr", "hello-cache-test").as_deref(),
            Some("merhaba")
        );
        clear_translation_cache();
        assert_eq!(cache_get("tr", "hello-cache-test"), None);
    }

    #[test]
    fn format_http_status_error_sanitizes_secrets_query_params_and_raw_html() {
        let html_err = format_http_status_error(
            "https://user:pass@api.example.com/v1/chat?api_key=sk-secret-1234567890abcdef#frag",
            502,
            Some("Bad Gateway"),
            "<!DOCTYPE html><html><body><h1>502 Bad Gateway</h1><p>Authorization: Bearer topsecret</p></body></html>",
        );
        assert!(html_err.contains("HTTP 502 Bad Gateway"));
        assert!(html_err.contains("https://api.example.com/v1/chat"));
        assert!(!html_err.contains("user:pass"));
        assert!(!html_err.contains("sk-secret"));
        assert!(!html_err.contains("<html"));
        assert!(!html_err.contains("topsecret"));

        let secret_json_err = format_http_status_error(
            "https://api.openai.com/v1/chat/completions",
            401,
            Some("Unauthorized"),
            r#"{"error":{"message":"Invalid Authorization: Bearer sk-proj-1234567890abcdef1234 with key=mysecret"}}"#,
        );
        assert!(secret_json_err.contains("HTTP 401 Unauthorized"));
        assert!(!secret_json_err.contains("sk-proj-1234567890"));
        assert!(!secret_json_err.contains("mysecret"));
        assert!(secret_json_err.contains("[REDACTED]"));
    }

    #[test]
    fn loopback_ssrf_validation_requires_strictly_loopback_resolved_ips() {
        use ureq::Resolver;

        let ok_addrs = vec![
            "127.0.0.1:11434".parse::<SocketAddr>().unwrap(),
            "[::1]:11434".parse::<SocketAddr>().unwrap(),
        ];
        assert!(validate_loopback_socket_addrs(ok_addrs).is_ok());

        for non_loopback in [
            "192.168.1.10:11434",
            "169.254.169.254:80",
            "10.0.0.1:11434",
            "0.0.0.0:11434",
            "8.8.8.8:443",
        ] {
            let mixed = vec![
                "127.0.0.1:11434".parse::<SocketAddr>().unwrap(),
                non_loopback.parse::<SocketAddr>().unwrap(),
            ];
            let err = validate_loopback_socket_addrs(mixed).unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        }

        let resolver = LoopbackOnlyResolver;
        assert!(resolver.resolve("127.0.0.1:11434").is_ok());
        assert!(resolver.resolve("[::1]:11434").is_ok());
        assert_eq!(
            resolver.resolve("169.254.169.254:80").unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            resolver.resolve("192.168.1.50:11434").unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn non_tor_proxy_skips_os_dns_while_preserving_literal_ssrf_and_no_lan_header() {
        // With any proxy configured, hostname validation skips local OS DNS resolution
        // (an unresolvable `.invalid` host returns Ok instead of calling GetAddrInfoW/ToSocketAddrs).
        assert!(validate_public_http_url_with_proxy(
            "https://nonexistent-dns-leak-check.invalid/translate",
            true
        )
        .is_ok());

        // Literal private/loopback/metadata targets remain blocked even with a proxy configured.
        assert!(validate_public_http_url_with_proxy("http://127.0.0.1:8080/x", true).is_err());
        assert!(validate_public_http_url_with_proxy("http://192.168.1.1/x", true).is_err());
        assert!(validate_public_http_url_with_proxy("http://169.254.169.254/x", true).is_err());
        assert!(validate_public_http_url_with_proxy("http://[::1]/x", true).is_err());
        assert!(validate_public_http_url_with_proxy("http://localhost/x", true).is_err());
        assert!(validate_public_http_url_with_proxy(
            "http://metadata.google.internal/computeMetadata/v1/",
            true
        )
        .is_err());

        // End-to-end check with non-Tor active_proxy_url() set (restored on Drop)
        struct ProxyResetGuard;
        impl Drop for ProxyResetGuard {
            fn drop(&mut self) {
                set_active_proxy_mode(None, false);
            }
        }
        let _guard = ProxyResetGuard;
        set_active_proxy_url(Some("http://127.0.0.1:19999".to_string()));
        assert!(!active_proxy_is_tor());
        assert!(active_proxy_url().is_some());
        assert!(
            validate_public_http_url("https://nonexistent-dns-leak-check.invalid/image.png")
                .is_ok()
        );

        // Remote requests carry `X-Aether-No-Lan: 1`, while loopback requests omit it
        let agent = build_proxy_ureq_agent(Some("http://127.0.0.1:19999"), 5, 0);
        let remote_req = apply_no_lan_header(agent.get("https://example.com"), false);
        assert_eq!(remote_req.header("X-Aether-No-Lan"), Some("1"));
        let local_req = apply_no_lan_header(agent.get("http://127.0.0.1:11434"), true);
        assert_eq!(local_req.header("X-Aether-No-Lan"), None);
    }
}
