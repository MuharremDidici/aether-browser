//! Fast URL parsing, scheme/hostname normalization, registrable domain comparison,
//! and local/private host & IP classification helpers.

use std::borrow::Cow;
use std::collections::HashSet;

#[cfg(test)]
#[derive(Debug, Clone)]
pub(crate) struct ParsedUrlParts<'a> {
    pub(crate) scheme: Cow<'a, str>,
    pub(crate) host: Cow<'a, str>,
    pub(crate) path: Cow<'a, str>,
}

pub(crate) fn host_matches_domain(host: &str, domain: &str) -> bool {
    if host == domain {
        return true;
    }
    let prefix_len = host.len().checked_sub(domain.len() + 1);
    matches!(prefix_len, Some(idx) if host.as_bytes().get(idx) == Some(&b'.') && host.ends_with(domain))
}

pub(crate) fn contains_ascii_ignore_case(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if hb.len() < nb.len() {
        return false;
    }
    hb.windows(nb.len()).any(|w| w.eq_ignore_ascii_case(nb))
}

#[inline]
fn ascii_lowercase_cow(s: &str) -> Cow<'_, str> {
    if s.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Owned(s.to_ascii_lowercase())
    } else {
        Cow::Borrowed(s)
    }
}

/// Returns `true` if `host` looks like an obfuscated numeric IPv4 (octal, integer,
/// shorthand, or hex) that standard `Ipv4Addr::from_str` rejects and requires `Url::parse`.
fn is_obfuscated_numeric_host(host: &str) -> bool {
    if host.is_empty() {
        return false;
    }
    let is_all_digits_dots = host.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    let has_hex_label = host
        .split('.')
        .any(|lbl| lbl.starts_with("0x") || lbl.starts_with("0X"));
    (is_all_digits_dots || has_hex_label) && host.parse::<std::net::Ipv4Addr>().is_err()
}

/// Fast, zero-`Url::parse` host extractor for ASCII `http(s)://` and `ws(s)://` URLs.
/// Borrows directly when already lowercase ASCII and falls back to `None` when userinfo (`@`),
/// IPv6 brackets, obfuscated numeric IPv4 authorities, or non-ASCII IDNA are present.
fn extract_host_fast_cow<'a>(raw_url: &'a str) -> Option<Cow<'a, str>> {
    extract_host_and_dot_fast_cow(raw_url).map(|(host, _)| host)
}

/// Returns `true` when an ASCII URL authority is safe for zero-`Url::parse` host slicing.
/// Rejects userinfo (`@`), IPv6 brackets (`[`), backslashes (`\`), percent-encoding (`%`),
/// ASCII control bytes/whitespace, extra colons, and empty or non-ASCII-digit ports so the
/// caller always falls back to `url::Url::parse` with `is_preparsed_safe = false`.
#[inline]
fn is_safe_ascii_authority(authority: &str) -> bool {
    if authority.is_empty() || authority.starts_with('[') {
        return false;
    }
    if authority.bytes().any(|b| {
        b < 0x20 || b == 0x7f || b.is_ascii_whitespace() || matches!(b, b'@' | b'\\' | b'%')
    }) {
        return false;
    }
    if let Some((host_part, port_part)) = authority.split_once(':') {
        if host_part.is_empty()
            || port_part.is_empty()
            || port_part.contains(':')
            || !port_part.bytes().all(|b| b.is_ascii_digit())
        {
            return false;
        }
    }
    true
}

#[inline]
fn extract_host_and_dot_fast_cow<'a>(raw_url: &'a str) -> Option<(Cow<'a, str>, bool)> {
    let trimmed = raw_url.trim();
    if !trimmed.is_ascii() {
        return None;
    }
    let (scheme_len, _, _) = match_network_scheme_prefix(trimmed)?;
    let after_scheme = &trimmed[scheme_len..];

    let auth_end = after_scheme
        .as_bytes()
        .iter()
        .position(|&b| matches!(b, b'/' | b'?' | b'#'))
        .unwrap_or(after_scheme.len());
    let authority = &after_scheme[..auth_end];
    if !is_safe_ascii_authority(authority) {
        return None;
    }
    let raw_host = match authority.find(':') {
        Some(idx) => &authority[..idx],
        None => authority,
    };
    let has_trailing_dot = raw_host.ends_with('.');
    let host = raw_host.trim_end_matches('.');
    if host.is_empty() || is_obfuscated_numeric_host(host) {
        return None;
    }
    Some((ascii_lowercase_cow(host), has_trailing_dot))
}

/// Returns `(prefix_len, canonical_scheme_prefix, is_lowercase_scheme)` for `https://`, `http://`, `wss://`, `ws://`.
#[inline]
pub(crate) fn match_network_scheme_prefix(s: &str) -> Option<(usize, &'static str, bool)> {
    let bytes = s.as_bytes();
    if bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"https://") {
        Some((8, "https://", bytes[..5] == *b"https"))
    } else if bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"http://") {
        Some((7, "http://", bytes[..4] == *b"http"))
    } else if bytes.len() >= 6 && bytes[..6].eq_ignore_ascii_case(b"wss://") {
        Some((6, "wss://", bytes[..3] == *b"wss"))
    } else if bytes.len() >= 5 && bytes[..5].eq_ignore_ascii_case(b"ws://") {
        Some((5, "ws://", bytes[..2] == *b"ws"))
    } else {
        None
    }
}

pub(crate) struct NormalizedRequestTarget<'a> {
    pub(crate) normalized_url: Cow<'a, str>,
    pub(crate) host: Cow<'a, str>,
    raw_path: Cow<'a, str>,
    pub(crate) is_preparsed_safe: bool,
}

impl<'a> NormalizedRequestTarget<'a> {
    #[inline]
    pub(crate) fn normalized_path_cow(&self) -> Cow<'_, str> {
        ascii_lowercase_cow(self.raw_path.as_ref())
    }
}

fn normalize_scheme_cow<'a>(
    trimmed: &'a str,
    scheme_len: usize,
    canonical_prefix: &'static str,
    is_lower_scheme: bool,
) -> Cow<'a, str> {
    if is_lower_scheme {
        Cow::Borrowed(trimmed)
    } else {
        let mut s = String::with_capacity(trimmed.len());
        s.push_str(canonical_prefix);
        s.push_str(&trimmed[scheme_len..]);
        Cow::Owned(s)
    }
}

pub(crate) fn parse_request_target_fast<'a>(
    raw_url: &'a str,
) -> Option<NormalizedRequestTarget<'a>> {
    let trimmed = raw_url.trim();
    let (scheme_len, canonical_prefix, is_lower_scheme) = match_network_scheme_prefix(trimmed)?;

    if trimmed.is_ascii() {
        let rest = &trimmed[scheme_len..];
        let auth_end = rest
            .as_bytes()
            .iter()
            .position(|&b| matches!(b, b'/' | b'?' | b'#'))
            .unwrap_or(rest.len());
        let authority = &rest[..auth_end];
        if is_safe_ascii_authority(authority) {
            let raw_host = match authority.find(':') {
                Some(idx) => &authority[..idx],
                None => authority,
            };
            let has_trailing_dot = raw_host.ends_with('.');
            let host = raw_host.trim_end_matches('.');
            if !host.is_empty() && !is_obfuscated_numeric_host(host) {
                let after_auth = &rest[auth_end..];
                let path_end = after_auth
                    .as_bytes()
                    .iter()
                    .position(|&b| matches!(b, b'?' | b'#'))
                    .unwrap_or(after_auth.len());
                let raw_path = &after_auth[..path_end];
                let path_slice = if raw_path.is_empty() { "/" } else { raw_path };
                return Some(NormalizedRequestTarget {
                    normalized_url: normalize_scheme_cow(
                        trimmed,
                        scheme_len,
                        canonical_prefix,
                        is_lower_scheme,
                    ),
                    host: ascii_lowercase_cow(host),
                    raw_path: Cow::Borrowed(path_slice),
                    is_preparsed_safe: !has_trailing_dot,
                });
            }
        }
    }

    let normalized_url =
        normalize_scheme_cow(trimmed, scheme_len, canonical_prefix, is_lower_scheme);
    let parsed = url::Url::parse(normalized_url.as_ref()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https" | "ws" | "wss") {
        return None;
    }
    let host = normalize_host_str(parsed.host_str()?);
    if host.is_empty() {
        return None;
    }
    let path = parsed.path().to_ascii_lowercase();
    Some(NormalizedRequestTarget {
        normalized_url,
        host: Cow::Owned(host),
        raw_path: Cow::Owned(path),
        is_preparsed_safe: false,
    })
}

pub(crate) fn parse_source_host_fast<'a>(
    source_url: &'a str,
    whitelist: &HashSet<String>,
) -> (Option<Cow<'a, str>>, bool, bool) {
    let trimmed = source_url.trim();
    if trimmed.is_empty() {
        return (None, true, false);
    }
    let is_http =
        match_network_scheme_prefix(trimmed).is_some_and(|(len, _, _)| len == 7 || len == 8);
    if is_http {
        if let Some((src_host, has_trailing_dot)) = extract_host_and_dot_fast_cow(trimmed) {
            let wl = !whitelist.is_empty() && matches_domain_set(src_host.as_ref(), whitelist);
            return (Some(src_host), !has_trailing_dot, wl);
        }
        let norm = normalize_hostname(trimmed);
        let wl = !whitelist.is_empty() && matches_domain_set(&norm, whitelist);
        return (Some(Cow::Owned(norm)), false, wl);
    }

    if whitelist.is_empty()
        || trimmed.eq_ignore_ascii_case("about:blank")
        || trimmed.starts_with("aether://")
        || trimmed.starts_with("data:")
        || trimmed.starts_with("blob:")
    {
        return (None, true, false);
    }
    let norm = normalize_hostname(trimmed);
    let wl = !norm.is_empty() && matches_domain_set(&norm, whitelist);
    (None, false, wl)
}

#[inline]
fn last_two_labels(host: &str) -> &str {
    if let Some(last_dot) = host.rfind('.') {
        if let Some(prev_dot) = host[..last_dot].rfind('.') {
            return &host[prev_dot + 1..];
        }
    }
    host
}

pub(crate) fn registrable_domain_slice(host: &str) -> Option<&str> {
    if host.is_empty() || !host.contains('.') {
        return Some(host);
    }
    if let Some(ps) = aether_core::net::public_suffix_for_host(host) {
        if host == ps {
            return None;
        }
        if let Some(prefix_len) = host.len().checked_sub(ps.len() + 1) {
            if host.as_bytes().get(prefix_len) == Some(&b'.') && host.ends_with(ps) {
                let prefix = &host[..prefix_len];
                let start = prefix.rfind('.').map(|i| i + 1).unwrap_or(0);
                if start < prefix.len() {
                    return Some(&host[start..]);
                }
            }
        }
    }
    Some(last_two_labels(host))
}

pub(crate) fn same_registrable_domain_fast(host_a: &str, host_b: &str) -> bool {
    if host_a.is_empty() || host_b.is_empty() {
        return false;
    }
    if host_a == host_b {
        return true;
    }
    let a_is_ip_like =
        host_a.contains(':') || host_a.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    let b_is_ip_like =
        host_b.contains(':') || host_b.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    if a_is_ip_like || b_is_ip_like {
        return false;
    }
    if last_two_labels(host_a) != last_two_labels(host_b) {
        return false;
    }
    matches!(
        (registrable_domain_slice(host_a), registrable_domain_slice(host_b)),
        (Some(a), Some(b)) if a == b
    )
}

#[cfg(test)]
pub(crate) fn extract_host_fast(raw_url: &str) -> Option<String> {
    extract_host_fast_cow(raw_url).map(Cow::into_owned)
}

#[cfg(test)]
pub(crate) fn parse_url_parts<'a>(raw_url: &'a str) -> Option<ParsedUrlParts<'a>> {
    let trimmed = raw_url.trim();
    if trimmed.is_ascii() {
        let (scheme, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
            ("https", r)
        } else if let Some(r) = trimmed.strip_prefix("http://") {
            ("http", r)
        } else if let Some(r) = trimmed.strip_prefix("wss://") {
            ("wss", r)
        } else if let Some(r) = trimmed.strip_prefix("ws://") {
            ("ws", r)
        } else {
            ("", "")
        };
        if !scheme.is_empty() {
            let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
            let authority = &rest[..auth_end];
            if is_safe_ascii_authority(authority) {
                let host = authority
                    .split(':')
                    .next()
                    .unwrap_or("")
                    .trim_end_matches('.');
                if !host.is_empty() && !is_obfuscated_numeric_host(host) {
                    let after_auth = &rest[auth_end..];
                    let path_end = after_auth.find(['?', '#']).unwrap_or(after_auth.len());
                    let raw_path = &after_auth[..path_end];
                    let path = if raw_path.is_empty() {
                        Cow::Borrowed("/")
                    } else {
                        ascii_lowercase_cow(raw_path)
                    };
                    return Some(ParsedUrlParts {
                        scheme: Cow::Borrowed(scheme),
                        host: ascii_lowercase_cow(host),
                        path,
                    });
                }
            }
        }
    }

    let parsed = url::Url::parse(raw_url).ok()?;
    let scheme = Cow::Owned(parsed.scheme().to_ascii_lowercase());
    let host = Cow::Owned(
        parsed
            .host_str()
            .map(normalize_host_str)
            .unwrap_or_default(),
    );
    let path = Cow::Owned(parsed.path().to_ascii_lowercase());
    Some(ParsedUrlParts { scheme, host, path })
}

pub(crate) fn normalize_host_str(host: &str) -> String {
    host.trim_end_matches('.').to_ascii_lowercase()
}

pub(crate) fn normalize_hostname(input: &str) -> String {
    if let Some(fast) = extract_host_fast_cow(input) {
        return fast.into_owned();
    }
    let trimmed = input.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return String::new();
    }
    let candidate = if trimmed.contains("://") {
        trimmed.clone()
    } else {
        format!("https://{trimmed}")
    };
    if let Ok(parsed) = url::Url::parse(&candidate) {
        if let Some(host) = parsed.host_str() {
            return normalize_host_str(host);
        }
    }
    trimmed
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .split(['/', '?', '#', ':'])
        .next()
        .unwrap_or("")
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

pub(crate) fn is_local_host(host: &str) -> bool {
    is_local_host_fast(host, false)
}

pub(crate) fn is_local_host_fast(host: &str, skip_obfuscated_check: bool) -> bool {
    let bare = host.trim_matches(['[', ']']).trim_end_matches('.');
    if bare == "localhost"
        || bare == "127.0.0.1"
        || bare == "::1"
        || bare == "localdomain"
        || bare == "metadata.google.internal"
        || bare == "metadata.goog"
        || bare == "instance-data"
        || bare == "metadata.azure.com"
        || bare.ends_with(".localhost")
        || bare.ends_with(".local")
        || bare.ends_with(".lan")
        || bare.ends_with(".internal")
        || bare.ends_with(".home")
        || bare.ends_with(".home.arpa")
        || bare.ends_with(".corp")
        || bare.ends_with(".intranet")
        || bare.ends_with(".localdomain")
        || bare.ends_with(".metadata.google.internal")
        || bare.ends_with(".metadata.goog")
        || bare.ends_with(".instance-data")
        || bare.ends_with(".metadata.azure.com")
    {
        return true;
    }
    if bare.as_bytes().first().is_some_and(|b| b.is_ascii_digit()) || bare.contains(':') {
        if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
            return is_private_or_local_ip(ip);
        }
    }
    if !skip_obfuscated_check && is_obfuscated_numeric_host(bare) {
        if let Ok(parsed) = url::Url::parse(&format!("http://{bare}")) {
            if let Some(norm) = parsed.host_str() {
                if let Ok(ip) = norm.parse::<std::net::IpAddr>() {
                    return is_private_or_local_ip(ip);
                }
            }
        }
    }
    false
}

pub fn is_private_or_local_ipv4(v4: std::net::Ipv4Addr) -> bool {
    aether_core::net::is_blocked_ipv4(v4)
}

pub fn is_private_or_local_ip(ip: std::net::IpAddr) -> bool {
    aether_core::net::is_ssrf_blocked_ip(ip)
}

pub(crate) fn matches_domain_set(hostname: &str, set: &HashSet<String>) -> bool {
    if set.is_empty() {
        return false;
    }
    if set.contains(hostname) {
        return true;
    }
    let mut remaining = hostname;
    while let Some(idx) = remaining.find('.') {
        remaining = &remaining[idx + 1..];
        if set.contains(remaining) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod sec08_tests {
    use super::*;

    #[test]
    fn fast_url_parsers_reject_backslash_percent_control_and_bad_port_authorities() {
        for bad in [
            "https://evil.example\\payload.js",
            "https://evil%2eexample/a.js",
            "https://evil.example\x07/a.js",
            "https://evil.example:abc/a.js",
            "https://evil.example:/a.js",
            "https://evil.example:443:80/a.js",
        ] {
            assert!(
                extract_host_and_dot_fast_cow(bad).is_none(),
                "extract_host_and_dot_fast_cow must fall back on {bad:?}"
            );
            if let Some(parsed) = parse_request_target_fast(bad) {
                assert!(
                    !parsed.is_preparsed_safe,
                    "parse_request_target_fast must never mark {bad:?} is_preparsed_safe"
                );
            }
        }
        let ok = parse_request_target_fast("https://cdn.example.com:8443/script.js").unwrap();
        assert!(ok.is_preparsed_safe);
        assert_eq!(ok.host.as_ref(), "cdn.example.com");
    }
}
