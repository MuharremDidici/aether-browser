//! SSRF-safe, DNS-pinned HTTPS fetcher, XML-safe RSS/Atom parser for Live Folders,
//! and `<link rel="manifest">` HTML extractor for PWA manifest inspection.

use aether_core::models::{now_millis, LiveFolderItem, TabFolder};
use aether_core::net::is_ssrf_blocked_ip;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::time::Duration;
use url::Url;

pub(super) const MAX_FEED_BYTES: usize = 2 * 1024 * 1024;
pub(super) const MAX_FEED_ITEMS: usize = 50;
pub(super) const MAX_MANIFEST_FETCH_BYTES: usize = 1024 * 1024;
const MAX_SUMMARY_CHARS: usize = 280;

/// Validated DNS-pinned resolver returning only pre-checked non-SSRF IP addresses.
struct PinnedIpResolver {
    host: String,
    addrs: Vec<SocketAddr>,
}

impl ureq::Resolver for PinnedIpResolver {
    fn resolve(&self, netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
        let host = netloc
            .rsplit_once(':')
            .map(|(h, _)| h)
            .unwrap_or(netloc)
            .trim_start_matches('[')
            .trim_end_matches(']')
            .trim_end_matches('.');
        if !host.eq_ignore_ascii_case(&self.host) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Unexpected hostname during DNS-pinned fetch",
            ));
        }
        Ok(self.addrs.clone())
    }
}

/// Validates an HTTPS URL against SSRF.
/// - Always rejects literal IPs matching `is_ssrf_blocked_ip`, credentials, `.localhost`/`.local`/
///   `.internal`/`.arpa`, and cloud metadata hostnames.
/// - When `proxy_configured` is `false`: rejects `.onion` hostnames, resolves DNS locally, and
///   verifies every address passes `!is_ssrf_blocked_ip`.
/// - When `proxy_configured` is `true`: skips local OS `.to_socket_addrs()` to prevent DNS leaks
///   and defers remote resolution + SSRF enforcement to the proxy (`X-Aether-No-Lan: 1`).
pub(super) fn validate_and_pin_https_url_with_proxy(
    raw_url: &str,
    proxy_configured: bool,
) -> Result<(Url, String, Vec<SocketAddr>), String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err("Empty or invalid URL".to_string());
    }
    let parsed = Url::parse(trimmed).map_err(|e| format!("Invalid URL: {e}"))?;
    if parsed.scheme() != "https" {
        return Err("Only HTTPS URLs are allowed".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("URLs with embedded credentials are not allowed".to_string());
    }
    let host = parsed
        .host_str()
        .map(|h| {
            h.trim_start_matches('[')
                .trim_end_matches(']')
                .trim_end_matches('.')
                .to_ascii_lowercase()
        })
        .filter(|h| !h.is_empty())
        .ok_or_else(|| "URL is missing a host".to_string())?;
    let port = parsed.port_or_known_default().unwrap_or(443);

    if let Ok(ip) = host.parse::<IpAddr>() {
        if is_ssrf_blocked_ip(ip) {
            return Err(format!("Blocked private/loopback IP address: {ip}"));
        }
        return Ok((parsed, host, vec![SocketAddr::new(ip, port)]));
    }

    if aether_core::net::is_lan_or_local_host(&host) {
        return Err(format!("Blocked private/local host '{host}'"));
    }

    let is_onion = host == "onion" || host.ends_with(".onion");
    if proxy_configured {
        return Ok((parsed, host, Vec::new()));
    }
    if is_onion {
        return Err("Blocked .onion URL without an active Tor proxy".to_string());
    }

    let resolved: Vec<SocketAddr> = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS resolution failed for '{host}': {e}"))?
        .collect();
    if resolved.is_empty() {
        return Err(format!("DNS resolution returned no addresses for '{host}'"));
    }
    for addr in &resolved {
        if is_ssrf_blocked_ip(addr.ip()) {
            return Err(format!(
                "Blocked host '{host}' resolving to private/reserved IP {}",
                addr.ip()
            ));
        }
    }
    Ok((parsed, host, resolved))
}

#[cfg(test)]
pub(super) fn validate_and_pin_https_url(
    raw_url: &str,
) -> Result<(Url, String, Vec<SocketAddr>), String> {
    validate_and_pin_https_url_with_proxy(raw_url, false)
}

fn redact_proxy_error(raw: &str, proxy_url: &str) -> String {
    let trimmed = proxy_url.trim();
    if trimmed.is_empty() || !raw.contains(trimmed) {
        return raw.to_string();
    }
    let redacted = if let Ok(mut parsed) = Url::parse(trimmed) {
        if !parsed.username().is_empty() || parsed.password().is_some() {
            let _ = parsed.set_username("***");
            let _ = parsed.set_password(Some("***"));
        }
        parsed.to_string()
    } else {
        "<redacted-proxy>".to_string()
    };
    raw.replace(trimmed, &redacted)
}

/// Performs an SSRF-safe, DNS-pinned HTTPS GET with zero redirects and a strict byte cap.
/// Respects active Tor/Tunnel proxy configuration (failing closed if invalid, skipping local
/// OS DNS, and attaching `X-Aether-No-Lan: 1`).
pub(super) fn fetch_https_ssrf_safe(
    raw_url: &str,
    max_bytes: usize,
    accept: &str,
) -> Result<(Url, String, Vec<u8>), String> {
    let proxy_url = crate::translator::active_proxy_url();
    let has_proxy = proxy_url.is_some();
    let (parsed, host, addrs) = validate_and_pin_https_url_with_proxy(raw_url, has_proxy)?;
    let mut builder = ureq::AgentBuilder::new()
        .redirects(0)
        .max_idle_connections(0)
        .max_idle_connections_per_host(0)
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(12))
        .timeout(Duration::from_secs(18));

    if let Some(ref raw_proxy) = proxy_url {
        let proxy = ureq::Proxy::new(raw_proxy.trim()).map_err(|e| {
            format!(
                "Invalid configured proxy URL: {}",
                redact_proxy_error(&e.to_string(), raw_proxy)
            )
        })?;
        builder = builder.proxy(proxy);
    } else {
        builder = builder.resolver(PinnedIpResolver { host, addrs });
    }

    let agent = builder.build();
    let mut req = agent
        .get(parsed.as_str())
        .set(
            "User-Agent",
            concat!("AetherBrowser/", env!("CARGO_PKG_VERSION")),
        )
        .set("Accept", accept)
        .set("Accept-Encoding", "identity");
    if has_proxy {
        req = req.set("X-Aether-No-Lan", "1");
    }
    let resp = req.call().map_err(|e| {
        let msg = e.to_string();
        let safe = proxy_url
            .as_deref()
            .map(|p| redact_proxy_error(&msg, p))
            .unwrap_or(msg);
        format!("HTTPS fetch failed: {safe}")
    })?;
    if !(200..300).contains(&resp.status()) {
        return Err(format!("Unexpected HTTP status {}", resp.status()));
    }
    let content_type = resp
        .header("Content-Type")
        .unwrap_or("")
        .to_ascii_lowercase();
    if let Some(len) = resp
        .header("Content-Length")
        .and_then(|v| v.trim().parse::<usize>().ok())
    {
        if len > max_bytes {
            return Err(format!("Response exceeds {max_bytes} byte limit"));
        }
    }
    let mut body = Vec::new();
    resp.into_reader()
        .take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut body)
        .map_err(|e| format!("Failed reading HTTPS body: {e}"))?;
    if body.len() > max_bytes {
        return Err(format!("Response exceeded {max_bytes} byte limit"));
    }
    Ok((parsed, content_type, body))
}

/// Validates that an extracted feed item URL is strictly `http:` or `https:` with no control chars.
fn sanitize_feed_item_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    let parsed = Url::parse(trimmed).ok()?;
    match parsed.scheme() {
        "http" | "https" if parsed.host_str().is_some() => Some(parsed.to_string()),
        _ => None,
    }
}

fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let Some(semi) = after.find(';') else {
            out.push_str(&rest[amp..]);
            return out;
        };
        if semi > 12 {
            out.push('&');
            rest = after;
            continue;
        }
        let entity = &after[..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => {
                entity[1..].parse::<u32>().ok().and_then(char::from_u32)
            }
            _ => None,
        };
        if let Some(ch) = decoded {
            out.push(ch);
        } else {
            out.push('&');
            out.push_str(entity);
            out.push(';');
        }
        rest = &after[semi + 1..];
    }
    out.push_str(rest);
    out
}

fn decode_xml_text(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if let Some(inner) = s
        .strip_prefix("<![CDATA[")
        .and_then(|r| r.strip_suffix("]]>"))
    {
        s = inner.to_string();
    }
    let decoded = decode_html_entities(&s);
    // Strip basic HTML tags inside RSS summaries without risking execution.
    let mut out = String::with_capacity(decoded.len());
    let mut in_tag = false;
    for ch in decoded.chars() {
        if ch == '<' {
            in_tag = true;
            continue;
        }
        if ch == '>' {
            in_tag = false;
            out.push(' ');
            continue;
        }
        if !in_tag && !ch.is_control() {
            out.push(ch);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i >= max_chars {
            break;
        }
        out.push(ch);
    }
    out
}

fn extract_tag_content(block: &str, tag: &str) -> Option<String> {
    let lower = block.to_ascii_lowercase();
    let open_needle = format!("<{tag}");
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find(&open_needle) {
        let start = search_from + rel;
        let after_name = start + open_needle.len();
        let next_ch = lower[after_name..].chars().next()?;
        if !matches!(next_ch, '>' | ' ' | '\t' | '\r' | '\n' | '/') {
            search_from = after_name;
            continue;
        }
        let open_end = lower[after_name..].find('>')? + after_name;
        let open_tag = &block[start..=open_end];
        if open_tag.trim_end().ends_with("/>") {
            return None;
        }
        let content_start = open_end + 1;
        let close_needle = format!("</{tag}>");
        let close_rel = lower[content_start..].find(&close_needle)?;
        let raw_inner = &block[content_start..content_start + close_rel];
        return Some(raw_inner.to_string());
    }
    None
}

fn extract_atom_link_href(block: &str) -> Option<String> {
    let lower = block.to_ascii_lowercase();
    let mut pos = 0usize;
    let mut fallback: Option<String> = None;
    while let Some(rel) = lower[pos..].find("<link") {
        let start = pos + rel;
        let after = start + 5;
        let Some(next_ch) = lower[after..].chars().next() else {
            break;
        };
        if !matches!(next_ch, ' ' | '\t' | '\r' | '\n' | '>' | '/') {
            pos = after;
            continue;
        }
        let Some(end_rel) = lower[after..].find('>') else {
            break;
        };
        let tag = &block[start..=after + end_rel];
        if let Some(href) = extract_attr_value(tag, "href") {
            let rel_attr = extract_attr_value(tag, "rel")
                .map(|v| v.to_ascii_lowercase())
                .unwrap_or_else(|| "alternate".to_string());
            if rel_attr == "alternate" {
                return Some(decode_html_entities(&href));
            }
            if fallback.is_none() {
                fallback = Some(decode_html_entities(&href));
            }
        }
        pos = after + end_rel + 1;
    }
    fallback
}

pub(super) fn extract_attr_value(tag: &str, attr_name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut search = 0usize;
    while let Some(rel) = lower[search..].find(attr_name) {
        let start = search + rel;
        let prev_ok = start == 0
            || lower[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_whitespace());
        let after_name = start + attr_name.len();
        let rest = lower[after_name..].trim_start();
        if !prev_ok || !rest.starts_with('=') {
            search = after_name;
            continue;
        }
        let eq_offset = lower[after_name..].find('=')? + after_name + 1;
        let val_slice = tag[eq_offset..].trim_start();
        if let Some(quote) = val_slice.chars().next().filter(|&c| c == '"' || c == '\'') {
            let inner = &val_slice[1..];
            let end = inner.find(quote)?;
            return Some(inner[..end].trim().to_string());
        }
        let end = val_slice
            .find(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
            .unwrap_or(val_slice.len());
        return Some(val_slice[..end].trim().to_string());
    }
    None
}

fn split_xml_blocks<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let lower = xml.to_ascii_lowercase();
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut blocks = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find(&open) {
        let start = pos + rel;
        let after = start + open.len();
        let Some(next_ch) = lower[after..].chars().next() else {
            break;
        };
        if !matches!(next_ch, '>' | ' ' | '\t' | '\r' | '\n') {
            pos = after;
            continue;
        }
        let Some(end_open_rel) = lower[after..].find('>') else {
            break;
        };
        let body_start = after + end_open_rel + 1;
        let Some(close_rel) = lower[body_start..].find(&close) else {
            break;
        };
        blocks.push(&xml[body_start..body_start + close_rel]);
        pos = body_start + close_rel + close.len();
    }
    blocks
}

fn deterministic_item_id(folder_id: &str, key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(folder_id.as_bytes());
    hasher.update(b":");
    hasher.update(key.as_bytes());
    let digest = hasher.finalize();
    format!(
        "lfi-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7]
    )
}

/// Parses RSS 2.0 or Atom XML safely: rejects DTD/ENTITY declarations (XXE defense),
/// rejects non-http(s) links, and enforces bounded item counts.
pub(super) fn parse_rss_or_atom_feed(
    folder_id: &str,
    xml_raw: &str,
    max_items: usize,
) -> Result<Vec<LiveFolderItem>, String> {
    if xml_raw.len() > MAX_FEED_BYTES {
        return Err("Feed payload exceeds 2 MiB cap".to_string());
    }
    let upper = xml_raw.to_ascii_uppercase();
    if upper.contains("<!DOCTYPE") || upper.contains("<!ENTITY") {
        return Err("Rejected feed containing disallowed DTD or ENTITY declaration".to_string());
    }
    let limit = max_items.clamp(1, MAX_FEED_ITEMS);
    let now = now_millis();
    let mut items = Vec::new();

    let rss_blocks = split_xml_blocks(xml_raw, "item");
    if !rss_blocks.is_empty() {
        for block in rss_blocks.into_iter().take(limit) {
            let raw_link = extract_tag_content(block, "link")
                .map(|s| decode_xml_text(&s))
                .or_else(|| extract_atom_link_href(block));
            let Some(url) = raw_link.as_deref().and_then(sanitize_feed_item_url) else {
                continue;
            };
            let title = extract_tag_content(block, "title")
                .map(|s| decode_xml_text(&s))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| url.clone());
            let summary = extract_tag_content(block, "description")
                .or_else(|| extract_tag_content(block, "content:encoded"))
                .map(|s| truncate_chars(&decode_xml_text(&s), MAX_SUMMARY_CHARS))
                .filter(|s| !s.is_empty());
            let guid = extract_tag_content(block, "guid")
                .map(|s| decode_xml_text(&s))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| url.clone());
            items.push(LiveFolderItem {
                id: deterministic_item_id(folder_id, &guid),
                folder_id: folder_id.to_string(),
                title: truncate_chars(&title, 200),
                url,
                summary,
                published_at: now,
                unread: true,
            });
        }
        return Ok(items);
    }

    let atom_blocks = split_xml_blocks(xml_raw, "entry");
    for block in atom_blocks.into_iter().take(limit) {
        let raw_link = extract_atom_link_href(block)
            .or_else(|| extract_tag_content(block, "link").map(|s| decode_xml_text(&s)));
        let Some(url) = raw_link.as_deref().and_then(sanitize_feed_item_url) else {
            continue;
        };
        let title = extract_tag_content(block, "title")
            .map(|s| decode_xml_text(&s))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| url.clone());
        let summary = extract_tag_content(block, "summary")
            .or_else(|| extract_tag_content(block, "content"))
            .map(|s| truncate_chars(&decode_xml_text(&s), MAX_SUMMARY_CHARS))
            .filter(|s| !s.is_empty());
        let entry_id = extract_tag_content(block, "id")
            .map(|s| decode_xml_text(&s))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| url.clone());
        items.push(LiveFolderItem {
            id: deterministic_item_id(folder_id, &entry_id),
            folder_id: folder_id.to_string(),
            title: truncate_chars(&title, 200),
            url,
            summary,
            published_at: now,
            unread: true,
        });
    }
    Ok(items)
}

/// Extracts the first `<link rel="manifest" href="...">` URL resolved against `base_url`.
pub(super) fn extract_manifest_url_from_html(html: &str, base_url: &Url) -> Option<Url> {
    let lower = html.to_ascii_lowercase();
    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find("<link") {
        let start = pos + rel;
        let after = start + 5;
        let Some(next_ch) = lower[after..].chars().next() else {
            break;
        };
        if !matches!(next_ch, ' ' | '\t' | '\r' | '\n') {
            pos = after;
            continue;
        }
        let Some(end_rel) = lower[after..].find('>') else {
            break;
        };
        let tag = &html[start..=after + end_rel];
        let rel_attr = extract_attr_value(tag, "rel")
            .map(|v| v.to_ascii_lowercase())
            .unwrap_or_default();
        if rel_attr
            .split_ascii_whitespace()
            .any(|tok| tok == "manifest")
        {
            if let Some(href) = extract_attr_value(tag, "href") {
                let decoded = decode_html_entities(&href);
                if let Ok(resolved) = base_url.join(decoded.trim()) {
                    if resolved.scheme() == "https" {
                        return Some(resolved);
                    }
                }
            }
        }
        pos = after + end_rel + 1;
    }
    None
}

/// Polls all enabled live folders (or a single `target_folder_id`), returning
/// `(items_by_folder, polled_at_by_folder)`.
pub(super) fn poll_live_folders(
    folders: &[TabFolder],
    target_folder_id: Option<&str>,
) -> (HashMap<String, Vec<LiveFolderItem>>, HashMap<String, u64>) {
    let mut items_by_folder = HashMap::new();
    let mut polled_at_by_folder = HashMap::new();
    for folder in folders {
        if target_folder_id.is_some_and(|tid| folder.id != tid) {
            continue;
        }
        let Some(ref cfg) = folder.live_config else {
            continue;
        };
        if !cfg.enabled {
            continue;
        }
        let polled_at = now_millis();
        match fetch_https_ssrf_safe(
            &cfg.feed_url,
            MAX_FEED_BYTES,
            "application/rss+xml, application/atom+xml, application/xml, text/xml;q=0.9",
        ) {
            Ok((_url, _ct, bytes)) => {
                let xml = String::from_utf8_lossy(&bytes);
                match parse_rss_or_atom_feed(&folder.id, &xml, cfg.max_items) {
                    Ok(items) => {
                        items_by_folder.insert(folder.id.clone(), items);
                        polled_at_by_folder.insert(folder.id.clone(), polled_at);
                    }
                    Err(err) => {
                        eprintln!(
                            "[aether-live-folders] rejected feed for '{}': {err}",
                            folder.id
                        );
                    }
                }
            }
            Err(err) => {
                eprintln!(
                    "[aether-live-folders] poll failed for '{}': {err}",
                    folder.id
                );
            }
        }
    }
    (items_by_folder, polled_at_by_folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_dtd_entity_and_script_urls_and_parses_rss_and_atom() {
        let xxe = r#"<!DOCTYPE foo [<!ENTITY xxe SYSTEM "file:///etc/passwd">]><rss><channel><item><title>&xxe;</title><link>https://example.com/1</link></item></channel></rss>"#;
        assert!(parse_rss_or_atom_feed("f1", xxe, 10).is_err());

        let rss = r#"<rss version="2.0"><channel>
            <item><title>Good &amp; Safe</title><link>https://example.com/post-1</link><description><![CDATA[<p>Hello <b>world</b></p>]]></description><guid>g1</guid></item>
            <item><title>Bad JS</title><link>javascript:alert(1)</link></item>
        </channel></rss>"#;
        let items = parse_rss_or_atom_feed("f1", rss, 10).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Good & Safe");
        assert_eq!(items[0].url, "https://example.com/post-1");
        assert_eq!(items[0].summary.as_deref(), Some("Hello world"));

        let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom">
            <entry><title>Atom Entry</title><id>urn:uuid:1</id><link rel="alternate" href="https://example.org/entry" /><summary>Short note</summary></entry>
        </feed>"#;
        let atom_items = parse_rss_or_atom_feed("f2", atom, 5).unwrap();
        assert_eq!(atom_items.len(), 1);
        assert_eq!(atom_items[0].title, "Atom Entry");
        assert_eq!(atom_items[0].url, "https://example.org/entry");
    }

    #[test]
    fn blocks_http_and_loopback_ssrf_and_extracts_html_manifest_link() {
        assert!(validate_and_pin_https_url("http://example.com/feed.xml").is_err());
        assert!(validate_and_pin_https_url("https://127.0.0.1/feed.xml").is_err());
        assert!(validate_and_pin_https_url("https://169.254.169.254/latest/meta-data").is_err());
        assert!(validate_and_pin_https_url("https://user:pass@example.com/feed.xml").is_err());
        assert!(validate_and_pin_https_url_with_proxy(
            "https://duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion/feed.xml",
            false
        )
        .is_err());
        // Proxied mode skips local OS DNS resolution while still rejecting literal private IPs and .local/.internal.
        let (_, _, proxied_addrs) = validate_and_pin_https_url_with_proxy(
            "https://nonexistent.invalid-proxy-only.example/feed.xml",
            true,
        )
        .unwrap();
        assert!(proxied_addrs.is_empty());
        assert!(validate_and_pin_https_url_with_proxy("https://127.0.0.1/feed.xml", true).is_err());
        assert!(
            validate_and_pin_https_url_with_proxy("https://router.local/feed.xml", true).is_err()
        );
        for blocked in [
            "https://nas.lan/feed.xml",
            "https://server.home/feed.xml",
            "https://api.corp/feed.xml",
            "https://portal.intranet/feed.xml",
            "https://host.localdomain/feed.xml",
            "https://intranet/feed.xml",
        ] {
            assert!(
                validate_and_pin_https_url_with_proxy(blocked, true).is_err(),
                "expected '{blocked}' to be blocked even when proxied"
            );
            assert!(
                validate_and_pin_https_url_with_proxy(blocked, false).is_err(),
                "expected '{blocked}' to be blocked directly"
            );
        }
        assert!(validate_and_pin_https_url_with_proxy(
            "https://duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion/feed.xml",
            true
        )
        .is_ok());

        let base = Url::parse("https://app.example.com/docs/index.html").unwrap();
        let html = r#"<!doctype html><html><head><link rel="manifest" href="/app.webmanifest"></head></html>"#;
        let manifest_url = extract_manifest_url_from_html(html, &base).unwrap();
        assert_eq!(
            manifest_url.as_str(),
            "https://app.example.com/app.webmanifest"
        );
    }
}
