//! Proxy configuration, persistent `ureq::Agent` pool, DNS resolvers, and SSRF validators.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Duration;

static ACTIVE_PROXY_URL: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));
static ACTIVE_PROXY_IS_TOR: AtomicBool = AtomicBool::new(false);

type ProxyAgentKey = (String, u64, u32);
pub(super) static PROXY_AGENT_CACHE: LazyLock<Mutex<HashMap<ProxyAgentKey, ureq::Agent>>> =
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
#[cfg(test)]
pub fn set_active_proxy_url(proxy_url: Option<String>) {
    set_active_proxy_mode(proxy_url, false);
}

/// Returns `true` when any custom proxy or Tor tunnel is currently active.
pub(crate) fn is_proxy_or_tor_active() -> bool {
    active_proxy_is_tor() || active_proxy_url().is_some()
}

/// Returns `true` when the active local proxy routes through Tor (so DNS must not leak locally).
pub fn active_proxy_is_tor() -> bool {
    ACTIVE_PROXY_IS_TOR.load(Ordering::Acquire)
}

/// Returns the active local tunnel proxy URL, if any.
pub fn active_proxy_url() -> Option<String> {
    ACTIVE_PROXY_URL.lock().ok().and_then(|g| g.clone())
}

/// Fail-closed `ureq::Resolver` used when a proxy URL is configured but fails parsing,
/// guaranteeing requests NEVER silently fall through to direct clearnet DNS or TCP.
struct FailClosedProxyResolver(String);

impl ureq::Resolver for FailClosedProxyResolver {
    fn resolve(&self, _netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("Proxy configuration failed (fail-closed): {}", self.0),
        ))
    }
}

/// Builds or retrieves a cached `ureq::Agent` optionally routed through `proxy_url`,
/// returning `Err(...)` fail-closed if a non-empty `proxy_url` fails `ureq::Proxy::new`
/// instead of silently falling back to direct clearnet.
pub fn try_build_proxy_ureq_agent(
    proxy_url: Option<&str>,
    timeout_secs: u64,
    redirects: u32,
) -> Result<ureq::Agent, String> {
    if let Some(raw_proxy) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        let key = (raw_proxy.to_string(), timeout_secs, redirects);
        if let Ok(guard) = PROXY_AGENT_CACHE.lock() {
            if let Some(cached) = guard.get(&key) {
                return Ok(cached.clone());
            }
        }
        let parsed_url = url::Url::parse(raw_proxy)
            .map_err(|e| format!("Invalid proxy URL configured (fail-closed): {e}"))?;
        if !matches!(parsed_url.scheme(), "http" | "https" | "socks5" | "socks5h")
            || parsed_url.host_str().is_none_or(str::is_empty)
        {
            return Err(
                "Invalid proxy URL configured (fail-closed): unsupported scheme or missing host"
                    .to_string(),
            );
        }
        let proxy = ureq::Proxy::new(raw_proxy)
            .map_err(|e| format!("Invalid proxy URL configured (fail-closed): {e}"))?;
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
        return Ok(agent);
    }
    Ok(ureq::AgentBuilder::new()
        .redirects(redirects)
        .timeout_connect(Duration::from_secs(timeout_secs.clamp(4, 10)))
        .timeout_read(Duration::from_secs(timeout_secs.max(5)))
        .timeout_write(Duration::from_secs(8))
        .timeout(Duration::from_secs(timeout_secs.max(5)))
        .resolver(SsrfSafePublicResolver)
        .build())
}

/// Builds or retrieves a cached `ureq::Agent` optionally routed through `proxy_url`,
/// with explicit redirect limit. If a non-empty `proxy_url` fails to parse, returns a
/// fail-closed agent whose resolver rejects all requests rather than leaking direct clearnet.
pub fn build_proxy_ureq_agent(
    proxy_url: Option<&str>,
    timeout_secs: u64,
    redirects: u32,
) -> ureq::Agent {
    match try_build_proxy_ureq_agent(proxy_url, timeout_secs, redirects) {
        Ok(agent) => agent,
        Err(err) => ureq::AgentBuilder::new()
            .redirects(redirects)
            .timeout_connect(Duration::from_secs(timeout_secs.clamp(4, 10)))
            .timeout_read(Duration::from_secs(timeout_secs.max(5)))
            .timeout_write(Duration::from_secs(8))
            .timeout(Duration::from_secs(timeout_secs.max(5)))
            .resolver(FailClosedProxyResolver(err))
            .build(),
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

pub(super) struct LoopbackOnlyResolver;

impl ureq::Resolver for LoopbackOnlyResolver {
    fn resolve(&self, netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
        let addrs = crate::updater::resolve_netloc_ipv4_first(netloc)?;
        validate_loopback_socket_addrs(addrs)
    }
}

pub(crate) struct SsrfSafePublicResolver;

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

pub(super) fn translate_agent() -> &'static ureq::Agent {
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

pub(super) fn image_download_agent() -> &'static ureq::Agent {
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

pub(super) fn ai_agent() -> &'static ureq::Agent {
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

pub(super) fn ai_local_agent() -> &'static ureq::Agent {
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

pub(super) fn ai_tags_agent() -> &'static ureq::Agent {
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

pub(super) fn ai_public_tags_agent() -> &'static ureq::Agent {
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

pub(super) fn active_translate_agent() -> ureq::Agent {
    let timeout_secs = if active_proxy_is_tor() { 28 } else { 12 };
    match active_proxy_url() {
        Some(p) => build_proxy_ureq_agent(Some(&p), timeout_secs, 0),
        None => translate_agent().clone(),
    }
}

pub(super) fn active_image_download_agent() -> ureq::Agent {
    match active_proxy_url() {
        Some(p) => build_proxy_ureq_agent(Some(&p), 20, 0),
        None => image_download_agent().clone(),
    }
}

pub(super) fn active_ai_agent(is_loopback: bool) -> ureq::Agent {
    if is_loopback {
        return ai_local_agent().clone();
    }
    match active_proxy_url() {
        Some(p) => build_proxy_ureq_agent(Some(&p), 60, 0),
        None => ai_agent().clone(),
    }
}

pub(super) fn apply_no_lan_header(req: ureq::Request, is_loopback: bool) -> ureq::Request {
    if is_loopback {
        req
    } else {
        req.set("X-Aether-No-Lan", "1")
    }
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

pub(super) fn is_loopback_url_host(parsed: &url::Url) -> bool {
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

pub(super) fn validate_loopback_url_resolution(parsed: &url::Url) -> Result<(), String> {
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

pub(super) fn validate_public_http_url(raw_url: &str) -> Result<url::Url, String> {
    validate_public_http_url_with_proxy(raw_url, active_proxy_url().is_some())
}

pub(super) fn validate_public_http_url_with_proxy(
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

#[cfg(test)]
mod fail_closed_proxy_tests {
    use super::*;

    #[test]
    fn malformed_proxy_url_fails_closed_without_direct_clearnet_fallback() {
        for bad_url in [
            "http://[::1:invalid-proxy-url",
            "ftp://127.0.0.1:8080",
            "http://127.0.0.1:99999",
            "http://",
        ] {
            let err = try_build_proxy_ureq_agent(Some(bad_url), 5, 0)
                .expect_err("malformed proxy URL must return Err");
            assert!(
                err.contains("fail-closed"),
                "expected fail-closed error for {bad_url}, got: {err}"
            );

            let agent = build_proxy_ureq_agent(Some(bad_url), 5, 0);
            for target in ["https://example.com/", "https://1.1.1.1/"] {
                let req_err = agent.get(target).call().expect_err(
                    "fail-closed agent must reject requests instead of hitting clearnet",
                );
                let msg = req_err.to_string();
                assert!(
                    msg.contains("fail-closed"),
                    "expected fail-closed error for {bad_url} -> {target}, got: {msg}"
                );
            }
        }

        // Valid proxy URL and None still succeed normally.
        assert!(try_build_proxy_ureq_agent(Some("http://127.0.0.1:19999"), 5, 0).is_ok());
        assert!(try_build_proxy_ureq_agent(None, 5, 0).is_ok());
    }
}
