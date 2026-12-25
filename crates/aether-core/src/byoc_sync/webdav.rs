use std::collections::BTreeSet;
use std::io::Read;
use std::net::{SocketAddr, ToSocketAddrs};
use std::time::Duration;

use zeroize::Zeroizing;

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

impl ByocWebDavAuth {
    fn header_value(&self) -> Option<String> {
        use base64::engine::general_purpose::STANDARD as B64;
        use base64::Engine;
        match self {
            Self::None => None,
            Self::Basic { username, password } => {
                let raw = Zeroizing::new(format!("{username}:{password}"));
                Some(format!("Basic {}", B64.encode(raw.as_bytes())))
            }
            Self::Bearer(tok) => {
                let trimmed = tok.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(format!("Bearer {trimmed}"))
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
            let proxy = ureq::Proxy::new(raw_proxy)
                .map_err(|e| format!("Invalid WebDAV proxy URL: {e}"))?;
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
        if if_none_match_star {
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
                    Ok(())
                }
            }
            Err(ureq::Error::Status(code, _)) => {
                Err(format!("WebDAV PUT {url} failed with HTTP {code}"))
            }
            Err(ureq::Error::Transport(t)) => Err(format!("WebDAV PUT {url} transport error: {t}")),
        }
    }
}

impl ByocSyncTransport for ByocWebDavTransport {
    fn list_delta_paths(&self) -> Result<Vec<String>, String> {
        let top_hrefs = self.propfind_hrefs(&format!("{BYOC_ROOT_DIR}/{BYOC_DELTAS_DIR}"))?;
        let mut device_dirs = BTreeSet::new();
        for href in top_hrefs {
            if let Some(dev) =
                extract_subsegment_after(&href, &format!("{BYOC_ROOT_DIR}/{BYOC_DELTAS_DIR}/"))
            {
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
                if let Some(fname) = extract_subsegment_after(&href, &format!("{dir_rel}/")) {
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
        self.put_object_bytes(rel_path, bytes, true)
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
            if let Some(fname) = extract_subsegment_after(&href, &format!("{ckpt_dir}/")) {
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
        self.put_object_bytes(rel_path, bytes, false)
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

pub fn extract_webdav_hrefs(xml: &str) -> Vec<String> {
    let mut hrefs = Vec::new();
    let lower = xml.to_ascii_lowercase();
    let mut cursor = 0usize;
    while let Some(open_rel) = lower[cursor..].find("href>") {
        let tag_end = cursor + open_rel + "href>".len();
        // Verify this is an opening tag (<href> or <d:href> etc.), not </href>
        let prefix_start = lower[cursor..cursor + open_rel]
            .rfind('<')
            .map(|i| cursor + i);
        let is_closing = prefix_start.is_some_and(|s| lower[s..].starts_with("</"));
        if is_closing {
            cursor = tag_end;
            continue;
        }
        if let Some(close_rel) = lower[tag_end..].find("</") {
            let raw = xml[tag_end..tag_end + close_rel].trim();
            if !raw.is_empty() {
                hrefs.push(raw.to_string());
            }
            cursor = tag_end + close_rel + 2;
        } else {
            break;
        }
    }
    hrefs
}

fn extract_subsegment_after(href: &str, marker: &str) -> Option<String> {
    let path_only = if let Ok(parsed) = url::Url::parse(href) {
        parsed.path().to_string()
    } else {
        href.to_string()
    };
    let idx = path_only.find(marker)?;
    let rest = path_only[idx + marker.len()..].trim_end_matches('/');
    if rest.is_empty() || rest.contains('/') {
        return None;
    }
    Some(rest.to_string())
}
