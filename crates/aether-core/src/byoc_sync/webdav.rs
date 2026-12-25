use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::Mutex;
use std::time::Duration;

use zeroize::{Zeroize, Zeroizing};

use super::protocol::{
    normalize_and_validate_rel_path, validate_segment, ByocSyncTransport, BYOC_CHECKPOINTS_DIR,
    BYOC_CHECKPOINT_EXT, BYOC_DELTAS_DIR, BYOC_DELTA_EXT, BYOC_ROOT_DIR,
};
use crate::net::is_ssrf_blocked_ip;
use crate::sync::{
    validate_sync_endpoint_syntax, validate_sync_endpoint_url, MAX_SYNC_BUNDLE_BYTES,
};

const WEBDAV_TIMEOUT_SECS: u64 = 15;
const MAX_WEBDAV_XML_BYTES: usize = 4 * 1024 * 1024;

/// Authentication method for [`ByocWebDavTransport`].
#[derive(Debug, Clone)]
pub enum ByocWebDavAuth {
    None,
    Basic { username: String, password: String },
    Bearer(String),
}

impl Drop for ByocWebDavAuth {
    fn drop(&mut self) {
        match self {
            Self::None => {}
            Self::Basic { password, .. } => password.zeroize(),
            Self::Bearer(tok) => tok.zeroize(),
        }
    }
}

impl ByocWebDavAuth {
    fn header_value(&self) -> Option<Zeroizing<String>> {
        use base64::engine::general_purpose::STANDARD as B64;
        use base64::Engine;
        match self {
            Self::None => None,
            Self::Basic { username, password } => {
                let raw = Zeroizing::new(format!("{username}:{password}"));
                Some(Zeroizing::new(format!("Basic {}", B64.encode(raw.as_bytes()))))
            }
            Self::Bearer(tok) => {
                let trimmed = tok.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(Zeroizing::new(format!("Bearer {trimmed}")))
                }
            }
        }
    }
}

struct PinnedWebDavResolver {
    expected_netloc: String,
    pinned_addrs: Vec<SocketAddr>,
}

impl ureq::Resolver for PinnedWebDavResolver {
    fn resolve(&self, netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
        if !netloc.eq_ignore_ascii_case(&self.expected_netloc) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Unexpected redirect or netloc mismatch in pinned WebDAV resolver",
            ));
        }
        Ok(self.pinned_addrs.clone())
    }
}

/// WebDAV BYOC Sync v2 transport over `ureq` with strict HTTPS + SSRF URL validation,
/// DNS pinning, and `redirects(0)`.
pub struct ByocWebDavTransport {
    base_url: String,
    agent: ureq::Agent,
    auth: ByocWebDavAuth,
    no_lan_header: bool,
    checkpoint_etags: Mutex<HashMap<String, String>>,
}

impl ByocWebDavTransport {
    /// Constructs a WebDAV transport after validating `raw_url` against SSRF rules.
    /// When `proxy_url` is supplied, OS DNS resolution is skipped so resolution happens inside the proxy.
    pub fn new(
        raw_url: &str,
        auth: ByocWebDavAuth,
        proxy_url: Option<&str>,
    ) -> Result<Self, String> {
        let active_proxy = proxy_url.map(str::trim).filter(|s| !s.is_empty());
        let mut builder = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(Duration::from_secs(8))
            .timeout_read(Duration::from_secs(WEBDAV_TIMEOUT_SECS))
            .timeout_write(Duration::from_secs(10))
            .timeout(Duration::from_secs(WEBDAV_TIMEOUT_SECS));

        let base_url = if let Some(raw_proxy) = active_proxy {
            let (_, normalized, _) = validate_sync_endpoint_syntax(raw_url)?;
            let proxy = ureq::Proxy::new(raw_proxy).map_err(|e| {
                format!(
                    "Invalid WebDAV proxy URL: {}",
                    redact_proxy_error(&e.to_string(), raw_proxy)
                )
            })?;
            builder = builder.proxy(proxy);
            normalized
        } else {
            let validated = validate_sync_endpoint_url(raw_url)?;
            // Extra defense: double-check every resolved IP with is_ssrf_blocked_ip
            for sock in &validated.pinned_addrs {
                if is_ssrf_blocked_ip(sock.ip()) {
                    return Err(format!(
                        "WebDAV endpoint resolved to blocked IP {} (SSRF guard)",
                        sock.ip()
                    ));
                }
            }
            let expected_netloc = if validated.host.contains(':') {
                format!("[{}]:{}", validated.host, validated.port)
            } else {
                format!("{}:{}", validated.host, validated.port)
            };
            builder = builder.resolver(PinnedWebDavResolver {
                expected_netloc,
                pinned_addrs: validated.pinned_addrs,
            });
            validated.base_url
        };

        Ok(Self {
            base_url,
            agent: builder.build(),
            auth,
            no_lan_header: active_proxy.is_some(),
            checkpoint_etags: Mutex::new(HashMap::new()),
        })
    }

    #[cfg(test)]
    pub(crate) fn new_for_test(base_url: impl Into<String>, auth: ByocWebDavAuth) -> Self {
        let agent = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout(Duration::from_secs(5))
            .build();
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            agent,
            auth,
            no_lan_header: false,
            checkpoint_etags: Mutex::new(HashMap::new()),
        }
    }

    /// Validates that a WebDAV base URL complies with SSRF and HTTPS rules without dialing.
    pub fn validate_url_syntax(raw_url: &str) -> Result<String, String> {
        let (_, normalized, _) = validate_sync_endpoint_syntax(raw_url)?;
        Ok(normalized)
    }

    /// Validates DNS resolution of a WebDAV URL against SSRF rules.
    pub fn validate_url_and_dns(raw_url: &str) -> Result<Vec<SocketAddr>, String> {
        let (parsed, _, port) = validate_sync_endpoint_syntax(raw_url)?;
        let host = parsed
            .host_str()
            .ok_or_else(|| "WebDAV URL missing host".to_string())?
            .trim_matches(['[', ']']);
        let addrs: Vec<SocketAddr> = (host, port)
            .to_socket_addrs()
            .map_err(|e| format!("Failed to resolve WebDAV DNS: {e}"))?
            .collect();
        if addrs.is_empty() {
            return Err("WebDAV DNS resolved to zero addresses".to_string());
        }
        for addr in &addrs {
            if is_ssrf_blocked_ip(addr.ip()) {
                return Err(format!(
                    "WebDAV endpoint resolved to blocked IP {} (SSRF guard)",
                    addr.ip()
                ));
            }
        }
        Ok(addrs)
    }

    fn apply_headers(&self, mut req: ureq::Request) -> ureq::Request {
        if self.no_lan_header {
            req = req.set("X-Aether-No-Lan", "1");
        }
        if let Some(auth_val) = self.auth.header_value() {
            req = req.set("Authorization", &auth_val);
        }
        req
    }

    fn object_url(&self, rel_path: &str) -> String {
        format!(
            "{}/{}",
            self.base_url.trim_end_matches('/'),
            rel_path.trim_start_matches('/')
        )
    }

    fn ensure_collection(&self, rel_dir: &str) -> Result<(), String> {
        let url = format!("{}/", self.object_url(rel_dir).trim_end_matches('/'));
        let req = self.apply_headers(self.agent.request("MKCOL", &url));
        match req.call() {
            Ok(resp) => {
                let code = resp.status();
                if code < 300 || code == 405 {
                    Ok(())
                } else {
                    Err(format!("WebDAV MKCOL {url} failed with HTTP {code}"))
                }
            }
            // 405 Method Not Allowed / 301 Moved Permanently are standard WebDAV responses when collection exists
            Err(ureq::Error::Status(405 | 301, _)) => Ok(()),
            Err(ureq::Error::Status(code, _)) => {
                Err(format!("WebDAV MKCOL {url} failed with HTTP {code}"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("WebDAV MKCOL {url} transport error: {t}"))
            }
        }
    }

    fn ensure_parent_collections(&self, parts: &[String]) -> Result<(), String> {
        let mut accum = String::new();
        for dir in &parts[..parts.len() - 1] {
            if !accum.is_empty() {
                accum.push('/');
            }
            accum.push_str(dir);
            self.ensure_collection(&accum)?;
        }
        Ok(())
    }

    fn propfind_hrefs(&self, rel_dir: &str) -> Result<Vec<String>, String> {
        let url = format!("{}/", self.object_url(rel_dir).trim_end_matches('/'));
        let propfind_body = br#"<?xml version="1.0" encoding="utf-8"?><D:propfind xmlns:D="DAV:"><D:prop><D:resourcetype/></D:prop></D:propfind>"#;
        let req = self
            .apply_headers(self.agent.request("PROPFIND", &url))
            .set("Depth", "1")
            .set("Content-Type", "application/xml; charset=utf-8");

        let resp = match req.send_bytes(propfind_body) {
            Ok(r) => r,
            Err(ureq::Error::Status(404, _)) => return Ok(Vec::new()),
            Err(ureq::Error::Status(code, _)) => {
                return Err(format!("WebDAV PROPFIND {url} failed with HTTP {code}"));
            }
            Err(ureq::Error::Transport(t)) => {
                return Err(format!("WebDAV PROPFIND {url} transport error: {t}"));
            }
        };
        if resp.status() >= 300 {
            return Err(format!(
                "WebDAV PROPFIND {url} returned unexpected HTTP {}",
                resp.status()
            ));
        }
        let mut xml = Vec::new();
        resp.into_reader()
            .take((MAX_WEBDAV_XML_BYTES + 1) as u64)
            .read_to_end(&mut xml)
            .map_err(|e| format!("Failed to read WebDAV PROPFIND XML: {e}"))?;
        if xml.len() > MAX_WEBDAV_XML_BYTES {
            return Err("WebDAV PROPFIND XML exceeded size limit".to_string());
        }
        let text = String::from_utf8_lossy(&xml);
        let lower_xml = text.to_ascii_lowercase();
        if lower_xml.contains("<!entity") || lower_xml.contains("<!doctype") {
            return Err("WebDAV PROPFIND XML rejected due to disallowed DTD/ENTITY declaration".to_string());
        }
        Ok(extract_webdav_hrefs(&text))
    }

    fn get_object_bytes(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        let url = self.object_url(rel_path);
        let req = self.apply_headers(self.agent.get(&url));
        let resp = match req.call() {
            Ok(r) => r,
            Err(ureq::Error::Status(code, _)) => {
                return Err(format!("WebDAV GET {url} failed with HTTP {code}"));
            }
            Err(ureq::Error::Transport(t)) => {
                return Err(format!("WebDAV GET {url} transport error: {t}"));
            }
        };
        if resp.status() >= 300 {
            return Err(format!(
                "WebDAV GET {url} returned unexpected HTTP {}",
                resp.status()
            ));
        }
        if let Some(etag) = resp
            .header("ETag")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
        {
            if let Ok(mut map) = self.checkpoint_etags.lock() {
                map.insert(rel_path.to_string(), etag);
            }
        }
        let mut bytes = Vec::new();
        resp.into_reader()
            .take((MAX_SYNC_BUNDLE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Failed to read WebDAV object body: {e}"))?;
        if bytes.len() > MAX_SYNC_BUNDLE_BYTES {
            return Err("WebDAV object exceeds MAX_SYNC_BUNDLE_BYTES".to_string());
        }
        Ok(bytes)
    }

    fn put_object_bytes(
        &self,
        rel_path: &str,
        bytes: &[u8],
        if_none_match_star: bool,
        if_match: Option<&str>,
    ) -> Result<(), String> {
        if bytes.len() > MAX_SYNC_BUNDLE_BYTES {
            return Err("WebDAV payload exceeds MAX_SYNC_BUNDLE_BYTES".to_string());
        }
        let parts = normalize_and_validate_rel_path(rel_path)?;
        self.ensure_parent_collections(&parts)?;
        let url = self.object_url(rel_path);
        let mut req = self
            .apply_headers(self.agent.put(&url))
            .set("Content-Type", "application/octet-stream");
        if let Some(etag) = if_match.map(str::trim).filter(|s| !s.is_empty()) {
            req = req.set("If-Match", etag);
        } else if if_none_match_star {
            req = req.set("If-None-Match", "*");
        }
        match req.send_bytes(bytes) {
            Ok(resp) => {
                if resp.status() >= 300 {
                    Err(format!(
                        "WebDAV PUT {url} returned unexpected HTTP {}",
                        resp.status()
                    ))
                } else {
                    if let Some(etag) = resp
                        .header("ETag")
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                    {
                        if let Ok(mut map) = self.checkpoint_etags.lock() {
                            map.insert(rel_path.to_string(), etag);
                        }
                    }
                    Ok(())
                }
            }
            Err(ureq::Error::Status(code, _)) => {
                Err(format!("WebDAV PUT {url} failed with HTTP {code}"))
            }
            Err(ureq::Error::Transport(t)) => Err(format!("WebDAV PUT {url} transport error: {t}")),
        }
    }

    /// Uploads a checkpoint with explicit `If-Match` CAS when `etag` is supplied, or
    /// `If-None-Match: *` append-only creation semantics otherwise.
    pub fn put_checkpoint_bytes_if_match(
        &self,
        rel_path: &str,
        bytes: &[u8],
        if_match: Option<&str>,
    ) -> Result<(), String> {
        self.put_object_bytes(rel_path, bytes, true, if_match)
    }
}

impl ByocSyncTransport for ByocWebDavTransport {
    fn list_delta_paths(&self) -> Result<Vec<String>, String> {
        let top_hrefs = self.propfind_hrefs(&format!("{BYOC_ROOT_DIR}/{BYOC_DELTAS_DIR}"))?;
        let mut device_dirs = BTreeSet::new();
        for href in top_hrefs {
            if let Some(dev) = extract_subsegment_after_for_base(
                &href,
                &format!("{BYOC_ROOT_DIR}/{BYOC_DELTAS_DIR}/"),
                &self.base_url,
            ) {
                if validate_segment(&dev, "device_id").is_ok() {
                    device_dirs.insert(dev);
                }
            }
        }
        let mut deltas = Vec::new();
        for dev in device_dirs {
            let dir_rel = format!("{BYOC_ROOT_DIR}/{BYOC_DELTAS_DIR}/{dev}");
            let child_hrefs = self.propfind_hrefs(&dir_rel)?;
            for href in child_hrefs {
                if let Some(fname) = extract_subsegment_after_for_base(
                    &href,
                    &format!("{dir_rel}/"),
                    &self.base_url,
                ) {
                    if !fname.starts_with('.')
                        && fname.ends_with(BYOC_DELTA_EXT)
                        && validate_segment(&fname, "delta_file").is_ok()
                    {
                        deltas.push(format!("{dir_rel}/{fname}"));
                    }
                }
            }
        }
        deltas.sort();
        deltas.dedup();
        Ok(deltas)
    }

    fn put_delta_bytes(&self, rel_path: &str, bytes: &[u8]) -> Result<(), String> {
        self.put_object_bytes(rel_path, bytes, true, None)
    }

    fn get_delta_bytes(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        normalize_and_validate_rel_path(rel_path)?;
        self.get_object_bytes(rel_path)
    }

    fn list_checkpoint_paths(&self) -> Result<Vec<String>, String> {
        let ckpt_dir = format!("{BYOC_ROOT_DIR}/{BYOC_CHECKPOINTS_DIR}");
        let hrefs = self.propfind_hrefs(&ckpt_dir)?;
        let mut out = Vec::new();
        for href in hrefs {
            if let Some(fname) =
                extract_subsegment_after_for_base(&href, &format!("{ckpt_dir}/"), &self.base_url)
            {
                if !fname.starts_with('.')
                    && fname.ends_with(BYOC_CHECKPOINT_EXT)
                    && validate_segment(&fname, "checkpoint_file").is_ok()
                {
                    out.push(format!("{ckpt_dir}/{fname}"));
                }
            }
        }
        out.sort();
        out.dedup();
        Ok(out)
    }

    fn put_checkpoint_bytes(&self, rel_path: &str, bytes: &[u8]) -> Result<(), String> {
        // Use If-Match CAS when an ETag was previously observed for this path; otherwise
        // enforce append-only creation semantics via If-None-Match: *.
        let observed_etag = self
            .checkpoint_etags
            .lock()
            .ok()
            .and_then(|map| map.get(rel_path).cloned());
        self.put_checkpoint_bytes_if_match(rel_path, bytes, observed_etag.as_deref())
    }

    fn get_checkpoint_bytes(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        normalize_and_validate_rel_path(rel_path)?;
        self.get_object_bytes(rel_path)
    }

    fn delete_object(&self, rel_path: &str) -> Result<(), String> {
        normalize_and_validate_rel_path(rel_path)?;
        let url = self.object_url(rel_path);
        let req = self.apply_headers(self.agent.delete(&url));
        match req.call() {
            Ok(resp) => {
                if resp.status() >= 300 {
                    Err(format!(
                        "WebDAV DELETE {url} returned HTTP {}",
                        resp.status()
                    ))
                } else {
                    Ok(())
                }
            }
            Err(ureq::Error::Status(404, _)) => Ok(()),
            Err(ureq::Error::Status(code, _)) => {
                Err(format!("WebDAV DELETE {url} failed with HTTP {code}"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("WebDAV DELETE {url} transport error: {t}"))
            }
        }
    }
}

fn strip_xml_comments(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 4..];
        if let Some(end) = after.find("-->") {
            rest = &after[end + 3..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn decode_basic_xml_entities(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';') {
            let entity = &after[..semi];
            let replacement = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => None,
            };
            if let Some(ch) = replacement {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn is_href_tag_name(full_tag: &str) -> bool {
    let local = full_tag
        .rsplit_once(':')
        .map_or(full_tag, |(_, local)| local);
    local.eq_ignore_ascii_case("href")
}

pub fn extract_webdav_hrefs(xml: &str) -> Vec<String> {
    let cleaned = strip_xml_comments(xml);
    let mut hrefs = Vec::new();
    let bytes = cleaned.as_bytes();
    let mut cursor = 0usize;

    while let Some(lt_rel) = cleaned[cursor..].find('<') {
        let lt = cursor + lt_rel;
        if cleaned[lt..].starts_with("<?") || cleaned[lt..].starts_with("<!") || cleaned[lt..].starts_with("</") {
            cursor = lt + 2;
            continue;
        }
        let Some(gt_rel) = cleaned[lt + 1..].find('>') else {
            break;
        };
        let gt = lt + 1 + gt_rel;
        let tag_inner = cleaned[lt + 1..gt].trim();
        if tag_inner.is_empty() || tag_inner.ends_with('/') {
            cursor = gt + 1;
            continue;
        }
        let tag_name = tag_inner
            .split_ascii_whitespace()
            .next()
            .unwrap_or("");
        if !is_href_tag_name(tag_name) {
            cursor = gt + 1;
            continue;
        }
        // Find matching closing tag </tag_name> (case-insensitive)
        let content_start = gt + 1;
        let mut search = content_start;
        let mut matched_end = None;
        while search < bytes.len() {
            let Some(close_rel) = cleaned[search..].find("</") else {
                break;
            };
            let close_start = search + close_rel;
            let Some(close_gt_rel) = cleaned[close_start + 2..].find('>') else {
                break;
            };
            let close_gt = close_start + 2 + close_gt_rel;
            let close_name = cleaned[close_start + 2..close_gt].trim();
            if close_name.eq_ignore_ascii_case(tag_name) {
                matched_end = Some((close_start, close_gt + 1));
                break;
            }
            search = close_gt + 1;
        }
        let Some((content_end, next_cursor)) = matched_end else {
            break;
        };
        let raw = decode_basic_xml_entities(cleaned[content_start..content_end].trim());
        if !raw.is_empty() {
            hrefs.push(raw);
        }
        cursor = next_cursor;
    }
    hrefs
}

fn percent_decode_path(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hex_str = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            let val = u8::from_str_radix(hex_str, 16).ok()?;
            if val == 0 || val == b'/' || val == b'\\' {
                return None;
            }
            out.push(val);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    let decoded = String::from_utf8(out).ok()?;
    if decoded.contains('\\') || decoded.contains('\0') {
        return None;
    }
    Some(decoded)
}

fn same_origin(a: &url::Url, b: &url::Url) -> bool {
    a.scheme().eq_ignore_ascii_case(b.scheme())
        && a.host_str()
            .zip(b.host_str())
            .is_some_and(|(ha, hb)| ha.eq_ignore_ascii_case(hb))
        && a.port_or_known_default() == b.port_or_known_default()
}

fn extract_subsegment_after_for_base(href: &str, marker: &str, base_url: &str) -> Option<String> {
    let path_only = if let Ok(parsed) = url::Url::parse(href) {
        let base_parsed = url::Url::parse(base_url).ok()?;
        if !same_origin(&parsed, &base_parsed) {
            return None;
        }
        percent_decode_path(parsed.path())?
    } else {
        if href.starts_with("//") {
            return None;
        }
        percent_decode_path(href)?
    };
    let idx = path_only.find(marker)?;
    let rest = path_only[idx + marker.len()..].trim_end_matches('/');
    if rest.is_empty() || rest.contains('/') || rest == "." || rest == ".." {
        return None;
    }
    Some(rest.to_string())
}

fn redact_proxy_url_userinfo(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(mut parsed) = url::Url::parse(trimmed) {
        if !parsed.username().is_empty() || parsed.password().is_some() {
            let _ = parsed.set_username("***");
            let _ = parsed.set_password(None);
        }
        return parsed.to_string();
    }
    if let Some((scheme, rest)) = trimmed.split_once("://") {
        if let Some((_userinfo, host_part)) = rest.rsplit_once('@') {
            return format!("{scheme}://***@{host_part}");
        }
        return format!("{scheme}://<redacted>");
    }
    "<redacted>".to_string()
}

fn redact_proxy_error(raw_err: &str, raw_proxy: &str) -> String {
    let mut out = raw_err.to_string();
    let trimmed_proxy = raw_proxy.trim();
    if !trimmed_proxy.is_empty() {
        let safe_proxy = redact_proxy_url_userinfo(trimmed_proxy);
        if out.contains(trimmed_proxy) {
            out = out.replace(trimmed_proxy, &safe_proxy);
        }
        if let Ok(parsed) = url::Url::parse(trimmed_proxy) {
            let user = parsed.username();
            if !user.is_empty() {
                out = out.replace(user, "***");
            }
            if let Some(pass) = parsed.password().filter(|p| !p.is_empty()) {
                out = out.replace(pass, "***");
            }
        } else if let Some((_scheme, rest)) = trimmed_proxy.split_once("://") {
            if let Some((userinfo, _host)) = rest.rsplit_once('@') {
                if !userinfo.is_empty() {
                    out = out.replace(userinfo, "***");
                }
                if let Some((user, pass)) = userinfo.split_once(':') {
                    if !user.is_empty() {
                        out = out.replace(user, "***");
                    }
                    if !pass.is_empty() {
                        out = out.replace(pass, "***");
                    }
                }
            }
        }
    }
    let mut scrubbed = String::with_capacity(out.len());
    let mut rest = out.as_str();
    while let Some(scheme_pos) = rest.find("://") {
        let after_scheme = &rest[scheme_pos + 3..];
        let seg_end = after_scheme
            .find(['/', ' ', '\t', '\r', '\n', ')', ']', '"', '\''])
            .unwrap_or(after_scheme.len());
        let authority = &after_scheme[..seg_end];
        if let Some(at_pos) = authority.rfind('@') {
            scrubbed.push_str(&rest[..scheme_pos + 3]);
            scrubbed.push_str("***");
            scrubbed.push_str(&authority[at_pos..]);
            rest = &after_scheme[seg_end..];
        } else {
            scrubbed.push_str(&rest[..scheme_pos + 3 + seg_end]);
            rest = &after_scheme[seg_end..];
        }
    }
    scrubbed.push_str(rest);
    scrubbed
}

#[cfg(test)]
mod tests {
    use super::{redact_proxy_error, ByocWebDavAuth, ByocWebDavTransport};

    #[test]
    fn redact_proxy_error_strips_valid_and_malformed_userinfo() {
        let valid_proxy = "http://alice:s3cr3t-pw@proxy.example:8080";
        let err = format!("failed parsing {valid_proxy} (user alice, pass s3cr3t-pw)");
        let redacted = redact_proxy_error(&err, valid_proxy);
        assert!(!redacted.contains("alice"), "leaked username: {redacted}");
        assert!(
            !redacted.contains("s3cr3t-pw"),
            "leaked password: {redacted}"
        );
        assert!(
            redacted.contains("http://***@proxy.example:8080"),
            "expected redacted host: {redacted}"
        );

        let malformed_proxy = "ftp://bob:p@ssword!@bad host:9999";
        let err2 = format!("proxy parse error: {malformed_proxy}");
        let redacted2 = redact_proxy_error(&err2, malformed_proxy);
        assert!(!redacted2.contains("bob"), "leaked username: {redacted2}");
        assert!(
            !redacted2.contains("p@ssword!"),
            "leaked password: {redacted2}"
        );
        assert!(
            redacted2.contains("ftp://***@bad host:9999"),
            "expected redacted malformed host: {redacted2}"
        );

        let generic = redact_proxy_error(
            "connect via socks5://carol:hunter2@10.0.0.1:1080 failed",
            "",
        );
        assert!(!generic.contains("carol"));
        assert!(!generic.contains("hunter2"));
        assert!(generic.contains("socks5://***@10.0.0.1:1080"));
    }

    #[test]
    fn webdav_transport_new_redacts_proxy_userinfo_on_error() {
        let res = ByocWebDavTransport::new(
            "https://dav.example.com/sync",
            ByocWebDavAuth::None,
            Some("invalid-scheme://secretuser:secretpass@proxy.example:8080"),
        );
        let err = match res {
            Ok(_) => panic!("expected invalid proxy URL error"),
            Err(e) => e,
        };
        assert!(!err.contains("secretuser"), "leaked username: {err}");
        assert!(!err.contains("secretpass"), "leaked password: {err}");
    }
}
