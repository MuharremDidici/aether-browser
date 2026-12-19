//! Public HTTPS filter URL validation and SSRF-safe DNS resolution for Aether Shield.

use std::net::{SocketAddr, ToSocketAddrs};

/// Maximum redirect hops allowed when downloading a filter list.
pub(super) const MAX_REDIRECT_HOPS: usize = 5;

/// Strictly validates a filter list URL as public `https://` with no userinfo,
/// non-zero port, and non-local/non-single-label host.
pub fn validate_filter_url_https_public(raw_url: &str) -> Result<url::Url, String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty()
        || trimmed
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\'')
    {
        return Err("Filter URL contains whitespace, quotes, or control characters".into());
    }
    let parsed = url::Url::parse(trimmed).map_err(|e| format!("Invalid URL: {e}"))?;
    if !parsed.scheme().eq_ignore_ascii_case("https") {
        return Err("Filter lists must use https://".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Filter URLs must not contain embedded credentials".into());
    }
    if parsed.port() == Some(0) {
        return Err("Filter URL port cannot be 0".into());
    }
    let Some(host) = parsed
        .host_str()
        .filter(|h| !h.is_empty())
        .map(str::to_ascii_lowercase)
    else {
        return Err("Filter URL must include a host".into());
    };
    let bare_host = host.trim_matches(['[', ']']).trim_end_matches('.');
    if crate::is_local_host(bare_host)
        || (bare_host.parse::<std::net::IpAddr>().is_err() && !bare_host.contains('.'))
    {
        return Err("Private, single-label, or loopback filter URLs are blocked".into());
    }
    Ok(parsed)
}

#[derive(Debug, Clone)]
pub(super) struct SsrfSafeShieldResolver {
    allowed_proxy: Option<(String, u16)>,
}

impl SsrfSafeShieldResolver {
    pub(super) fn from_proxy_url(proxy_url: Option<&str>) -> Self {
        let allowed_proxy = proxy_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(extract_proxy_host_port);
        Self { allowed_proxy }
    }
}

fn parse_netloc_host_port(netloc: &str) -> Option<(String, u16)> {
    let trimmed = netloc.trim();
    let (host, port_str) = trimmed.rsplit_once(':')?;
    let port: u16 = port_str.parse().ok()?;
    let bare_host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if bare_host.is_empty() {
        return None;
    }
    Some((bare_host, port))
}

fn extract_proxy_host_port(raw_proxy: &str) -> Option<(String, u16)> {
    let parsed = url::Url::parse(raw_proxy)
        .or_else(|_| url::Url::parse(&format!("http://{raw_proxy}")))
        .ok()?;
    let host = parsed
        .host_str()?
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let port = parsed.port_or_known_default().unwrap_or(8080);
    Some((host, port))
}

impl ureq::Resolver for SsrfSafeShieldResolver {
    fn resolve(&self, netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
        let addrs: Vec<SocketAddr> = netloc.to_socket_addrs()?.collect();
        if addrs.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AddrNotAvailable,
                "DNS resolution returned no socket addresses",
            ));
        }
        let is_configured_proxy = self.allowed_proxy.as_ref().is_some_and(|(ph, pp)| {
            parse_netloc_host_port(netloc).is_some_and(|(h, p)| h == *ph && p == *pp)
        });
        if !is_configured_proxy {
            for addr in &addrs {
                if crate::is_private_or_local_ip(addr.ip()) {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        format!(
                            "SSRF protection blocked private/local resolved IP: {}",
                            addr.ip()
                        ),
                    ));
                }
            }
        }
        Ok(addrs)
    }
}

/// Validates a proxied target URL statically without issuing any local OS DNS lookup
/// (prevents clearnet DNS leaks in Tor/proxy mode). Relies on static IP/host validation and
/// `X-Aether-No-Lan: 1` enforcement inside the proxy.
pub(super) fn validate_proxied_target_without_dns(raw_url: &str) -> Result<(), String> {
    let parsed = url::Url::parse(raw_url).map_err(|e| format!("Invalid URL: {e}"))?;
    let Some(host) = parsed.host_str().filter(|h| !h.is_empty()) else {
        return Err("Filter URL missing host".into());
    };
    let bare_host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if let Ok(ip) = bare_host.parse::<std::net::IpAddr>() {
        if crate::is_private_or_local_ip(ip) {
            return Err(format!(
                "SSRF protection blocked private/local target IP: {ip}"
            ));
        }
        return Ok(());
    }
    if crate::is_local_host(&bare_host) {
        return Err(format!(
            "SSRF protection blocked private/local host: {bare_host}"
        ));
    }
    Ok(())
}
