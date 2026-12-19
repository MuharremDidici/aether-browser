//! Safe Browsing threat detection, IDN/punycode homograph protection,
//! URL protocol validation, tracking query parameter stripping, and auth/challenge exemptions.

mod homograph;
mod page_signals;
#[cfg(test)]
mod tests;
mod tracking;

use std::sync::atomic::Ordering;

use adblock::request::Request;
use serde::{Deserialize, Serialize};

use aether_core::models::{CertificateSummary, SiteSecurityInfo};

use self::homograph::{detect_idn_homograph, DEFAULT_PROTECTED_DOMAINS, PROTECTED_BRANDS};
use self::tracking::{is_gpc_sensitive_auth_host, is_tracking_query_param_for_host};
use crate::{
    is_local_host, matches_domain_set, normalize_host_str, normalize_hostname, ShieldEngine,
};

pub use self::homograph::{
    check_typosquatting, damerau_levenshtein, uts39_skeleton, TyposquattingMatch,
};
pub use self::page_signals::{
    detect_suspicious_page_signals, SuspiciousPageReport, SuspiciousSignal, SuspiciousSignalKind,
};
#[cfg(test)]
pub(crate) use self::tracking::is_exempt_infrastructure_path;
pub(crate) use self::tracking::{
    is_cookie_banner_request, is_cryptominer, is_exempt_infrastructure_path_parts,
};

const BLOCKED_PROTOCOLS: &[&str] = &[
    "javascript",
    "vbscript",
    "file",
    "smb",
    "ms-msdt",
    "ms-officecmd",
    "search-ms",
    "shell",
    "ftp",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreatInfo {
    pub kind: String,
    pub reason: String,
    pub host: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
}

impl ShieldEngine {
    /// Checks a top-level navigation URL for malware/phishing/badware threats AND
    /// IDN/punycode homograph spoofing or credential-in-URL phishing.
    pub fn check_main_frame_threat(&self, url: &str) -> Option<ThreatInfo> {
        if !self.config.enabled || !self.config.safe_browsing {
            return None;
        }
        let parsed = url::Url::parse(url).ok()?;
        let scheme = parsed.scheme();
        if scheme != "http" && scheme != "https" {
            return None;
        }
        let host = parsed
            .host_str()?
            .trim_end_matches('.')
            .to_ascii_lowercase();
        if host.is_empty() || is_local_host(&host) {
            return None;
        }

        // 1. Deceptive userinfo credential-in-URL phishing (e.g. https://google.com@evil.xyz or https://:google.com@evil.xyz)
        let user = parsed.username();
        let pass = parsed.password().unwrap_or("");
        if !user.is_empty() || !pass.is_empty() {
            let user_lower = user.to_ascii_lowercase();
            let pass_lower = pass.to_ascii_lowercase();
            let is_deceptive = |s: &str| {
                !s.is_empty() && (s.contains('.') || PROTECTED_BRANDS.iter().any(|b| s.contains(b)))
            };
            if is_deceptive(&user_lower) || is_deceptive(&pass_lower) {
                let shown = if !user.is_empty() { user } else { pass };
                return Some(ThreatInfo {
                    kind: "phishing".to_string(),
                    reason: format!(
                        "Deceptive URL credentials ('{}@{}') attempting to spoof destination",
                        shown, host
                    ),
                    host,
                    rule: Some("aether:userinfo-phish-guard".to_string()),
                });
            }
        }

        // 2. IDN / Punycode Homograph Spoofing Detector
        if let Some(reason) = detect_idn_homograph(&host, url) {
            return Some(ThreatInfo {
                kind: "homograph".to_string(),
                reason,
                host,
                rule: Some("aether:idn-homograph-guard".to_string()),
            });
        }

        // 3. Curated & Community Malware / Phishing / Badware Engine
        if self.config.block_malware {
            if let Ok(req) = Request::new(url, url, "document", "GET") {
                let res = self.malware_engine.check_network_request(&req);
                if res.should_block() {
                    let matched_rule = res.filter.as_ref().and_then(|f| f.raw_line.clone());
                    let kind = if is_cryptominer(url, matched_rule.as_deref()) {
                        "cryptominer"
                    } else if url.to_ascii_lowercase().contains("phish") {
                        "phishing"
                    } else {
                        "malware"
                    };
                    return Some(ThreatInfo {
                        kind: kind.to_string(),
                        reason: format!("Blocked by Aether Safe Browsing ({kind} domain: {host})"),
                        host,
                        rule: matched_rule.or_else(|| Some("aether:malware-list".to_string())),
                    });
                }
            }
        }

        None
    }

    /// Returns true if `Sec-GPC: 1` should be attached to top-level document navigations for `url`.
    /// Disabled on whitelisted sites and auth/SSO/challenge hosts where extra/GPC headers break login.
    pub fn should_send_gpc_for(&self, url: &str) -> bool {
        if !self.config.enabled {
            return false;
        }
        let host = normalize_hostname(url);
        if self.is_whitelisted_host(&host) {
            return false;
        }
        let policy = self.effective_policy_for_host(&host);
        if !policy.enabled || !(policy.anti_fingerprint || policy.block_trackers) {
            return false;
        }
        !is_gpc_sensitive_auth_host(&host)
    }

    /// Computes `SiteSecurityInfo` for a URL without fabricating fake TLS certificate data.
    pub fn site_security_info(&self, url: &str, tab_id: Option<&str>) -> SiteSecurityInfo {
        self.site_security_info_with_cert(url, tab_id, None)
    }

    /// Computes `SiteSecurityInfo` with optional verified certificate metadata from WebView2.
    pub fn site_security_info_with_cert(
        &self,
        url: &str,
        tab_id: Option<&str>,
        certificate: Option<CertificateSummary>,
    ) -> SiteSecurityInfo {
        let mut info = SiteSecurityInfo::from_url(url);
        let host = normalize_hostname(url);
        info.is_whitelisted = !host.is_empty() && matches_domain_set(&host, &self.whitelist);

        let (tab_blocked, origin_blocked) = if let Ok(detail) = self.detail_stats.lock() {
            let tb = tab_id
                .and_then(|id| detail.per_tab_blocked.get(id).copied())
                .unwrap_or(0);
            let ob = detail
                .per_origin_blocked
                .get(&host)
                .map(|e| e.count)
                .unwrap_or(0);
            (tb, ob)
        } else {
            (0, 0)
        };
        info.blocked_on_page = if tab_blocked > 0 {
            tab_blocked
        } else {
            origin_blocked
        };

        // Honest certificate reporting: never fabricate issuer/protocol/validity!
        info.certificate = certificate;
        if let Some(ref cert) = info.certificate {
            if !cert.is_verified || cert.cert_error.is_some() {
                info.state = "warning".to_string();
            }
        }

        info
    }

    /// Strictly validates whether a navigation URL uses an allowed, safe protocol.
    /// Blocks `javascript:`, `file:`, `vbscript:`, `ms-msdt:`, `search-ms:`, `data:text/html`, etc.
    /// Allows `http:`, `https:`, `aether:`, `about:blank`, `blob:`.
    pub fn is_url_allowed(&self, raw_url: &str) -> bool {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            return false;
        }
        if trimmed.eq_ignore_ascii_case("about:blank") {
            return true;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("data:") {
            // Strictly block executable/HTML/SVG data URIs (e.g. data:text/html, data:image/svg+xml)
            let safe_image = lower.starts_with("data:image/png;")
                || lower.starts_with("data:image/jpeg;")
                || lower.starts_with("data:image/gif;")
                || lower.starts_with("data:image/webp;");
            return safe_image;
        }

        match url::Url::parse(trimmed) {
            Ok(parsed) => {
                let scheme = parsed.scheme().to_ascii_lowercase();
                if BLOCKED_PROTOCOLS.contains(&scheme.as_str()) {
                    return false;
                }
                match scheme.as_str() {
                    "https" | "http" | "aether" => true,
                    "view-source" => is_valid_view_source_url(trimmed),
                    "blob" => {
                        let inner = lower.strip_prefix("blob:").unwrap_or("");
                        inner.starts_with("https://")
                            || inner.starts_with("http://")
                            || inner.starts_with("aether://")
                    }
                    "about" => trimmed.eq_ignore_ascii_case("about:blank"),
                    _ => false,
                }
            }
            Err(_) => false,
        }
    }

    /// Sanitizes a URL: rejects dangerous schemes, upgrades `http://` -> `https://` when
    /// `https_only` is enabled (unless local/whitelisted/overridden), and strips known tracking
    /// query parameters. Returns `(sanitized_url, stripped_param_count)`.
    pub fn sanitize_url_with_count(&mut self, raw_url: &str) -> (String, usize) {
        let cleaned: String = raw_url
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim()
            .to_string();

        if cleaned.is_empty() || cleaned.eq_ignore_ascii_case("about:blank") {
            return ("about:blank".to_string(), 0);
        }

        let lower = cleaned.to_ascii_lowercase();
        for proto in BLOCKED_PROTOCOLS {
            if lower.starts_with(&format!("{proto}:")) {
                return ("about:blank".to_string(), 0);
            }
        }
        if lower.starts_with("view-source:") {
            if !is_valid_view_source_url(&cleaned) {
                return ("about:blank".to_string(), 0);
            }
            let inner = cleaned[12..].trim();
            let (sanitized_inner, stripped) = self.sanitize_url_with_count(inner);
            if sanitized_inner == "about:blank" {
                return ("about:blank".to_string(), 0);
            }
            return (format!("view-source:{sanitized_inner}"), stripped);
        }
        if lower.starts_with("data:") {
            return if self.is_url_allowed(&cleaned) {
                (cleaned, 0)
            } else {
                ("about:blank".to_string(), 0)
            };
        }

        let candidate =
            if cleaned.contains("://") || lower.starts_with("about:") || lower.starts_with("blob:")
            {
                cleaned
            } else {
                let head = cleaned.split(['/', '?', '#']).next().unwrap_or("");
                let mut host_part = head;
                if !head.starts_with('[') {
                    if let Some((before_colon, _)) = head.split_once(':') {
                        if !before_colon.eq_ignore_ascii_case("localhost")
                            && !before_colon.contains('.')
                        {
                            return ("about:blank".to_string(), 0);
                        }
                        host_part = before_colon;
                    }
                } else if let Some(end_bracket) = head.find(']') {
                    host_part = &head[..=end_bracket];
                }
                let norm_host = host_part
                    .trim_matches(['[', ']'])
                    .trim_end_matches('.')
                    .to_ascii_lowercase();
                let default_scheme = if norm_host == "localhost"
                    || norm_host.ends_with(".localhost")
                    || norm_host == "127.0.0.1"
                    || norm_host == "::1"
                    || norm_host
                        .parse::<std::net::IpAddr>()
                        .map(|ip| ip.is_loopback())
                        .unwrap_or(false)
                {
                    "http"
                } else {
                    "https"
                };
                format!("{default_scheme}://{cleaned}")
            };

        if !self.is_url_allowed(&candidate) {
            return ("about:blank".to_string(), 0);
        }

        let mut parsed = match url::Url::parse(&candidate) {
            Ok(u) => u,
            Err(_) => return ("about:blank".to_string(), 0),
        };

        let host = parsed
            .host_str()
            .map(normalize_host_str)
            .unwrap_or_default();
        let policy = self.effective_policy_for_host(&host);

        // HTTPS-Only upgrade (respects whitelist & per-site override)
        if policy.enabled
            && policy.https_only
            && parsed.scheme() == "http"
            && !is_local_host(&host)
            && !matches_domain_set(&host, &self.whitelist)
            && parsed.set_scheme("https").is_ok()
        {
            self.atomic_stats
                .https_upgrades
                .fetch_add(1, Ordering::Relaxed);
        }

        let mut stripped_count: usize = 0;

        // Strip universal tracking query parameters (preserving OAuth 2.0 / OIDC / app params)
        if policy.enabled && self.config.strip_tracking_params && parsed.query().is_some() {
            let original_pairs: Vec<(String, String)> = parsed
                .query_pairs()
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect();

            let mut kept: Vec<(String, String)> = Vec::with_capacity(original_pairs.len());

            for (k, v) in original_pairs {
                let kl = k.to_ascii_lowercase();
                if is_tracking_query_param_for_host(&kl, &host) {
                    stripped_count += 1;
                } else {
                    kept.push((k, v));
                }
            }

            if stripped_count > 0 {
                self.atomic_stats
                    .tracking_params_stripped
                    .fetch_add(stripped_count as u64, Ordering::Relaxed);
                if kept.is_empty() {
                    parsed.set_query(None);
                } else {
                    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
                    for (k, v) in kept {
                        serializer.append_pair(&k, &v);
                    }
                    parsed.set_query(Some(&serializer.finish()));
                }
            }
        }

        (parsed.to_string(), stripped_count)
    }

    /// Backwards-compatible wrapper returning only the sanitized URL string.
    pub fn sanitize_url(&mut self, raw_url: &str) -> String {
        self.sanitize_url_with_count(raw_url).0
    }

    /// Checks `url_or_host` for UTS #39 confusable / Damerau-Levenshtein typo-squatting
    /// against `visited_domains` plus built-in protected brand domains.
    pub fn check_typosquatting(
        &self,
        url_or_host: &str,
        visited_domains: &[&str],
    ) -> Option<TyposquattingMatch> {
        if let Some(hit) = check_typosquatting(url_or_host, visited_domains) {
            return Some(hit);
        }
        check_typosquatting(url_or_host, DEFAULT_PROTECTED_DOMAINS)
    }

    /// Deterministically inspects page text or HTML for hidden prompt-injection and
    /// fake tech-support scam signals.
    pub fn detect_suspicious_page_signals(&self, text_or_html: &str) -> SuspiciousPageReport {
        detect_suspicious_page_signals(text_or_html)
    }
}

/// Pure, stateless URL sanitizer for clipboard "Copy Clean Link" actions.
///
/// Rejects dangerous schemes (returning `"about:blank"`), strips ClearURLs / universal
/// tracking query parameters (preserving OAuth 2.0 / OIDC params and URL fragments),
/// and preserves valid `http://` / `https://` schemes without mutating engine state.
pub fn sanitize_copied_url(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string();

    if cleaned.is_empty() || cleaned.eq_ignore_ascii_case("about:blank") {
        return "about:blank".to_string();
    }

    let lower = cleaned.to_ascii_lowercase();
    for proto in BLOCKED_PROTOCOLS {
        if lower.starts_with(&format!("{proto}:")) {
            return "about:blank".to_string();
        }
    }
    if lower.starts_with("view-source:") {
        if !is_valid_view_source_url(&cleaned) {
            return "about:blank".to_string();
        }
        let inner = cleaned[12..].trim();
        let inner_clean = sanitize_copied_url(inner);
        return if inner_clean == "about:blank" {
            "about:blank".to_string()
        } else {
            format!("view-source:{inner_clean}")
        };
    }
    if lower.starts_with("data:") {
        let safe_image = lower.starts_with("data:image/png;")
            || lower.starts_with("data:image/jpeg;")
            || lower.starts_with("data:image/gif;")
            || lower.starts_with("data:image/webp;");
        return if safe_image {
            cleaned
        } else {
            "about:blank".to_string()
        };
    }

    let candidate = if cleaned.contains("://")
        || lower.starts_with("about:")
        || lower.starts_with("blob:")
    {
        cleaned
    } else {
        let head = cleaned.split(['/', '?', '#']).next().unwrap_or("");
        if head.contains(' ') || head.is_empty() {
            return "about:blank".to_string();
        }
        if !head.starts_with('[') {
            if let Some((before_colon, _)) = head.split_once(':') {
                if !before_colon.eq_ignore_ascii_case("localhost") && !before_colon.contains('.') {
                    return "about:blank".to_string();
                }
            }
        }
        let norm_host = head
            .split(':')
            .next()
            .unwrap_or("")
            .trim_matches(['[', ']'])
            .trim_end_matches('.')
            .to_ascii_lowercase();
        let default_scheme = if norm_host == "localhost"
            || norm_host.ends_with(".localhost")
            || norm_host == "127.0.0.1"
            || norm_host == "::1"
        {
            "http"
        } else {
            "https"
        };
        format!("{default_scheme}://{cleaned}")
    };

    let Ok(mut parsed) = url::Url::parse(&candidate) else {
        return "about:blank".to_string();
    };
    let scheme = parsed.scheme().to_ascii_lowercase();
    if BLOCKED_PROTOCOLS.contains(&scheme.as_str()) {
        return "about:blank".to_string();
    }
    match scheme.as_str() {
        "https" | "http" | "aether" => {}
        "blob" => {
            let inner = lower.strip_prefix("blob:").unwrap_or("");
            if !(inner.starts_with("https://")
                || inner.starts_with("http://")
                || inner.starts_with("aether://"))
            {
                return "about:blank".to_string();
            }
            return parsed.to_string();
        }
        "about" => return "about:blank".to_string(),
        _ => return "about:blank".to_string(),
    }

    if parsed.query().is_some() {
        let host = parsed
            .host_str()
            .map(normalize_host_str)
            .unwrap_or_default();
        let original_pairs: Vec<(String, String)> = parsed
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        let mut kept: Vec<(String, String)> = Vec::with_capacity(original_pairs.len());
        let mut stripped_any = false;
        for (k, v) in original_pairs {
            let kl = k.to_ascii_lowercase();
            if is_tracking_query_param_for_host(&kl, &host) {
                stripped_any = true;
            } else {
                kept.push((k, v));
            }
        }
        if stripped_any {
            if kept.is_empty() {
                parsed.set_query(None);
            } else {
                let mut serializer = url::form_urlencoded::Serializer::new(String::new());
                for (k, v) in kept {
                    serializer.append_pair(&k, &v);
                }
                parsed.set_query(Some(&serializer.finish()));
            }
        }
    }

    parsed.to_string()
}

/// Recursively validates a `view-source:` URL, requiring a single `view-source:` prefix
/// wrapping a valid `http://` or `https://` URL (rejecting `javascript:`, `file:`,
/// `data:`, `aether:`, and nested `view-source:view-source:` chains).
pub fn is_valid_view_source_url(raw_url: &str) -> bool {
    let trimmed = raw_url.trim();
    let Some(prefix) = trimmed.get(..12) else {
        return false;
    };
    if !prefix.eq_ignore_ascii_case("view-source:") {
        return false;
    }
    let inner = trimmed[12..].trim();
    if inner.is_empty() || inner.chars().any(|c| c.is_control()) {
        return false;
    }
    // Reject nested view-source: or non-http(s) inner schemes
    if inner
        .get(..12)
        .map(|p| p.eq_ignore_ascii_case("view-source:"))
        .unwrap_or(false)
    {
        return false;
    }
    let Ok(parsed) = url::Url::parse(inner) else {
        return false;
    };
    matches!(parsed.scheme(), "http" | "https")
        && parsed.host_str().map(|h| !h.is_empty()).unwrap_or(false)
}

/// Validates a user-initiated local `file://` URL for safe viewable document/image extensions
/// (`.html`, `.htm`, `.pdf`, `.png`, `.jpg`, `.jpeg`, `.webp`, `.txt`),
/// rejecting remote UNC/SMB hosts, path traversal (`..`), SVG scripts, and executable file types.
/// Note: Web-initiated `file://` navigations remain unconditionally blocked by `is_url_allowed`.
pub fn is_safe_local_file_url(raw_url: &str) -> bool {
    const SAFE_EXTS: &[&str] = &["html", "htm", "pdf", "png", "jpg", "jpeg", "webp", "txt"];
    let trimmed = raw_url.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return false;
    }
    let lower_trimmed = trimmed.to_ascii_lowercase();
    if lower_trimmed.contains("%2f") || lower_trimmed.contains("%5c") {
        return false;
    }
    if trimmed.split(['/', '\\']).any(|seg| {
        seg == ".."
            || seg.eq_ignore_ascii_case("%2e%2e")
            || seg.eq_ignore_ascii_case("%2e.")
            || seg.eq_ignore_ascii_case(".%2e")
    }) {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    if parsed.scheme() != "file" {
        return false;
    }
    if !matches!(parsed.host_str(), None | Some("") | Some("localhost")) {
        return false;
    }
    let Ok(path) = parsed.to_file_path() else {
        return false;
    };
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return false;
    }
    let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if file_name.contains(':') {
        return false;
    }
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    SAFE_EXTS
        .iter()
        .any(|allowed| ext.eq_ignore_ascii_case(allowed))
}
