//! Release URL validation, IPv4-first DNS resolution, GitHub API metadata parsing,
//! and web-redirect fallback logic for the Aether Browser updater.

use super::{MAX_API_RESPONSE_BYTES, RETRY_BACKOFF};
use aether_core::models::{now_millis, AppUpdateState};
use serde_json::Value;
use std::io::Read;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;

pub const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/MuharremDidici/aether-browser/releases/latest";
pub const LATEST_RELEASE_WEB_URL: &str =
    "https://github.com/MuharremDidici/aether-browser/releases/latest";

/// Sort resolved socket addresses so IPv4 targets are attempted before IPv6.
pub fn prefer_ipv4_addrs(mut addrs: Vec<SocketAddr>) -> Vec<SocketAddr> {
    addrs.sort_by_key(|addr| if addr.is_ipv4() { 0u8 } else { 1u8 });
    addrs
}

fn split_netloc(netloc: &str) -> std::io::Result<(&str, u16)> {
    let trimmed = netloc.trim();
    let (host, port_str) = if let Some(rest) = trimmed.strip_prefix('[') {
        let (h, p) = rest.split_once("]:").ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid bracketed IPv6 netloc",
            )
        })?;
        (h, p)
    } else {
        trimmed.rsplit_once(':').ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "netloc missing port")
        })?
    };
    if host.trim().is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "netloc missing host",
        ));
    }
    let port = port_str.parse::<u16>().map_err(|_| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid port in netloc")
    })?;
    Ok((host.trim(), port))
}

/// Resolves `(host, port)` via safe `std::net::ToSocketAddrs` and sorts results so IPv4
/// addresses are attempted before IPv6.
pub fn resolve_host_port_ipv4_first(host: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
    let trimmed = host.trim().trim_start_matches('[').trim_end_matches(']');
    if trimmed.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "empty host",
        ));
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, port)]);
    }

    let addrs: Vec<SocketAddr> = (trimmed, port).to_socket_addrs()?.collect();
    if addrs.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AddrNotAvailable,
            "host resolved to no addresses",
        ));
    }
    Ok(prefer_ipv4_addrs(addrs))
}

/// Resolves `"host:port"` / `"[::1]:port"` using `resolve_host_port_ipv4_first`.
pub fn resolve_netloc_ipv4_first(netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
    let (host, port) = split_netloc(netloc)?;
    resolve_host_port_ipv4_first(host, port)
}

pub(crate) struct Ipv4FirstResolver;

impl ureq::Resolver for Ipv4FirstResolver {
    fn resolve(&self, netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
        resolve_netloc_ipv4_first(netloc)
    }
}

/// Redacts `userinfo@` credentials from URL/proxy strings so secrets never leak into logs or errors.
pub(crate) fn redact_url_userinfo(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(scheme_sep) = rest.find("://") {
        let prefix_end = scheme_sep + 3;
        out.push_str(&rest[..prefix_end]);
        let after_scheme = &rest[prefix_end..];
        let auth_end = after_scheme
            .find(['/', '?', '#', ' ', '\t', '\r', '\n', '\'', '"'])
            .unwrap_or(after_scheme.len());
        let authority = &after_scheme[..auth_end];
        if let Some(at_idx) = authority.rfind('@') {
            out.push_str("***@");
            out.push_str(&authority[at_idx + 1..]);
        } else {
            out.push_str(authority);
        }
        rest = &after_scheme[auth_end..];
    }
    out.push_str(rest);
    out
}

struct FailClosedUpdaterProxyResolver(String);

impl ureq::Resolver for FailClosedUpdaterProxyResolver {
    fn resolve(&self, _netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "Updater proxy configuration failed (fail-closed): {}",
                self.0
            ),
        ))
    }
}

fn redact_proxy_error_message(raw_proxy: &str, err_msg: &str) -> String {
    let redacted_proxy = redact_url_userinfo(raw_proxy);
    let mut sanitized = err_msg.replace(raw_proxy, &redacted_proxy);
    if let Ok(parsed) = url::Url::parse(raw_proxy) {
        if let Some(pw) = parsed.password().filter(|s| !s.is_empty()) {
            sanitized = sanitized.replace(pw, "***");
        }
        let user = parsed.username();
        if !user.is_empty() {
            sanitized = sanitized.replace(user, "***");
        }
    }
    redact_url_userinfo(&sanitized)
}

pub(crate) fn apply_proxy_to_builder(
    mut builder: ureq::AgentBuilder,
    proxy_url: Option<&str>,
) -> ureq::AgentBuilder {
    builder = builder.redirects(0);
    if let Some(raw_proxy) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        let parsed = match url::Url::parse(raw_proxy) {
            Ok(u) => u,
            Err(err) => {
                let reason = redact_proxy_error_message(raw_proxy, &err.to_string());
                return builder.resolver(FailClosedUpdaterProxyResolver(format!(
                    "invalid proxy URL ({reason})"
                )));
            }
        };
        if !matches!(parsed.scheme(), "http" | "https" | "socks5" | "socks5h")
            || parsed.host_str().is_none_or(str::is_empty)
        {
            return builder.resolver(FailClosedUpdaterProxyResolver(format!(
                "unsupported proxy URL '{}'",
                redact_url_userinfo(raw_proxy)
            )));
        }
        return match ureq::Proxy::new(raw_proxy) {
            Ok(proxy) => builder.proxy(proxy),
            Err(err) => {
                let reason = redact_proxy_error_message(raw_proxy, &err.to_string());
                builder.resolver(FailClosedUpdaterProxyResolver(reason))
            }
        };
    }
    builder.resolver(Ipv4FirstResolver)
}

fn apply_updater_proxy_and_tls(builder: ureq::AgentBuilder) -> ureq::AgentBuilder {
    apply_proxy_to_builder(builder, crate::translator::active_proxy_url().as_deref())
}

pub(super) fn build_metadata_agent() -> ureq::Agent {
    apply_updater_proxy_and_tls(
        ureq::AgentBuilder::new()
            .max_idle_connections(0)
            .max_idle_connections_per_host(0)
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(25))
            .timeout(Duration::from_secs(35)),
    )
    .build()
}

fn build_redirect_probe_agent() -> ureq::Agent {
    build_metadata_agent()
}

pub(super) fn build_download_agent() -> ureq::Agent {
    apply_updater_proxy_and_tls(
        ureq::AgentBuilder::new()
            .max_idle_connections(0)
            .max_idle_connections_per_host(0)
            .timeout_connect(Duration::from_secs(12))
            .timeout_read(Duration::from_secs(30))
            .timeout(Duration::from_secs(240)),
    )
    .build()
}

/// Performs a `GET` request with `redirects(0)` and validates every redirect hop against
/// `is_allowed_release_url` before issuing the next request.
#[allow(clippy::result_large_err)]
pub(super) fn get_with_validated_redirects(
    agent: &ureq::Agent,
    initial_url: &str,
    ua: &str,
    accept: Option<&str>,
    close_conn: bool,
) -> Result<ureq::Response, ureq::Error> {
    const MAX_REDIRECTS: usize = 5;
    let mut current_url = url::Url::parse(initial_url.trim())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e.to_string()))?;
    if !is_allowed_release_url(current_url.as_str()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "Blocked untrusted release URL",
        )
        .into());
    }

    for _hop in 0..=MAX_REDIRECTS {
        let mut req = agent.get(current_url.as_str()).set("User-Agent", ua);
        if let Some(acc) = accept {
            req = req.set("Accept", acc);
        }
        if close_conn {
            req = req
                .set("Connection", "close")
                .set("Accept-Encoding", "identity");
        }
        let resp = req.call()?;
        if matches!(resp.status(), 301 | 302 | 303 | 307 | 308) {
            let loc = resp.header("Location").ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "Redirect missing Location header",
                )
            })?;
            let next_url = current_url
                .join(loc)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
            if !is_allowed_release_redirect_url(next_url.as_str()) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!("Blocked untrusted redirect target: {next_url}"),
                )
                .into());
            }
            current_url = next_url;
            continue;
        }
        return Ok(resp);
    }

    Err(std::io::Error::other("Too many redirects while fetching release asset").into())
}

/// Returns `true` only for entry-point GitHub release URLs (`github.com` and `api.github.com`
/// scoped to `MuharremDidici/aether-browser/releases`). GitHub CDN asset hosts are permitted
/// only as redirect targets via [`is_allowed_release_redirect_url`].
pub fn is_allowed_release_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
    {
        return false;
    }
    let Some(host) = parsed
        .host_str()
        .map(|h| h.trim_end_matches('.').to_ascii_lowercase())
    else {
        return false;
    };
    let path_lower = parsed.path().to_ascii_lowercase();
    match host.as_str() {
        "github.com" => path_lower.starts_with("/muharremdidici/aether-browser/releases/"),
        "api.github.com" => {
            path_lower == "/repos/muharremdidici/aether-browser/releases"
                || path_lower.starts_with("/repos/muharremdidici/aether-browser/releases/")
        }
        _ => false,
    }
}

/// Returns `true` for redirect targets reached from a validated GitHub release entry URL,
/// allowing `objects.githubusercontent.com` and `release-assets.githubusercontent.com` in
/// addition to [`is_allowed_release_url`].
pub fn is_allowed_release_redirect_url(raw: &str) -> bool {
    if is_allowed_release_url(raw) {
        return true;
    }
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
    {
        return false;
    }
    let Some(host) = parsed
        .host_str()
        .map(|h| h.trim_end_matches('.').to_ascii_lowercase())
    else {
        return false;
    };
    matches!(
        host.as_str(),
        "objects.githubusercontent.com" | "release-assets.githubusercontent.com"
    )
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?.trim();
    if core.is_empty() {
        return None;
    }
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

pub fn parse_sha256_sums(body: &str, target_filename: &str) -> Option<String> {
    let target_lower = target_filename.trim().to_ascii_lowercase();
    if target_lower.is_empty() {
        return None;
    }
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let hash_raw = parts.next()?.trim();
        let rest_raw = parts.next()?.trim();
        let filename = rest_raw.trim_start_matches('*').trim();
        let base_name = Path::new(filename)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(filename);
        if hash_raw.len() == 64
            && hash_raw.chars().all(|c| c.is_ascii_hexdigit())
            && (filename.eq_ignore_ascii_case(&target_lower)
                || base_name.eq_ignore_ascii_case(&target_lower))
        {
            return Some(hash_raw.to_ascii_lowercase());
        }
    }
    None
}

pub fn parse_github_release_json(
    current_version: &str,
    body: &str,
    now_ms: u64,
) -> Result<AppUpdateState, String> {
    let json: Value =
        serde_json::from_str(body).map_err(|e| format!("Invalid GitHub release JSON: {e}"))?;

    let is_draft = json.get("draft").and_then(|v| v.as_bool()).unwrap_or(false);
    let is_pre = json
        .get("prerelease")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if is_draft || is_pre {
        let mut state = AppUpdateState::idle(current_version);
        state.status = "up-to-date".into();
        state.checked_at = Some(now_ms);
        return Ok(state);
    }

    let tag_name = json
        .get("tag_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Release payload missing tag_name".to_string())?;
    let latest_version = tag_name.trim_start_matches(['v', 'V']).to_string();
    let release_name = json
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let release_notes = json
        .get("body")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let release_url = json
        .get("html_url")
        .and_then(|v| v.as_str())
        .filter(|u| is_allowed_release_url(u))
        .map(String::from);
    let published_at = json
        .get("published_at")
        .and_then(|v| v.as_str())
        .map(String::from);

    let mut chosen_exe: Option<(String, String, Option<u64>)> = None;
    let mut sha256_url: Option<String> = None;

    if let Some(assets) = json.get("assets").and_then(|v| v.as_array()) {
        for asset in assets {
            let name = asset
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let dl = asset
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let size = asset.get("size").and_then(|v| v.as_u64());
            if name.is_empty() || !is_allowed_release_url(dl) {
                continue;
            }
            if name.eq_ignore_ascii_case("SHA256SUMS.txt") {
                sha256_url = Some(dl.to_string());
                continue;
            }
            let lower = name.to_ascii_lowercase();
            let is_installer = lower.contains("setup") || lower.contains("installer");
            if is_installer {
                continue;
            }
            let is_preferred =
                lower.starts_with("aether-browser-") && lower.ends_with("-windows-x64.exe");
            let is_fallback_exe = lower.ends_with(".exe");
            if is_preferred || (chosen_exe.is_none() && is_fallback_exe) {
                chosen_exe = Some((name.to_string(), dl.to_string(), size));
            }
        }
    }

    let newer = is_newer_version(current_version, &latest_version);
    let mut state = AppUpdateState::idle(current_version);
    state.latest_version = Some(latest_version);
    state.release_name = release_name;
    state.release_notes = release_notes;
    state.release_url = release_url;
    state.published_at = published_at;
    state.checked_at = Some(now_ms);

    if let Some((asset_name, download_url, asset_size)) = chosen_exe {
        state.asset_name = Some(asset_name);
        state.download_url = Some(download_url);
        state.asset_size = asset_size;
        state.total_bytes = asset_size.unwrap_or(0);
    }
    state.sha256_url = sha256_url;

    if newer && state.download_url.is_some() {
        state.status = "available".into();
    } else {
        state.status = "up-to-date".into();
    }
    Ok(state)
}

/// Extract a release tag (e.g. `v2.2.5`) from a GitHub `/releases/latest` redirect `Location`.
pub fn parse_latest_tag_from_redirect_location(location: &str) -> Option<String> {
    let trimmed = location.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = if let Ok(url) = url::Url::parse(trimmed) {
        if !is_allowed_release_url(trimmed) {
            return None;
        }
        url.path().to_string()
    } else if trimmed.starts_with('/') {
        trimmed.split(['?', '#']).next().unwrap_or("").to_string()
    } else {
        return None;
    };

    let (_, tag_part) = path.split_once("/releases/tag/")?;
    let tag = tag_part.trim_matches('/');
    if tag.is_empty() || tag.contains('/') || parse_semver(tag).is_none() {
        return None;
    }
    Some(tag.to_string())
}

/// Build an `AppUpdateState` from a verified GitHub release tag when API metadata is unavailable.
pub fn build_web_fallback_state(
    current_version: &str,
    tag_name: &str,
    now_ms: u64,
) -> Result<AppUpdateState, String> {
    let tag = tag_name.trim().trim_matches('/');
    if tag.is_empty()
        || tag.contains('/')
        || tag.contains('?')
        || tag.contains('#')
        || tag.chars().any(char::is_whitespace)
        || parse_semver(tag).is_none()
    {
        return Err(format!("Invalid release tag in redirect: {tag_name}"));
    }

    let latest_version = tag.trim_start_matches(['v', 'V']).to_string();
    let release_url =
        format!("https://github.com/MuharremDidici/aether-browser/releases/tag/{tag}");
    let asset_name = format!("aether-browser-{tag}-windows-x64.exe");
    let download_url = format!(
        "https://github.com/MuharremDidici/aether-browser/releases/download/{tag}/{asset_name}"
    );
    let sha256_url = format!(
        "https://github.com/MuharremDidici/aether-browser/releases/download/{tag}/SHA256SUMS.txt"
    );

    if !is_allowed_release_url(&release_url)
        || !is_allowed_release_url(&download_url)
        || !is_allowed_release_url(&sha256_url)
    {
        return Err("Constructed fallback release URL failed allowlist validation".into());
    }

    let newer = is_newer_version(current_version, &latest_version);
    let mut state = AppUpdateState::idle(current_version);
    state.latest_version = Some(latest_version);
    state.release_name = Some(format!("Aether Browser {tag}"));
    state.release_url = Some(release_url);
    state.checked_at = Some(now_ms);
    state.asset_name = Some(asset_name);
    state.download_url = Some(download_url);
    state.sha256_url = Some(sha256_url);
    state.status = if newer {
        "available".into()
    } else {
        "up-to-date".into()
    };
    Ok(state)
}

fn check_for_updates_via_web_redirect(
    current_version: &str,
    ua: &str,
    now_ms: u64,
) -> Result<AppUpdateState, String> {
    let resp = build_redirect_probe_agent()
        .get(LATEST_RELEASE_WEB_URL)
        .set("User-Agent", ua)
        .set("Connection", "close")
        .set("Accept-Encoding", "identity")
        .call()
        .map_err(|e| {
            format!(
                "Web release fallback failed: {}",
                redact_url_userinfo(&e.to_string())
            )
        })?;

    let location = resp.header("Location").ok_or_else(|| {
        format!(
            "Web release fallback returned HTTP {} without Location header",
            resp.status()
        )
    })?;
    let tag = parse_latest_tag_from_redirect_location(location).ok_or_else(|| {
        format!("Web release fallback returned unexpected redirect Location: {location}")
    })?;
    build_web_fallback_state(current_version, &tag, now_ms)
}

pub fn check_for_updates(current_version: &str) -> AppUpdateState {
    let now = now_millis();
    let ua = format!("AetherBrowser/{current_version}");
    let mut last_api_error: Option<String> = None;
    let mut should_fallback = false;

    for attempt in 0..2 {
        if attempt > 0 {
            std::thread::sleep(RETRY_BACKOFF);
        }
        let agent = build_metadata_agent();
        let resp = get_with_validated_redirects(
            &agent,
            LATEST_RELEASE_API,
            &ua,
            Some("application/vnd.github+json"),
            true,
        );

        match resp {
            Ok(response) => {
                let mut body = String::new();
                if let Err(e) = response
                    .into_reader()
                    .take(MAX_API_RESPONSE_BYTES)
                    .read_to_string(&mut body)
                {
                    last_api_error = Some(format!("Failed to read update metadata: {e}"));
                    should_fallback = true;
                    continue;
                }
                return match parse_github_release_json(current_version, &body, now) {
                    Ok(state) => state,
                    Err(e) => {
                        let mut err = AppUpdateState::idle(current_version);
                        err.status = "error".into();
                        err.checked_at = Some(now);
                        err.error = Some(e);
                        err
                    }
                };
            }
            Err(ureq::Error::Status(code, _)) => {
                last_api_error = Some(format!("GitHub Releases API returned HTTP {code}"));
                should_fallback = code == 403 || code == 429 || code >= 500;
                break;
            }
            Err(e) => {
                last_api_error = Some(format!(
                    "Update check failed: {}",
                    redact_url_userinfo(&e.to_string())
                ));
                should_fallback = true;
            }
        }
    }

    if should_fallback {
        match check_for_updates_via_web_redirect(current_version, &ua, now) {
            Ok(state) => return state,
            Err(fallback_err) => {
                let mut err = AppUpdateState::idle(current_version);
                err.status = "error".into();
                err.checked_at = Some(now);
                err.error = Some(match last_api_error {
                    Some(api_err) => format!("{api_err}; {fallback_err}"),
                    None => fallback_err,
                });
                return err;
            }
        }
    }

    let mut err = AppUpdateState::idle(current_version);
    err.status = "error".into();
    err.checked_at = Some(now);
    err.error = last_api_error.or_else(|| Some("Update check failed".into()));
    err
}
