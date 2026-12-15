//! Safe Browsing threat detection, IDN/punycode homograph protection,
//! URL protocol validation, tracking query parameter stripping, and auth/challenge exemptions.

use adblock::request::Request;
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;

use aether_core::models::{CertificateSummary, SiteSecurityInfo};

use crate::{
    host_matches_domain, is_local_host, matches_domain_set, normalize_host_str, normalize_hostname,
    ShieldEngine,
};

const CRYPTOMINER_MARKERS: &[&str] = &[
    "coinhive",
    "coin-hive",
    "authedmine",
    "cryptoloot",
    "crypto-loot",
    "cryptonight",
    "minero.cc",
    "webminepool",
    "webmine.cz",
    "ppoi.org",
    "jsecoin",
    "monerominer",
    "coinimp",
    "webminer",
    "deepminer",
    "ad-miner",
    "browsermine",
    "xmrig",
    "supportxmr",
    "minexmr",
    "nanopool",
    "cryptojacking",
];

const COOKIE_CMP_MARKERS: &[&str] = &[
    "cookielaw",
    "onetrust",
    "cookiebot",
    "privacy-mgmt",
    "quantcast",
    "consensu.org",
    "privacy-center",
    "iubenda",
    "usercentrics",
    "trustarc",
    "trustcommander",
    "osano",
    "termly",
    "cookieyes",
    "cookie-script",
    "consentmanager",
    "cookieconsent",
    "axept.io",
    "ketch",
    "didomi",
    "fundingchoices",
    "cmp",
];

/// Comprehensive Brave/Firefox-grade tracking query parameter list.
/// Preserves OAuth 2.0 / OIDC / application query params (`code`, `state`, `redirect_uri`, etc.).
const TRACKING_QUERY_PARAMS: &[&str] = &[
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_term",
    "utm_content",
    "utm_id",
    "utm_cid",
    "utm_reader",
    "utm_name",
    "utm_pubreferrer",
    "fbclid",
    "fb_action_ids",
    "fb_action_types",
    "fb_source",
    "gclid",
    "dclid",
    "gbraid",
    "wbraid",
    "msclkid",
    "mc_eid",
    "mc_cid",
    "yclid",
    "ysclid",
    "igshid",
    "igsh",
    "_hsenc",
    "_hsmi",
    "hsctatracking",
    "mkt_tok",
    "oly_enc_id",
    "oly_anon_id",
    "vero_id",
    "twclid",
    "ttclid",
    "li_fat_id",
    "scid",
    "s_cid",
    "ref_src",
    "ref_url",
    "spm",
    "wickedid",
    "rb_clickid",
    "_openstat",
    "epik",
    "irclickid",
    "ndclid",
    "srsltid",
    "zanpid",
    "_gl",
    "_ga",
    "pk_campaign",
    "pk_kwd",
    "pk_source",
    "pk_medium",
    "pk_content",
    "mtm_campaign",
    "mtm_source",
    "mtm_medium",
    "mtm_kwd",
    "mtm_content",
    "sc_campaign",
    "sc_channel",
    "sc_content",
    "sc_medium",
    "sc_outcome",
    "sc_geo",
    "trk",
    "trkcampaign",
];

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

const PROTECTED_BRANDS: &[&str] = &[
    "google",
    "paypal",
    "apple",
    "microsoft",
    "amazon",
    "github",
    "netflix",
    "facebook",
    "instagram",
    "twitter",
    "binance",
    "coinbase",
    "metamask",
    "ledger",
    "steam",
    "steamcommunity",
    "discord",
    "icloud",
    "outlook",
    "dropbox",
    "cloudflare",
    "garanti",
    "ziraat",
    "akbank",
    "isbank",
    "turkiye",
    "edevlet",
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

pub(crate) fn is_tracking_query_param(lower_key: &str) -> bool {
    lower_key.starts_with("utm_")
        || lower_key.starts_with("hsa_")
        || TRACKING_QUERY_PARAMS.contains(&lower_key)
}

pub(crate) fn is_tracking_query_param_for_host(lower_key: &str, host: &str) -> bool {
    if lower_key == "si" {
        const SI_SHARE_HOSTS: &[&str] = &[
            "youtube.com",
            "youtu.be",
            "spotify.com",
            "tiktok.com",
            "soundcloud.com",
            "twitch.tv",
        ];
        return !host.is_empty() && SI_SHARE_HOSTS.iter().any(|d| host_matches_domain(host, d));
    }
    is_tracking_query_param(lower_key)
}

pub(crate) fn is_gpc_sensitive_auth_host(host: &str) -> bool {
    const AUTH_HOSTS: &[&str] = &[
        "x.com",
        "twitter.com",
        "arkoselabs.com",
        "funcaptcha.com",
        "accounts.google.com",
        "appleid.apple.com",
        "login.microsoftonline.com",
    ];
    !host.is_empty() && AUTH_HOSTS.iter().any(|d| host_matches_domain(host, d))
}

/// Strictly checks ONLY the parsed URL host and path (never query string or fragment) for
/// standard ACME/OIDC `.well-known/`, WAF/CAPTCHA challenges, and critical SSO/onboarding paths.
#[cfg(test)]
pub(crate) fn is_exempt_infrastructure_path(raw_url: &str) -> bool {
    let Some(parts) = crate::parse_url_parts(raw_url) else {
        return false;
    };
    is_exempt_infrastructure_path_parts(&parts.host, &parts.path, &parts.host, "document")
}

fn is_standard_well_known_path(path: &str) -> bool {
    matches!(
        path,
        "/.well-known/openid-configuration"
            | "/.well-known/oauth-authorization-server"
            | "/.well-known/jwks.json"
            | "/.well-known/assetlinks.json"
            | "/.well-known/apple-app-site-association"
            | "/.well-known/security.txt"
            | "/.well-known/change-password"
            | "/.well-known/webfinger"
    ) || path.starts_with("/.well-known/acme-challenge/")
}

fn is_first_party_origin(host: &str, source_host: &str) -> bool {
    !host.is_empty()
        && !source_host.is_empty()
        && (host_matches_domain(host, source_host) || host_matches_domain(source_host, host))
}

pub(crate) fn is_exempt_infrastructure_path_parts(
    host: &str,
    path: &str,
    source_host: &str,
    resource_type: &str,
) -> bool {
    let is_first_party = is_first_party_origin(host, source_host);
    let is_script = resource_type.eq_ignore_ascii_case("script");
    let is_document = resource_type.eq_ignore_ascii_case("document");

    if path.starts_with("/.well-known/") {
        if !is_standard_well_known_path(path) {
            return false;
        }
        // Standard read-only metadata paths: exempt on first-party non-script origins, or top-level document navigations
        return (is_first_party && !is_script) || is_document;
    }

    if path.starts_with("/cdn-cgi/challenge-platform/")
        || path.starts_with("/cdn-cgi/turnstile/")
        || path.starts_with("/cdn-cgi/l/chk_")
    {
        return is_first_party
            || host_matches_domain(host, "challenges.cloudflare.com")
            || host_matches_domain(host, "cloudflare.com");
    }

    // Challenge / CAPTCHA providers (never match query params)
    const CHALLENGE_HOSTS: &[&str] = &[
        "arkoselabs.com",
        "funcaptcha.com",
        "challenges.cloudflare.com",
        "hcaptcha.com",
        "recaptcha.net",
    ];
    if CHALLENGE_HOSTS.iter().any(|d| host_matches_domain(host, d)) {
        return true;
    }
    if (host == "www.google.com" || host == "google.com") && path.starts_with("/recaptcha/") {
        return true;
    }

    // Identity / SSO providers
    if host == "accounts.google.com"
        && (path.starts_with("/gsi/")
            || path.starts_with("/o/oauth2/")
            || path.starts_with("/v3/signin/")
            || path.starts_with("/_/signin/")
            || path.starts_with("/servicelogin")
            || path.starts_with("/checkcookie")
            || path.starts_with("/accountchooser"))
    {
        return true;
    }
    if host_matches_domain(host, "appleid.apple.com")
        || host_matches_domain(host, "appleid.cdn-apple.com")
        || host_matches_domain(host, "login.microsoftonline.com")
    {
        return true;
    }

    // X / Twitter auth, onboarding & guest-session endpoints (prevents EasyPrivacy breakages)
    if host_matches_domain(host, "x.com") || host_matches_domain(host, "twitter.com") {
        const X_AUTH_PREFIXES: &[&str] = &[
            "/i/flow/",
            "/i/js_inst",
            "/1.1/onboarding/",
            "/i/api/1.1/onboarding/",
            "/1.1/guest/activate",
            "/i/api/1.1/guest/activate",
            "/i/api/1.1/graphql/user_flow.json",
            "/1.1/graphql/user_flow.json",
            "/i/api/1.1/graphql/app_context.json",
            "/1.1/graphql/app_context.json",
            "/i/api/1.1/flow/viewer.json",
            "/i/oauth",
            "/oauth/",
            "/account/access",
        ];
        if X_AUTH_PREFIXES.iter().any(|p| path.starts_with(p)) {
            return true;
        }
    }

    false
}

pub(crate) fn is_cryptominer(url: &str, matched_rule: Option<&str>) -> bool {
    let rule = matched_rule.unwrap_or("");
    CRYPTOMINER_MARKERS.iter().any(|m| {
        crate::contains_ascii_ignore_case(url, m) || crate::contains_ascii_ignore_case(rule, m)
    })
}

pub(crate) fn is_cookie_banner_request(url: &str, matched_rule: Option<&str>) -> bool {
    let rule = matched_rule.unwrap_or("");
    COOKIE_CMP_MARKERS.iter().any(|m| {
        crate::contains_ascii_ignore_case(url, m) || crate::contains_ascii_ignore_case(rule, m)
    })
}

// ============================================================================
// IDN / Punycode Homograph Spoofing Detector (RFC 3492 + Confusable Skeleton)
// ============================================================================

fn detect_idn_homograph(ascii_host: &str, raw_url: &str) -> Option<String> {
    let mut decoded_labels = Vec::new();
    let mut has_punycode = false;

    for label in ascii_host.split('.') {
        if let Some(encoded) = label.strip_prefix("xn--") {
            has_punycode = true;
            if let Some(decoded) = decode_punycode_label(encoded) {
                if has_mixed_confusable_scripts(&decoded) {
                    return Some(format!(
                        "IDN homograph spoofing detected: mixed scripts in '{label}' (decodes to '{decoded}')"
                    ));
                }
                decoded_labels.push(decoded);
            } else {
                decoded_labels.push(label.to_string());
            }
        } else {
            decoded_labels.push(label.to_string());
        }
    }

    // Also inspect raw URL host if non-ASCII Unicode was passed directly
    if !has_punycode {
        if let Some(raw_host) = raw_url
            .split("://")
            .nth(1)
            .and_then(|s| s.split(['/', '?', '#']).next())
            .and_then(|s| s.rsplit('@').next())
            .and_then(|s| s.split(':').next())
        {
            if !raw_host.is_ascii() {
                for label in raw_host.split('.') {
                    if has_mixed_confusable_scripts(label) {
                        return Some(format!(
                            "IDN homograph spoofing detected: mixed scripts in '{label}'"
                        ));
                    }
                }
                has_punycode = true;
                decoded_labels = raw_host.split('.').map(String::from).collect();
            }
        }
    }

    if !has_punycode {
        return None;
    }

    // Check pure-Cyrillic / pure-Greek / confusable-Latin whole-label and hyphen-split
    // token spoofing against protected brands
    for label in &decoded_labels {
        if label.is_ascii() {
            continue;
        }
        let skeleton = confusable_skeleton(label);
        if PROTECTED_BRANDS.iter().any(|&brand| skeleton == brand) {
            return Some(format!(
                "IDN homograph spoofing detected: '{label}' mimics protected brand '{skeleton}'"
            ));
        }
        if label.contains('-') {
            for token in label.split('-') {
                if token.is_ascii() || token.is_empty() {
                    continue;
                }
                let token_skeleton = confusable_skeleton(token);
                if PROTECTED_BRANDS
                    .iter()
                    .any(|&brand| token_skeleton == brand)
                {
                    return Some(format!(
                        "IDN homograph spoofing detected: '{label}' mimics protected brand '{token_skeleton}'"
                    ));
                }
            }
        }
    }

    None
}

fn has_mixed_confusable_scripts(label: &str) -> bool {
    let mut has_latin = false;
    let mut has_cyrillic = false;
    let mut has_greek = false;
    let mut has_confusable_latin = false;
    for ch in label.chars() {
        if ch.is_ascii_alphabetic() {
            has_latin = true;
        } else if matches!(
            ch,
            '\u{0400}'..='\u{04FF}'
                | '\u{0500}'..='\u{052F}'
                | '\u{1C80}'..='\u{1C8F}'
                | '\u{2DE0}'..='\u{2DFF}'
                | '\u{A640}'..='\u{A69F}'
                | '\u{1E030}'..='\u{1E08F}'
        ) {
            has_cyrillic = true;
        } else if matches!(ch, '\u{0370}'..='\u{03FF}' | '\u{1F00}'..='\u{1FFF}') {
            has_greek = true;
        } else if matches!(ch, 'ı' | 'ɡ' | 'ⅼ') {
            has_confusable_latin = true;
        }
    }
    (has_latin && has_cyrillic)
        || (has_latin && has_greek)
        || (has_cyrillic && has_greek)
        || (has_confusable_latin && (has_latin || has_cyrillic || has_greek))
}

fn confusable_skeleton(label: &str) -> String {
    label
        .chars()
        .map(|c| match c {
            // Cyrillic lookalikes -> ASCII Latin
            'а' | 'А' => 'a',
            'с' | 'С' => 'c',
            'е' | 'Е' => 'e',
            'і' | 'І' => 'i',
            'ӏ' | 'Ӏ' => 'l',
            'ј' | 'Ј' => 'j',
            'о' | 'О' => 'o',
            'р' | 'Р' => 'p',
            'ѕ' | 'Ѕ' => 's',
            'х' | 'Х' => 'x',
            'у' | 'У' => 'y',
            'к' | 'К' => 'k',
            'м' | 'М' => 'm',
            'т' | 'Т' => 't',
            'н' | 'Н' => 'h',
            'в' | 'В' => 'b',
            'ԁ' => 'd',
            'ɡ' => 'g',
            'ⅼ' => 'l',
            'ѵ' | 'Ѵ' => 'v',
            'ԝ' | 'Ԝ' => 'w',
            // Latin Extended lookalikes -> ASCII Latin
            'ı' => 'i',
            // Greek lookalikes -> ASCII Latin
            'α' | 'Α' => 'a',
            'Β' => 'b',
            'ε' | 'Ε' => 'e',
            'Η' => 'h',
            'ι' | 'Ι' => 'i',
            'κ' | 'Κ' => 'k',
            'Μ' => 'm',
            'Ν' => 'n',
            'ο' | 'Ο' => 'o',
            'ρ' | 'Ρ' => 'p',
            'τ' | 'Τ' => 't',
            'υ' | 'Υ' => 'u',
            'ν' => 'v',
            'ω' => 'w',
            'χ' | 'Χ' => 'x',
            'Ζ' => 'z',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

/// Pure-Rust RFC 3492 Punycode label decoder (input is the part after `xn--`).
fn decode_punycode_label(input: &str) -> Option<String> {
    const BASE: u32 = 36;
    const TMIN: u32 = 1;
    const TMAX: u32 = 26;
    const SKEW: u32 = 38;
    const DAMP: u32 = 700;
    const INITIAL_BIAS: u32 = 72;
    const INITIAL_N: u32 = 128;

    let mut output: Vec<char> = Vec::new();
    let bytes = input.as_bytes();
    let delim = bytes.iter().rposition(|&b| b == b'-');
    let mut idx = if let Some(d) = delim {
        for &b in &bytes[..d] {
            if !b.is_ascii() {
                return None;
            }
            output.push(b as char);
        }
        d + 1
    } else {
        0
    };

    let mut n = INITIAL_N;
    let mut i: u32 = 0;
    let mut bias = INITIAL_BIAS;

    while idx < bytes.len() {
        let oldi = i;
        let mut w: u32 = 1;
        let mut k = BASE;
        loop {
            if idx >= bytes.len() {
                return None;
            }
            let b = bytes[idx];
            idx += 1;
            let digit = match b {
                b'a'..=b'z' => (b - b'a') as u32,
                b'A'..=b'Z' => (b - b'A') as u32,
                b'0'..=b'9' => (b - b'0') as u32 + 26,
                _ => return None,
            };
            i = i.checked_add(digit.checked_mul(w)?)?;
            let t = if k <= bias {
                TMIN
            } else if k >= bias + TMAX {
                TMAX
            } else {
                k - bias
            };
            if digit < t {
                break;
            }
            w = w.checked_mul(BASE - t)?;
            k += BASE;
        }

        let out_len = (output.len() as u32) + 1;
        let mut delta = if oldi == 0 {
            (i - oldi) / DAMP
        } else {
            (i - oldi) / 2
        };
        delta += delta / out_len;
        let mut k_adapt = 0;
        while delta > ((BASE - TMIN) * TMAX) / 2 {
            delta /= BASE - TMIN;
            k_adapt += BASE;
        }
        bias = k_adapt + (((BASE - TMIN + 1) * delta) / (delta + SKEW));

        n = n.checked_add(i / out_len)?;
        i %= out_len;
        let ch = char::from_u32(n)?;
        output.insert(i as usize, ch);
        i += 1;
    }

    Some(output.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rsec14_infrastructure_path_exemptions_are_strictly_scoped() {
        // Standard .well-known paths allowed on first-party non-script requests
        for path in [
            "/.well-known/openid-configuration",
            "/.well-known/oauth-authorization-server",
            "/.well-known/jwks.json",
            "/.well-known/acme-challenge/token-abc",
            "/.well-known/assetlinks.json",
            "/.well-known/apple-app-site-association",
            "/.well-known/security.txt",
            "/.well-known/change-password",
            "/.well-known/webfinger",
        ] {
            assert!(
                is_exempt_infrastructure_path_parts(
                    "example.org",
                    path,
                    "example.org",
                    "xmlhttprequest"
                ),
                "expected first-party standard metadata path to be exempt: {path}"
            );
            assert!(
                is_exempt_infrastructure_path_parts(
                    "example.org",
                    path,
                    "publisher.org",
                    "document"
                ),
                "expected document navigation to standard metadata path to be exempt: {path}"
            );
            assert!(
                !is_exempt_infrastructure_path_parts(
                    "doubleclick.net",
                    path,
                    "publisher.org",
                    "script"
                ),
                "third-party script on standard .well-known must NOT be exempt: {path}"
            );
            assert!(
                !is_exempt_infrastructure_path_parts(
                    "doubleclick.net",
                    path,
                    "publisher.org",
                    "xmlhttprequest"
                ),
                "third-party XHR on .well-known must NOT be exempt: {path}"
            );
        }

        // Non-standard .well-known paths (e.g. evil.js) must NEVER be exempt, even first-party
        assert!(!is_exempt_infrastructure_path_parts(
            "doubleclick.net",
            "/.well-known/evil.js",
            "publisher.org",
            "script"
        ));
        assert!(!is_exempt_infrastructure_path_parts(
            "example.org",
            "/.well-known/evil.js",
            "example.org",
            "script"
        ));
        assert!(!is_exempt_infrastructure_path_parts(
            "example.org",
            "/.well-known/openid-configuration/evil.js",
            "example.org",
            "script"
        ));

        // /cdn-cgi/ challenge paths only exempt on first-party or Cloudflare hosts
        for path in [
            "/cdn-cgi/challenge-platform/h/b/orchestrate/chl_page/v1",
            "/cdn-cgi/turnstile/v0/api.js",
            "/cdn-cgi/l/chk_captcha",
        ] {
            assert!(is_exempt_infrastructure_path_parts(
                "example.org",
                path,
                "example.org",
                "script"
            ));
            assert!(is_exempt_infrastructure_path_parts(
                "challenges.cloudflare.com",
                path,
                "example.org",
                "script"
            ));
            assert!(!is_exempt_infrastructure_path_parts(
                "doubleclick.net",
                path,
                "example.org",
                "script"
            ));
        }
    }

    #[test]
    fn rsec22_confusable_skeleton_and_hyphen_split_homographs() {
        assert_eq!(confusable_skeleton("υωΒΗΜΝΖѵԝı"), "uwbhmnzvwi");
        assert_eq!(confusable_skeleton("tωιttεr"), "twitter");
        assert_eq!(confusable_skeleton("gιtΗυb"), "github");
        assert_eq!(confusable_skeleton("Βιnαncε"), "binance");
        assert_eq!(confusable_skeleton("αΜαΖοΝ"), "amazon");
        assert_eq!(confusable_skeleton("mıcrosoft"), "microsoft");
        assert_eq!(confusable_skeleton("аррӏе-ѕtоrе"), "apple-store");

        // Pure non-Latin brand+hyphen labels detected via hyphen-split tokens
        assert!(detect_idn_homograph("example.com", "https://аррӏе-123.com/").is_some());
        assert!(detect_idn_homograph("example.com", "https://раураӏ-2026.com/").is_some());
        assert!(detect_idn_homograph("example.com", "https://mıcrosoft-login.com/").is_some());
        assert!(detect_idn_homograph("example.com", "https://tωιttεr-lοgιn.com/").is_some());
        assert!(detect_idn_homograph("example.com", "https://gιtΗυb-lοgιn.com/").is_some());
        assert!(detect_idn_homograph("example.com", "https://Βιnαncε-123.com/").is_some());
        assert!(detect_idn_homograph("example.com", "https://αΜαΖοΝ-123.com/").is_some());
        assert!(detect_idn_homograph("example.com", "https://ѵеrіfу-раураӏ.com/").is_some());
        assert!(detect_idn_homograph("example.com", "https://tԝιttεr.com/").is_some());

        // Legitimate hyphenated IDN with ASCII brand + localized word must NOT false-positive
        assert!(detect_idn_homograph("example.com", "https://turkiye-şubesi.com/").is_none());

        // Cyrillic Supplement (U+0500..=U+052F), Cyrillic Extended, Greek Extended, and confusable Latin/IPA
        assert!(has_mixed_confusable_scripts("ԁiscord")); // U+0501 Cyrillic Supplement
        assert!(has_mixed_confusable_scripts("tԝitter")); // U+051D Cyrillic Supplement
        assert!(has_mixed_confusable_scripts("g\u{A641}ogle")); // Cyrillic Extended-B
        assert!(has_mixed_confusable_scripts("g\u{1F00}ogle")); // Greek Extended
        assert!(has_mixed_confusable_scripts("mıcrosoft")); // U+0131 dotless i
        assert!(has_mixed_confusable_scripts("ɡoogle")); // U+0261 IPA script g
        assert!(has_mixed_confusable_scripts("appⅼe")); // U+217C small roman numeral fifty
        assert!(detect_idn_homograph("example.com", "https://ɡoogle.com/").is_some());
        assert!(detect_idn_homograph("example.com", "https://appⅼe.com/").is_some());
        assert!(detect_idn_homograph("example.com", "https://ԁiscord.com/").is_some());

        // Local SVG file URLs must be rejected
        assert!(!is_safe_local_file_url("file:///C:/Users/demo/diagram.svg"));
        assert!(!is_safe_local_file_url("file:///C:/Users/demo/diagram.SVG"));
    }

    #[test]
    fn schemeless_localhost_defaults_to_http_and_whitelist_does_not_bypass_threat() {
        let mut shield = ShieldEngine::new(crate::ShieldConfig::default());
        assert_eq!(
            shield.sanitize_url_with_count("localhost:8080/app").0,
            "http://localhost:8080/app"
        );
        assert_eq!(
            shield.sanitize_url_with_count("127.0.0.1:3000").0,
            "http://127.0.0.1:3000/"
        );

        assert!(shield.toggle_whitelist("malware-test.aether.invalid"));
        let threat = shield.check_main_frame_threat("https://malware-test.aether.invalid/");
        assert!(threat.is_some());
        assert_eq!(threat.unwrap().kind, "malware");

        // Password-only userinfo phishing URLs (e.g. https://:google.com@evil.xyz) must be flagged
        let pass_only = shield.check_main_frame_threat("https://:google.com@evil.xyz/login");
        assert!(pass_only.is_some());
        assert_eq!(pass_only.unwrap().kind, "phishing");
    }
}
