//! Native GitHub Releases version checker, SHA-256 verified binary downloader,
//! and atomic Windows self-updater for Aether Browser.

use aether_core::models::{now_millis, AppUpdateState};
use aether_core::storage::StorageManager;
use base64::Engine as _;
use ed25519_dalek::{Signature, VerifyingKey};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/MuharremDidici/aether-browser/releases/latest";
pub const LATEST_RELEASE_WEB_URL: &str =
    "https://github.com/MuharremDidici/aether-browser/releases/latest";
pub const MAX_UPDATE_BYTES: u64 = 150 * 1024 * 1024;
const MAX_API_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_SHA_FILE_BYTES: u64 = 128 * 1024;
const RETRY_BACKOFF: Duration = Duration::from_millis(400);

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

fn apply_updater_proxy_and_tls(mut builder: ureq::AgentBuilder) -> ureq::AgentBuilder {
    builder = builder.redirects(0);
    if let Some(raw_proxy) = crate::translator::active_proxy_url() {
        if let Ok(proxy) = ureq::Proxy::new(&raw_proxy) {
            return builder.proxy(proxy);
        }
    }
    builder.resolver(Ipv4FirstResolver)
}

fn build_metadata_agent() -> ureq::Agent {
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

fn build_download_agent() -> ureq::Agent {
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
fn get_with_validated_redirects(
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
            if !is_allowed_release_url(next_url.as_str()) {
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
        "objects.githubusercontent.com" | "release-assets.githubusercontent.com" => true,
        _ => false,
    }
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
        .map_err(|e| format!("Web release fallback failed: {e}"))?;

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
                last_api_error = Some(format!("Update check failed: {e}"));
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

fn verify_open_staged_binary(
    file: &mut File,
    expected_sha256: Option<&str>,
) -> Result<bool, String> {
    let mut magic = [0u8; 2];
    file.read_exact(&mut magic)
        .map_err(|_| "Downloaded update is not a valid Windows executable".to_string())?;
    if &magic != b"MZ" {
        return Err("Downloaded update failed Windows PE header verification".into());
    }

    let Some(expected) = expected_sha256.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(false);
    };

    let mut hasher = Sha256::new();
    hasher.update(magic);
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Failed hashing update binary: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual = format!("{:x}", hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(format!(
            "SHA-256 verification failed (expected {expected}, got {actual})"
        ));
    }
    Ok(true)
}

pub(crate) fn normalize_cert_thumbprint(raw: &str) -> Option<String> {
    let hex: String = raw
        .trim()
        .chars()
        .filter(|&c| c != ':' && !c.is_ascii_whitespace())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex)
    } else {
        None
    }
}

pub(crate) fn compare_signer_thumbprints(staged_hex: &str, expected_hex: &str) -> bool {
    let (Some(a), Some(b)) = (
        normalize_cert_thumbprint(staged_hex),
        normalize_cert_thumbprint(expected_hex),
    ) else {
        return false;
    };
    aether_core::sync::constant_time_eq(a.as_bytes(), b.as_bytes())
}

#[cfg(target_os = "windows")]
pub fn verify_authenticode_signature_and_thumbprint(path: &Path) -> Result<String, String> {
    use crate::limiter::to_wide_os;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    const WTD_UI_NONE: u32 = 2;
    const WTD_REVOKE_WHOLECHAIN: u32 = 1;
    const WTD_CHOICE_FILE: u32 = 1;
    const WTD_STATEACTION_VERIFY: u32 = 1;
    const WTD_STATEACTION_CLOSE: u32 = 2;
    const CERT_SHA256_HASH_PROP_ID: u32 = 107;
    const INVALID_HANDLE_VALUE: *mut c_void = (-1isize) as *mut c_void;

    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    struct WinTrustFileInfo {
        cb_struct: u32,
        pcwsz_file_path: *const u16,
        h_file: *mut c_void,
        pg_known_subject: *const Guid,
    }

    #[repr(C)]
    struct WinTrustData {
        cb_struct: u32,
        p_policy_callback_data: *mut c_void,
        p_sip_client_data: *mut c_void,
        dw_ui_choice: u32,
        fdw_revocation_checks: u32,
        dw_union_choice: u32,
        p_file: *mut WinTrustFileInfo,
        dw_state_action: u32,
        h_wvt_state_data: *mut c_void,
        pwsz_url_reference: *mut u16,
        dw_prov_flags: u32,
        dw_ui_context: u32,
        p_signature_settings: *mut c_void,
    }

    #[repr(C)]
    struct CryptProviderCert {
        cb_struct: u32,
        p_cert: *const c_void,
    }

    #[link(name = "wintrust")]
    extern "system" {
        fn WinVerifyTrust(
            hwnd: *mut c_void,
            pg_action_id: *mut Guid,
            p_wvt_data: *mut WinTrustData,
        ) -> i32;
        fn WTHelperProvDataFromStateData(h_state_data: *mut c_void) -> *mut c_void;
        fn WTHelperGetProvSignerFromChain(
            p_prov_data: *mut c_void,
            idx_signer: u32,
            f_counter_signer: i32,
            idx_counter_signer: u32,
        ) -> *mut c_void;
        fn WTHelperGetProvCertFromChain(
            p_sgnr: *mut c_void,
            idx_cert: u32,
        ) -> *const CryptProviderCert;
    }

    #[link(name = "crypt32")]
    extern "system" {
        fn CertGetCertificateContextProperty(
            p_cert_context: *const c_void,
            dw_prop_id: u32,
            pv_data: *mut c_void,
            pcb_data: *mut u32,
        ) -> i32;
    }

    struct WinTrustStateGuard {
        action_guid: Guid,
        trust_data: WinTrustData,
    }

    impl Drop for WinTrustStateGuard {
        fn drop(&mut self) {
            self.trust_data.dw_state_action = WTD_STATEACTION_CLOSE;
            // SAFETY: Closes the WinTrust state handle created by `WTD_STATEACTION_VERIFY`.
            unsafe {
                let _ = WinVerifyTrust(
                    INVALID_HANDLE_VALUE,
                    &mut self.action_guid,
                    &mut self.trust_data,
                );
            }
        }
    }

    // WINTRUST_ACTION_GENERIC_VERIFY_V2 {00AAC56B-CD44-11d0-8CC2-00C04FC295EE}
    let action_guid = Guid {
        data1: 0x00AA_C56B,
        data2: 0xCD44,
        data3: 0x11D0,
        data4: [0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE],
    };

    let wide_path = to_wide_os(path.as_os_str());
    let mut file_info = WinTrustFileInfo {
        cb_struct: std::mem::size_of::<WinTrustFileInfo>() as u32,
        pcwsz_file_path: wide_path.as_ptr(),
        h_file: null_mut(),
        pg_known_subject: null(),
    };
    let trust_data = WinTrustData {
        cb_struct: std::mem::size_of::<WinTrustData>() as u32,
        p_policy_callback_data: null_mut(),
        p_sip_client_data: null_mut(),
        dw_ui_choice: WTD_UI_NONE,
        fdw_revocation_checks: WTD_REVOKE_WHOLECHAIN,
        dw_union_choice: WTD_CHOICE_FILE,
        p_file: &mut file_info,
        dw_state_action: WTD_STATEACTION_VERIFY,
        h_wvt_state_data: null_mut(),
        pwsz_url_reference: null_mut(),
        dw_prov_flags: 0,
        dw_ui_context: 0,
        p_signature_settings: null_mut(),
    };

    let mut guard = WinTrustStateGuard {
        action_guid,
        trust_data,
    };

    // SAFETY: `action_guid`, `trust_data`, `file_info`, and `wide_path` remain live for the
    // synchronous `WinVerifyTrust` call and subsequent state-data helper queries before `guard` drops.
    unsafe {
        let status = WinVerifyTrust(
            INVALID_HANDLE_VALUE,
            &mut guard.action_guid,
            &mut guard.trust_data,
        );
        if status != 0 {
            return Err(format!(
                "Authenticode signature verification failed (WinVerifyTrust 0x{:08X})",
                status as u32
            ));
        }
        let prov_data = WTHelperProvDataFromStateData(guard.trust_data.h_wvt_state_data);
        if prov_data.is_null() {
            return Err("Authenticode signer chain state data is missing".into());
        }
        let signer = WTHelperGetProvSignerFromChain(prov_data, 0, 0, 0);
        if signer.is_null() {
            return Err("Authenticode primary signer info is missing".into());
        }
        let prov_cert = WTHelperGetProvCertFromChain(signer, 0);
        if prov_cert.is_null() || (*prov_cert).p_cert.is_null() {
            return Err("Authenticode leaf signer certificate is missing".into());
        }
        let mut hash = [0u8; 32];
        let mut hash_len = hash.len() as u32;
        let ok = CertGetCertificateContextProperty(
            (*prov_cert).p_cert,
            CERT_SHA256_HASH_PROP_ID,
            hash.as_mut_ptr().cast(),
            &mut hash_len,
        );
        if ok == 0 || hash_len != 32 {
            return Err("Failed extracting SHA-256 thumbprint from Authenticode signer cert".into());
        }
        Ok(hash.iter().map(|b| format!("{b:02x}")).collect())
    }
}

#[cfg(target_os = "windows")]
pub fn verify_authenticode_signature(path: &Path) -> Result<(), String> {
    verify_authenticode_signature_and_thumbprint(path).map(|_| ())
}

#[cfg(target_os = "windows")]
pub fn verify_authenticode_matching_signer(
    staged: &Path,
    reference_exe: &Path,
) -> Result<(), String> {
    let staged_fp = verify_authenticode_signature_and_thumbprint(staged)?;
    if let Some(pinned_raw) = option_env!("AETHER_RELEASE_CERT_THUMBPRINT") {
        let trimmed = pinned_raw.trim();
        if !trimmed.is_empty() && !compare_signer_thumbprints(&staged_fp, trimmed) {
            return Err(
                "Staged update signer certificate does not match pinned release thumbprint".into(),
            );
        }
    }
    let ref_fp = verify_authenticode_signature_and_thumbprint(reference_exe)?;
    if !compare_signer_thumbprints(&staged_fp, &ref_fp) {
        return Err(
            "Staged update Authenticode signer certificate does not match current executable"
                .into(),
        );
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn verify_authenticode_signature(_path: &Path) -> Result<(), String> {
    Err("Authenticode verification is only supported on Windows".into())
}

#[cfg(not(target_os = "windows"))]
pub fn verify_authenticode_matching_signer(
    _staged: &Path,
    _reference_exe: &Path,
) -> Result<(), String> {
    Err("Authenticode verification is only supported on Windows".into())
}

pub fn verify_staged_binary(path: &Path, expected_sha256: Option<&str>) -> Result<bool, String> {
    let mut file = File::open(path).map_err(|e| format!("Failed to open downloaded file: {e}"))?;
    verify_open_staged_binary(&mut file, expected_sha256)
}

/// Optional 32-byte Ed25519 release signing public key for `SHA256SUMS.txt.sig`.
/// When all zeros and `AETHER_RELEASE_ED25519_PUBKEY` is unset at compile time,
/// detached signature verification is unconfigured (skipped) while `SHA256SUMS.txt`
/// checksum verification remains enforced in strict mode.
pub const RELEASE_SIGNING_ED25519_PUBLIC_KEY: [u8; 32] = [0u8; 32];

/// Parses a 64-character hex string into a 32-byte Ed25519 public key.
pub fn parse_ed25519_public_key_hex(raw: &str) -> Option<[u8; 32]> {
    let trimmed = raw.trim();
    if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 32];
    for (idx, slot) in out.iter_mut().enumerate() {
        let pair = &trimmed[idx * 2..idx * 2 + 2];
        *slot = u8::from_str_radix(pair, 16).ok()?;
    }
    Some(out)
}

/// Returns the active Ed25519 release verification key, preferring the compile-time
/// `AETHER_RELEASE_ED25519_PUBKEY` hex string (set by CI when `AETHER_RELEASE_ED25519_SEED`
/// is configured) over `RELEASE_SIGNING_ED25519_PUBLIC_KEY`.
pub fn active_release_signing_public_key() -> [u8; 32] {
    if let Some(hex_key) = option_env!("AETHER_RELEASE_ED25519_PUBKEY") {
        if let Some(parsed) = parse_ed25519_public_key_hex(hex_key) {
            if has_configured_release_signing_key(&parsed) {
                return parsed;
            }
        }
    }
    RELEASE_SIGNING_ED25519_PUBLIC_KEY
}

/// Returns `true` when a non-zero release signing public key is configured.
pub fn has_configured_release_signing_key(public_key: &[u8; 32]) -> bool {
    public_key.iter().any(|&b| b != 0)
}

/// Returns `true` when release Ed25519 signature verification is mandatory for this build
/// (`require-release-signing` Cargo feature or `AETHER_REQUIRE_RELEASE_SIGNING=1` at compile time).
pub const fn is_release_signing_required() -> bool {
    cfg!(feature = "require-release-signing")
        || matches!(option_env!("AETHER_REQUIRE_RELEASE_SIGNING"), Some(v) if {
            let b = v.as_bytes();
            b.len() == 1 && b[0] == b'1'
        })
}

/// Returns `true` only when `strict_signature` is enabled AND the currently running
/// host executable carries a valid Authenticode signature (preventing `WinVerifyTrust`
/// `0x800B0100` from blocking unsigned community updates while preserving downgrade
/// protection for signed builds).
pub fn should_require_authenticode(strict_signature: bool, current_exe_signed: bool) -> bool {
    strict_signature && current_exe_signed
}

/// Checks whether the currently running executable passes Authenticode verification.
pub fn is_current_exe_authenticode_signed() -> bool {
    #[cfg(target_os = "windows")]
    {
        std::env::current_exe()
            .ok()
            .is_some_and(|exe| verify_authenticode_signature(&exe).is_ok())
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Hook interface for verifying detached `SHA256SUMS.txt.sig` signatures.
pub trait ReleaseSignatureVerifier {
    fn verify(&self, message: &[u8], sig_bytes: &[u8], public_key: &[u8; 32])
        -> Result<(), String>;
}

/// Default Ed25519 / minisign detached signature verifier (`ed25519-dalek` strict mode).
pub struct Ed25519ReleaseVerifier;

impl ReleaseSignatureVerifier for Ed25519ReleaseVerifier {
    fn verify(
        &self,
        message: &[u8],
        sig_bytes: &[u8],
        public_key: &[u8; 32],
    ) -> Result<(), String> {
        verify_sha256_sums_detached_sig(message, sig_bytes, public_key)
    }
}

/// Derives the detached `.sig` URL for a trusted `SHA256SUMS.txt` release URL.
pub fn derive_sha256_sig_url(sha256_url: &str) -> Option<String> {
    let trimmed = sha256_url.trim();
    if trimmed.is_empty() || !is_allowed_release_url(trimmed) {
        return None;
    }
    let sig_url = format!("{trimmed}.sig");
    is_allowed_release_url(&sig_url).then_some(sig_url)
}

/// Parses a detached `SHA256SUMS.txt.sig` payload into a 64-byte Ed25519 signature.
/// Supports raw 64-byte signatures, base64-encoded 64-byte signatures, 128-char hex,
/// and minisign pure-Ed25519 (`Ed`) detached signature files.
pub fn parse_detached_ed25519_signature(sig_bytes: &[u8]) -> Result<[u8; 64], String> {
    if sig_bytes.len() == 64 {
        let mut sig = [0u8; 64];
        sig.copy_from_slice(sig_bytes);
        return Ok(sig);
    }

    let text = std::str::from_utf8(sig_bytes)
        .map_err(|_| "Detached signature is neither 64 raw bytes nor valid UTF-8".to_string())?
        .trim();
    if text.is_empty() {
        return Err("Detached signature file is empty".into());
    }

    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() >= 2 && lines[0].starts_with("untrusted comment:") {
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(lines[1])
            .map_err(|e| format!("Invalid minisign base64 signature payload: {e}"))?;
        if decoded.len() != 74 {
            return Err(format!(
                "Unexpected minisign binary signature length: {}",
                decoded.len()
            ));
        }
        if &decoded[0..2] != b"Ed" {
            return Err(
                "Unsupported minisign signature algorithm (expected pure Ed25519 'Ed')".into(),
            );
        }
        let mut sig = [0u8; 64];
        sig.copy_from_slice(&decoded[10..74]);
        return Ok(sig);
    }

    if text.len() == 128 && text.chars().all(|c| c.is_ascii_hexdigit()) {
        let mut sig = [0u8; 64];
        for (i, slot) in sig.iter_mut().enumerate() {
            let byte_hex = &text[i * 2..i * 2 + 2];
            *slot = u8::from_str_radix(byte_hex, 16)
                .map_err(|_| "Invalid hex character in detached signature".to_string())?;
        }
        return Ok(sig);
    }

    let decoded = base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|_| "Unsupported detached signature encoding".to_string())?;
    if decoded.len() == 64 {
        let mut sig = [0u8; 64];
        sig.copy_from_slice(&decoded);
        return Ok(sig);
    }
    if decoded.len() == 74 && &decoded[0..2] == b"Ed" {
        let mut sig = [0u8; 64];
        sig.copy_from_slice(&decoded[10..74]);
        return Ok(sig);
    }
    Err("Detached signature payload has invalid length".into())
}

/// Verifies a detached `SHA256SUMS.txt.sig` payload against `sums_bytes` when `public_key`
/// is non-zero; returns `Ok(())` as a no-op when `public_key` is all zeros.
/// Uses `ed25519_dalek::VerifyingKey::verify_strict` to reject malleable and small-order signatures.
pub fn verify_sha256_sums_detached_sig(
    sums_bytes: &[u8],
    sig_bytes: &[u8],
    public_key: &[u8; 32],
) -> Result<(), String> {
    if !has_configured_release_signing_key(public_key) {
        return Ok(());
    }
    let sig_arr = parse_detached_ed25519_signature(sig_bytes)?;
    let verifying_key = VerifyingKey::from_bytes(public_key)
        .map_err(|e| format!("Invalid Ed25519 release public key: {e}"))?;
    let signature = Signature::from_bytes(&sig_arr);
    verifying_key
        .verify_strict(sums_bytes, &signature)
        .map_err(|_| "Release SHA256SUMS.txt.sig Ed25519 signature verification failed".to_string())
}

/// Fetches and verifies `SHA256SUMS.txt.sig` via `verifier`, failing closed when
/// `require_signing` is `true` and `public_key` is unconfigured (all zeros) or `.sig` is missing.
pub fn verify_sha256_sums_signature_with_policy<F>(
    sha256_url: &str,
    sums_bytes: &[u8],
    public_key: &[u8; 32],
    require_signing: bool,
    verifier: &dyn ReleaseSignatureVerifier,
    fetch_sig_fn: F,
) -> Result<(), String>
where
    F: FnOnce(&str) -> Result<Vec<u8>, String>,
{
    if !has_configured_release_signing_key(public_key) {
        if require_signing {
            return Err(
                "Release signing is required for this build, but no Ed25519 public key is configured"
                    .into(),
            );
        }
        return Ok(());
    }
    let sig_url = derive_sha256_sig_url(sha256_url)
        .ok_or_else(|| "Blocked or invalid SHA256SUMS.txt.sig URL".to_string())?;
    let sig_bytes = fetch_sig_fn(&sig_url)?;
    verifier.verify(sums_bytes, &sig_bytes, public_key)
}

/// Fetches and verifies optional `SHA256SUMS.txt.sig` via `verifier` when `public_key` is
/// configured (non-zero). Skips signature fetch entirely when `public_key` is all zeros.
#[cfg(test)]
pub fn verify_optional_sha256_sums_signature_with<F>(
    sha256_url: &str,
    sums_bytes: &[u8],
    public_key: &[u8; 32],
    verifier: &dyn ReleaseSignatureVerifier,
    fetch_sig_fn: F,
) -> Result<(), String>
where
    F: FnOnce(&str) -> Result<Vec<u8>, String>,
{
    verify_sha256_sums_signature_with_policy(
        sha256_url,
        sums_bytes,
        public_key,
        false,
        verifier,
        fetch_sig_fn,
    )
}

fn fetch_detached_sha256_sig(sig_url: &str, ua: &str) -> Result<Vec<u8>, String> {
    if !is_allowed_release_url(sig_url) {
        return Err("Blocked untrusted SHA256SUMS.txt.sig URL".into());
    }
    let agent = build_metadata_agent();
    let resp = get_with_validated_redirects(&agent, sig_url, ua, None, true)
        .map_err(|e| format!("Failed downloading SHA256SUMS.txt.sig: {e}"))?;
    let mut sig_bytes = Vec::new();
    resp.into_reader()
        .take(16 * 1024)
        .read_to_end(&mut sig_bytes)
        .map_err(|e| format!("Failed reading SHA256SUMS.txt.sig: {e}"))?;
    Ok(sig_bytes)
}

fn sums_sidecar_paths(staged_exe: &Path) -> (PathBuf, PathBuf) {
    let base = staged_exe.to_string_lossy();
    (
        PathBuf::from(format!("{base}.SHA256SUMS.txt")),
        PathBuf::from(format!("{base}.SHA256SUMS.txt.sig")),
    )
}

fn sums_manifest_contains_hash(sums_text: &str, expected_sha256: &str) -> bool {
    let target = expected_sha256.trim().to_ascii_lowercase();
    if target.len() != 64 || !target.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    sums_text.lines().any(|line| {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            return false;
        }
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let Some(hash) = parts.next() else {
            return false;
        };
        hash.eq_ignore_ascii_case(&target)
    })
}

pub(crate) fn verify_signed_sums_sidecar(
    sums_bytes: &[u8],
    sig_bytes: &[u8],
    expected_sha256: &str,
    public_key: &[u8; 32],
    require_signing: bool,
) -> Result<(), String> {
    if !has_configured_release_signing_key(public_key) {
        if require_signing {
            return Err(
                "Release signing is required for this build, but no Ed25519 public key is configured"
                    .into(),
            );
        }
        return Ok(());
    }
    verify_sha256_sums_detached_sig(sums_bytes, sig_bytes, public_key)?;
    let text = std::str::from_utf8(sums_bytes)
        .map_err(|_| "SHA256SUMS.txt sidecar is not valid UTF-8".to_string())?;
    if !sums_manifest_contains_hash(text, expected_sha256) {
        return Err("Signed SHA256SUMS.txt does not authorize the staged binary SHA-256".into());
    }
    Ok(())
}

struct FetchedSha256Sums {
    expected_sha: String,
    sums_bytes: Vec<u8>,
    sig_bytes: Option<Vec<u8>>,
}

fn fetch_expected_sha256_with_sidecar(
    sha256_url: &str,
    asset_name: &str,
    ua: &str,
) -> Result<FetchedSha256Sums, String> {
    if !is_allowed_release_url(sha256_url) {
        return Err("Blocked untrusted SHA256SUMS URL".into());
    }
    let mut last_err = String::new();
    for attempt in 0..2 {
        if attempt > 0 {
            std::thread::sleep(RETRY_BACKOFF);
        }
        let agent = build_metadata_agent();
        let resp = get_with_validated_redirects(&agent, sha256_url, ua, None, true);
        match resp {
            Ok(response) => {
                let mut body = String::new();
                match response
                    .into_reader()
                    .take(MAX_SHA_FILE_BYTES)
                    .read_to_string(&mut body)
                {
                    Ok(_) => {
                        let signing_pubkey = active_release_signing_public_key();
                        let mut captured_sig: Option<Vec<u8>> = None;
                        verify_sha256_sums_signature_with_policy(
                            sha256_url,
                            body.as_bytes(),
                            &signing_pubkey,
                            is_release_signing_required(),
                            &Ed25519ReleaseVerifier,
                            |sig_url| {
                                let sig = fetch_detached_sha256_sig(sig_url, ua)?;
                                captured_sig = Some(sig.clone());
                                Ok(sig)
                            },
                        )?;
                        let expected_sha = parse_sha256_sums(&body, asset_name).ok_or_else(|| {
                            format!("SHA256SUMS.txt does not contain checksum for {asset_name}")
                        })?;
                        return Ok(FetchedSha256Sums {
                            expected_sha,
                            sums_bytes: body.into_bytes(),
                            sig_bytes: captured_sig,
                        });
                    }
                    Err(e) => {
                        last_err = format!("Failed reading SHA256SUMS.txt: {e}");
                    }
                }
            }
            Err(ureq::Error::Status(code, _)) => {
                return Err(format!("Failed downloading SHA256SUMS.txt: HTTP {code}"));
            }
            Err(e) => {
                last_err = format!("Failed downloading SHA256SUMS.txt: {e}");
            }
        }
    }
    Err(last_err)
}

pub fn resolve_expected_sha256_with<F>(
    sha256_url: Option<&str>,
    asset_name: &str,
    strict_signature: bool,
    fetch_fn: F,
) -> Result<Option<String>, String>
where
    F: FnOnce(&str, &str) -> Result<String, String>,
{
    let cleaned_url = sha256_url.map(str::trim).filter(|s| !s.is_empty());
    match (cleaned_url, strict_signature) {
        (None, true) => Err(
            "Strict signature verification is enabled, but this release does not provide SHA256SUMS.txt"
                .into(),
        ),
        (None, false) => Ok(None),
        (Some(url), true) => fetch_fn(url, asset_name)
            .map(Some)
            .map_err(|e| format!("Strict signature verification failed: {e}")),
        (Some(url), false) => fetch_fn(url, asset_name)
            .map(Some)
            .map_err(|e| format!("Failed fetching/parsing SHA256SUMS.txt: {e}")),
    }
}

pub fn updates_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("updates")
}

pub fn download_and_verify_update<F: FnMut(u64, u64, u8)>(
    state: &AppUpdateState,
    strict_signature: bool,
    data_dir: &Path,
    mut on_progress: F,
) -> Result<AppUpdateState, String> {
    let download_url = state
        .download_url
        .as_deref()
        .filter(|u| is_allowed_release_url(u))
        .ok_or_else(|| "No trusted update download URL available".to_string())?;

    let asset_name = state
        .asset_name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("aether-browser-windows-x64.exe");
    let latest_ver = state
        .latest_version
        .as_deref()
        .map(|v| {
            v.chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-' || *c == '_')
                .collect::<String>()
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "latest".into());

    let signing_required = is_release_signing_required();
    if signing_required && !has_configured_release_signing_key(&active_release_signing_public_key())
    {
        return Err(
            "Release signing is required for this build, but no Ed25519 public key is configured"
                .into(),
        );
    }
    let strict_signature = strict_signature || signing_required;

    let ua = format!("AetherBrowser/{}", state.current_version);
    let mut fetched_sidecar: Option<(Vec<u8>, Option<Vec<u8>>)> = None;
    let expected_sha = resolve_expected_sha256_with(
        state.sha256_url.as_deref(),
        asset_name,
        strict_signature,
        |url, name| {
            let fetched = fetch_expected_sha256_with_sidecar(url, name, &ua)?;
            fetched_sidecar = Some((fetched.sums_bytes, fetched.sig_bytes));
            Ok(fetched.expected_sha)
        },
    )?;

    let dir = updates_dir(data_dir);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed creating updates directory: {e}"))?;

    let part_path = dir.join(format!("aether-browser-{latest_ver}.exe.part"));
    let final_path = dir.join(format!("aether-browser-{latest_ver}.exe"));
    let _ = fs::remove_file(&part_path);

    let dl_agent = build_download_agent();
    let response = get_with_validated_redirects(&dl_agent, download_url, &ua, None, false)
        .map_err(|e| format!("Failed downloading update binary: {e}"))?;

    let header_len = response
        .header("Content-Length")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let total_bytes = if header_len > 0 {
        header_len
    } else {
        state.asset_size.unwrap_or(0)
    };
    if total_bytes > MAX_UPDATE_BYTES {
        return Err("Update binary exceeds maximum allowed size (150 MB)".into());
    }

    let write_res = (|| -> Result<u64, String> {
        let mut out = File::create(&part_path)
            .map_err(|e| format!("Failed creating staged update file: {e}"))?;
        let mut reader = response.into_reader().take(MAX_UPDATE_BYTES + 1);
        let mut buf = [0u8; 64 * 1024];
        let mut downloaded: u64 = 0;
        let mut last_emit = Instant::now();
        let mut last_pct: u8 = 0;

        loop {
            let n = reader
                .read(&mut buf)
                .map_err(|e| format!("Network read error while downloading update: {e}"))?;
            if n == 0 {
                break;
            }
            downloaded = downloaded.saturating_add(n as u64);
            if downloaded > MAX_UPDATE_BYTES {
                return Err("Update download exceeded maximum size limit (150 MB)".into());
            }
            out.write_all(&buf[..n])
                .map_err(|e| format!("Disk write error while saving update: {e}"))?;

            let pct = downloaded
                .saturating_mul(100)
                .checked_div(total_bytes)
                .map(|v| v.min(99) as u8)
                .unwrap_or(0);
            if last_emit.elapsed() >= Duration::from_millis(200)
                || pct >= last_pct.saturating_add(2)
            {
                on_progress(downloaded, total_bytes, pct);
                last_emit = Instant::now();
                last_pct = pct;
            }
        }
        out.flush()
            .map_err(|e| format!("Failed flushing staged update: {e}"))?;
        Ok(downloaded)
    })();

    let downloaded = match write_res {
        Ok(n) => n,
        Err(e) => {
            let _ = fs::remove_file(&part_path);
            return Err(e);
        }
    };

    let verified = match verify_staged_binary(&part_path, expected_sha.as_deref()) {
        Ok(v) => v,
        Err(e) => {
            let _ = fs::remove_file(&part_path);
            return Err(e);
        }
    };
    if strict_signature {
        if !verified {
            let _ = fs::remove_file(&part_path);
            return Err(
                "Strict signature verification requires a verified SHA-256 checksum".into(),
            );
        }
        if should_require_authenticode(strict_signature, is_current_exe_authenticode_signed()) {
            if let Err(e) = verify_authenticode_signature(&part_path) {
                let _ = fs::remove_file(&part_path);
                return Err(e);
            }
        }
    }

    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&part_path, &final_path)
        .map_err(|e| format!("Failed finalizing staged update binary: {e}"))?;
    if let Some((sums_bytes, sig_bytes_opt)) = fetched_sidecar {
        let (sums_path, sig_path) = sums_sidecar_paths(&final_path);
        let _ = fs::write(&sums_path, &sums_bytes);
        if let Some(sig_bytes) = sig_bytes_opt {
            let _ = fs::write(&sig_path, &sig_bytes);
        } else {
            let _ = fs::remove_file(&sig_path);
        }
    }

    let actual_sha = match expected_sha
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(expected) => expected.to_ascii_lowercase(),
        None if strict_signature => {
            let _ = fs::remove_file(&final_path);
            return Err(
                "Strict signature verification requires a verified SHA-256 checksum".into(),
            );
        }
        None => compute_binary_sha256_hex(&final_path)?,
    };

    on_progress(downloaded, total_bytes.max(downloaded), 100);

    let mut ready = state.clone();
    ready.status = "ready".into();
    ready.downloaded_bytes = downloaded;
    ready.total_bytes = total_bytes.max(downloaded);
    ready.percent = 100;
    ready.sha256_verified = verified;
    ready.staged_path = Some(final_path.to_string_lossy().into_owned());
    ready.staged_sha256 = Some(actual_sha);
    ready.error = None;
    Ok(ready)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyUpdateArgs {
    pub pid: u32,
    pub target_exe: PathBuf,
    pub staged_exe: PathBuf,
    pub sha256: String,
    pub new_version: Option<String>,
    pub elevated: bool,
    pub data_dir: Option<PathBuf>,
}

pub fn compute_binary_sha256_hex(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("Failed opening binary: {e}"))?;
    let mut magic = [0u8; 2];
    file.read_exact(&mut magic)
        .map_err(|_| "Staged update is not a valid Windows executable".to_string())?;
    if &magic != b"MZ" {
        return Err("Staged update failed Windows PE header verification".into());
    }
    let mut hasher = Sha256::new();
    hasher.update(magic);
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Failed hashing update binary: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn cleanup_stale_update_artifacts(data_dir: &Path) {
    let dir = updates_dir(data_dir);
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if (name.starts_with("aether-updater-") && name.ends_with(".cmd"))
                || (name.starts_with("aether-apply-update-") && name.ends_with(".exe"))
                || name == "webview2loader.dll"
                || name.ends_with(".part")
            {
                let _ = fs::remove_file(&path);
            }
        }
    }
    if let Ok(cur_exe) = std::env::current_exe() {
        let old_path = PathBuf::from(format!("{}.old", cur_exe.to_string_lossy()));
        if old_path.exists() {
            let _ = fs::remove_file(&old_path);
        }
    }
}

pub fn sanitize_update_version(raw: Option<&str>) -> Option<String> {
    raw.map(|v| {
        v.trim()
            .trim_start_matches(['v', 'V'])
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-' || *c == '_')
            .collect::<String>()
    })
    .filter(|s| !s.is_empty())
}

pub fn build_apply_update_cli_args(args: &ApplyUpdateArgs) -> Vec<String> {
    let mut out = vec![
        "--apply-update".to_string(),
        "--pid".to_string(),
        args.pid.to_string(),
        "--target".to_string(),
        args.target_exe.to_string_lossy().into_owned(),
        "--staged".to_string(),
        args.staged_exe.to_string_lossy().into_owned(),
        "--sha256".to_string(),
        args.sha256.clone(),
    ];
    if let Some(ver) = sanitize_update_version(args.new_version.as_deref()) {
        out.push("--version".to_string());
        out.push(ver);
    }
    if args.elevated {
        out.push("--elevated".to_string());
    }
    if let Some(ref data_dir) = args.data_dir {
        out.push("--data-dir".to_string());
        out.push(data_dir.to_string_lossy().into_owned());
    }
    out
}

#[cfg(target_os = "windows")]
fn format_win32_cmdline_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                if backslashes > 0 {
                    out.push_str(&"\\".repeat(backslashes));
                    backslashes = 0;
                }
                out.push(ch);
            }
        }
    }
    if backslashes > 0 {
        out.push_str(&"\\".repeat(backslashes * 2));
    }
    out.push('"');
    out
}

/// Validates that `staged_exe` exists as a file and canonicalizes inside `updates_root`.
pub fn validate_staged_path_in_dir(
    staged_exe: &Path,
    updates_root: &Path,
) -> Result<PathBuf, String> {
    let canon_updates = updates_root
        .canonicalize()
        .map_err(|_| "Updates staging directory does not exist".to_string())?;
    let canon_staged = staged_exe
        .canonicalize()
        .map_err(|_| "Staged update executable no longer exists on disk".to_string())?;
    if !canon_staged.is_file() {
        return Err("Staged update binary path is not a file".into());
    }
    let in_dir = {
        #[cfg(target_os = "windows")]
        {
            let mut root_s = canon_updates.to_string_lossy().to_ascii_lowercase();
            if !root_s.ends_with(std::path::MAIN_SEPARATOR) {
                root_s.push(std::path::MAIN_SEPARATOR);
            }
            let staged_s = canon_staged.to_string_lossy().to_ascii_lowercase();
            staged_s.starts_with(&root_s)
        }
        #[cfg(not(target_os = "windows"))]
        {
            canon_staged.starts_with(&canon_updates) && canon_staged != canon_updates
        }
    };
    if !in_dir {
        return Err("Staged update binary path is outside the updates staging directory".into());
    }
    Ok(canon_staged)
}

#[cfg(target_os = "windows")]
fn known_aether_install_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(pf) = std::env::var_os("ProgramFiles").or_else(|| std::env::var_os("PROGRAMFILES"))
    {
        paths.push(
            PathBuf::from(pf)
                .join("Aether Browser")
                .join("aether-browser.exe"),
        );
    }
    paths.push(crate::installer::installed_exe_path());
    paths
}

#[cfg(not(target_os = "windows"))]
fn known_aether_install_paths() -> Vec<PathBuf> {
    vec![crate::installer::installed_exe_path()]
}

pub(crate) fn is_allowed_apply_target_exe(
    canon_target: &Path,
    elevated: bool,
    known_paths: &[PathBuf],
    current_exe: Option<&Path>,
) -> bool {
    let is_exe = canon_target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("exe"))
        .unwrap_or(false);
    if !canon_target.is_file() || !is_exe {
        return false;
    }
    let eq_ci = |a: &Path, b: &Path| {
        #[cfg(target_os = "windows")]
        {
            a.to_string_lossy()
                .eq_ignore_ascii_case(&b.to_string_lossy())
        }
        #[cfg(not(target_os = "windows"))]
        {
            a == b
        }
    };
    if known_paths.iter().any(|p| {
        p.canonicalize()
            .ok()
            .is_some_and(|cp| eq_ci(canon_target, &cp))
    }) {
        return true;
    }
    if !elevated {
        if let Some(cur) = current_exe {
            if let Ok(canon_cur) = cur.canonicalize() {
                if eq_ci(canon_target, &canon_cur) {
                    return true;
                }
            }
        }
    }
    false
}

/// Validates native apply-update paths: `staged_exe` must canonicalize inside `updates_root` and
/// `target_exe` must canonicalize to a known Aether install path (or `current_exe` when non-elevated).
pub fn validate_native_apply_update_paths(
    staged_exe: &Path,
    target_exe: &Path,
    updates_root: &Path,
    elevated: bool,
) -> Result<PathBuf, String> {
    let canon_staged = validate_staged_path_in_dir(staged_exe, updates_root)?;
    let canon_target = target_exe
        .canonicalize()
        .map_err(|_| "Target executable does not exist on disk".to_string())?;
    if !canon_target.is_file() {
        return Err("Target executable path is not a file".into());
    }
    let is_exe = canon_target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("exe"))
        .unwrap_or(false);
    if !is_exe {
        return Err("Target executable path must have a .exe extension".into());
    }
    let known = known_aether_install_paths();
    let cur = std::env::current_exe().ok();
    if !is_allowed_apply_target_exe(&canon_target, elevated, &known, cur.as_deref()) {
        return Err("Target executable is not an authorized Aether Browser install path".into());
    }
    Ok(canon_staged)
}

#[cfg(target_os = "windows")]
pub fn resolve_system_explorer_exe() -> PathBuf {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetWindowsDirectoryW(lp_buffer: *mut u16, u_size: u32) -> u32;
    }

    let mut buf = [0u16; 1024];
    // SAFETY: `buf` is a writable UTF-16 buffer of `buf.len()` code units passed to `GetWindowsDirectoryW`.
    let len = unsafe { GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) };
    if len > 0 && (len as usize) < buf.len() {
        let win_dir = String::from_utf16_lossy(&buf[..len as usize]);
        let path = PathBuf::from(win_dir);
        if path.is_absolute() {
            return path.join("explorer.exe");
        }
    }
    let fallback = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    fallback.join("explorer.exe")
}

/// Replaces `args.target_exe` with `args.staged_exe` after post-elevation SHA-256 verification.
#[cfg(test)]
pub fn apply_staged_update_to_target(args: &ApplyUpdateArgs) -> Result<(), String> {
    let sha_trimmed = args.sha256.trim();
    if sha_trimmed.len() != 64 || !sha_trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Post-elevation update requires a valid 64-char SHA-256 checksum".into());
    }

    let mut open_opts = OpenOptions::new();
    open_opts.read(true);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ (1): allow concurrent reads while blocking writers/rename-replace.
        open_opts.share_mode(1);
    }
    let mut staged_file = open_opts
        .open(&args.staged_exe)
        .map_err(|e| format!("Failed opening staged update executable: {e}"))?;

    let verified = verify_open_staged_binary(&mut staged_file, Some(sha_trimmed))?;
    if !verified {
        return Err("Post-elevation SHA-256 verification returned false".into());
    }
    staged_file
        .seek(SeekFrom::Start(0))
        .map_err(|e| format!("Failed rewinding verified staged executable: {e}"))?;

    let old_path = PathBuf::from(format!("{}.old", args.target_exe.to_string_lossy()));
    let _ = fs::remove_file(&old_path);

    let mut moved_old = false;
    for _ in 0..15 {
        if fs::rename(&args.target_exe, &old_path).is_ok() {
            moved_old = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    if !moved_old {
        return Err("Timed out waiting to move previous executable aside".into());
    }

    let write_res: io::Result<()> = (|| {
        let mut target_file = File::create(&args.target_exe)?;
        io::copy(&mut staged_file, &mut target_file)?;
        target_file.sync_all()?;
        Ok(())
    })();
    if let Err(copy_err) = write_res {
        let _ = fs::remove_file(&args.target_exe);
        if let Err(rollback_err) = fs::rename(&old_path, &args.target_exe) {
            return Err(format!(
                "Failed writing staged update into target: {copy_err}. Rollback failed ({rollback_err}); your previous executable is preserved at '{}' — rename it back to '{}' to recover.",
                old_path.display(),
                args.target_exe.display()
            ));
        }
        return Err(format!(
            "Failed writing staged update into target: {copy_err}"
        ));
    }

    drop(staged_file);
    if let Err(err) = fs::remove_file(&args.staged_exe) {
        eprintln!(
            "[aether-updater] warning: failed to remove staged update '{}': {err}",
            args.staged_exe.display()
        );
    }
    if fs::remove_file(&old_path).is_err() && args.elevated {
        #[cfg(target_os = "windows")]
        schedule_delete_on_reboot(&old_path);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn schedule_delete_on_reboot(path: &Path) {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};
    let path_h = HSTRING::from(path.as_os_str());
    // SAFETY: `path_h` is a valid null-terminated UTF-16 path and `PCWSTR::null()` schedules deletion on reboot.
    unsafe {
        let _ = MoveFileExW(&path_h, PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
    }
}

#[cfg(target_os = "windows")]
fn harden_updater_dll_search_order() {
    use windows::Win32::System::LibraryLoader::{
        SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    // SAFETY: Restricts process-wide implicit DLL search paths to System32 via Win32 `SetDefaultDllDirectories`.
    unsafe {
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
}
#[cfg(target_os = "windows")]
fn wait_for_parent_exit(pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };
    if pid == 0 || pid == std::process::id() {
        return;
    }
    // SAFETY: Opens a synchronize-only handle to `pid`, waits up to 45s for exit, and closes it before returning.
    unsafe {
        if let Ok(proc_h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            let _ = WaitForSingleObject(proc_h, 45_000);
            let _ = CloseHandle(proc_h);
        }
    }
}

#[cfg(target_os = "windows")]
fn update_uninstall_display_version(elevated: bool, version: &str) {
    use crate::limiter::to_wide_str;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_SZ,
    };

    let subkeys: &[(&str, HKEY)] = if elevated {
        &[(
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{8E9F4A17-B3A5-4F3C-9F3E-6B1D0A5E2110}_is1",
            HKEY_LOCAL_MACHINE,
        )]
    } else {
        &[
            (
                r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{8E9F4A17-B3A5-4F3C-9F3E-6B1D0A5E2110}_is1",
                HKEY_CURRENT_USER,
            ),
            (
                r"Software\Microsoft\Windows\CurrentVersion\Uninstall\AetherBrowser",
                HKEY_CURRENT_USER,
            ),
        ]
    };

    let val_name = to_wide_str("DisplayName");
    let ver_name = to_wide_str("DisplayVersion");
    let ver_wide = to_wide_str(version);
    // SAFETY: `ver_wide` is an initialized `Vec<u16>`; reinterpreting as `ver_wide.len() * 2` bytes is valid.
    let ver_bytes =
        unsafe { std::slice::from_raw_parts(ver_wide.as_ptr().cast::<u8>(), ver_wide.len() * 2) };

    for &(subkey, root) in subkeys {
        let sub_w = to_wide_str(subkey);
        let mut hkey = HKEY::default();
        // SAFETY: `sub_w` is null-terminated UTF-16 and `hkey` receives an opened registry key handle.
        if unsafe {
            RegOpenKeyExW(
                root,
                PCWSTR(sub_w.as_ptr()),
                Some(0),
                KEY_READ | KEY_WRITE,
                &mut hkey,
            )
        }
        .is_ok()
        {
            // SAFETY: `hkey` is an open registry handle and `val_name` is null-terminated UTF-16.
            if unsafe { RegQueryValueExW(hkey, PCWSTR(val_name.as_ptr()), None, None, None, None) }
                .is_ok()
            {
                // SAFETY: `hkey` is open for `KEY_WRITE`, `ver_name` is null-terminated UTF-16, and `ver_bytes` is UTF-16Z.
                let _ = unsafe {
                    RegSetValueExW(
                        hkey,
                        PCWSTR(ver_name.as_ptr()),
                        Some(0),
                        REG_SZ,
                        Some(ver_bytes),
                    )
                };
            }
            // SAFETY: Closes the registry handle opened by `RegOpenKeyExW` above.
            let _ = unsafe { RegCloseKey(hkey) };
        }
    }
}

fn resolve_apply_update_data_dir(elevated: bool, arg_data_dir: Option<&Path>) -> PathBuf {
    // Ignore untrusted --data-dir when running elevated so an unprivileged caller cannot
    // redirect updates_root to an attacker-controlled directory.
    if elevated {
        StorageManager::default_data_dir()
    } else {
        arg_data_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(StorageManager::default_data_dir)
    }
}

#[cfg(target_os = "windows")]
struct ProtectedStagingGuard {
    path: PathBuf,
}

#[cfg(target_os = "windows")]
impl Drop for ProtectedStagingGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(target_os = "windows")]
fn replace_target_from_open_verified_file(
    target_exe: &Path,
    verified_file: &mut File,
    staged_exe: &Path,
    elevated: bool,
) -> Result<(), String> {
    verified_file
        .seek(SeekFrom::Start(0))
        .map_err(|e| format!("Failed rewinding verified staging file: {e}"))?;

    let old_path = PathBuf::from(format!("{}.old", target_exe.to_string_lossy()));
    let _ = fs::remove_file(&old_path);

    let mut moved_old = false;
    for _ in 0..15 {
        if fs::rename(target_exe, &old_path).is_ok() {
            moved_old = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    if !moved_old {
        return Err("Timed out waiting to move previous executable aside".into());
    }

    let write_res: io::Result<()> = (|| {
        let mut target_file = File::create(target_exe)?;
        io::copy(verified_file, &mut target_file)?;
        target_file.sync_all()?;
        Ok(())
    })();
    if let Err(copy_err) = write_res {
        let _ = fs::remove_file(target_exe);
        if let Err(rollback_err) = fs::rename(&old_path, target_exe) {
            return Err(format!(
                "Failed writing staged update into target: {copy_err}. Rollback failed ({rollback_err}); your previous executable is preserved at '{}' — rename it back to '{}' to recover.",
                old_path.display(),
                target_exe.display()
            ));
        }
        return Err(format!(
            "Failed writing staged update into target: {copy_err}"
        ));
    }

    if let Err(err) = fs::remove_file(staged_exe) {
        eprintln!(
            "[aether-updater] warning: failed to remove staged update '{}': {err}",
            staged_exe.display()
        );
    }
    let (sums_path, sig_path) = sums_sidecar_paths(staged_exe);
    let _ = fs::remove_file(&sums_path);
    let _ = fs::remove_file(&sig_path);
    if fs::remove_file(&old_path).is_err() && elevated {
        schedule_delete_on_reboot(&old_path);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn run_native_apply_update(args: &ApplyUpdateArgs) -> Result<(), String> {
    use std::os::windows::fs::OpenOptionsExt;

    harden_updater_dll_search_order();

    let runtime_data_dir = resolve_apply_update_data_dir(args.elevated, args.data_dir.as_deref());
    let canon_staged = validate_native_apply_update_paths(
        &args.staged_exe,
        &args.target_exe,
        &updates_dir(&runtime_data_dir),
        args.elevated,
    )?;
    let sha_trimmed = args.sha256.trim();
    if sha_trimmed.len() != 64 || !sha_trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Post-elevation update requires a valid 64-char SHA-256 checksum".into());
    }

    // Close the 45-second TOCTOU window: copy `canon_staged` into a freshly created staging file
    // inside the protected target directory while holding a FILE_SHARE_READ (1) handle across
    // verify -> wait_for_parent_exit -> atomic target replacement.
    let target_dir = args
        .target_exe
        .parent()
        .ok_or_else(|| "Target executable has no parent directory".to_string())?;
    let protected_path = target_dir.join(format!(
        ".aether-update-{}-{}.tmp",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));
    let mut protected_file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        // FILE_SHARE_READ (1): permits WinVerifyTrust reads while blocking writes/rename/delete.
        .share_mode(1)
        .open(&protected_path)
        .map_err(|e| format!("Failed creating protected staging file: {e}"))?;
    let _protected_guard = ProtectedStagingGuard {
        path: protected_path.clone(),
    };

    {
        let mut src = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&canon_staged)
            .map_err(|e| format!("Failed opening staged update executable: {e}"))?;
        io::copy(&mut src, &mut protected_file)
            .map_err(|e| format!("Failed copying update into protected staging file: {e}"))?;
        protected_file
            .sync_all()
            .map_err(|e| format!("Failed flushing protected staging file: {e}"))?;
    }

    protected_file
        .seek(SeekFrom::Start(0))
        .map_err(|e| format!("Failed rewinding protected staging file: {e}"))?;
    let verified = verify_open_staged_binary(&mut protected_file, Some(sha_trimmed))?;
    if !verified {
        return Err("Protected staging SHA-256 verification returned false".into());
    }

    if args.elevated {
        // NEVER instantiate StorageManager or read user-writable settings.json when elevated!
        let strict_sig = true;
        let pubkey = active_release_signing_public_key();
        let signing_required = is_release_signing_required();
        if has_configured_release_signing_key(&pubkey) || signing_required {
            let (sums_path, sig_path) = sums_sidecar_paths(&canon_staged);
            let sums_bytes = fs::read(&sums_path)
                .map_err(|e| format!("Missing signed SHA256SUMS.txt sidecar: {e}"))?;
            let sig_bytes = fs::read(&sig_path)
                .map_err(|e| format!("Missing signed SHA256SUMS.txt.sig sidecar: {e}"))?;
            verify_signed_sums_sidecar(
                &sums_bytes,
                &sig_bytes,
                sha_trimmed,
                &pubkey,
                signing_required,
            )?;
        }
        let has_pinned_thumbprint = option_env!("AETHER_RELEASE_CERT_THUMBPRINT")
            .is_some_and(|v| !v.trim().is_empty());
        if has_pinned_thumbprint
            || should_require_authenticode(strict_sig, is_current_exe_authenticode_signed())
        {
            verify_authenticode_matching_signer(&protected_path, &args.target_exe)?;
        }
    }

    wait_for_parent_exit(args.pid);
    replace_target_from_open_verified_file(
        &args.target_exe,
        &mut protected_file,
        &canon_staged,
        args.elevated,
    )?;
    drop(protected_file);

    if let Some(ver) = sanitize_update_version(args.new_version.as_deref()) {
        update_uninstall_display_version(args.elevated, &ver);
    }
    if args.elevated {
        let _ = std::process::Command::new(resolve_system_explorer_exe())
            .arg(&args.target_exe)
            .spawn();
    } else {
        let _ = std::process::Command::new(&args.target_exe).spawn();
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn run_native_apply_update(_args: &ApplyUpdateArgs) -> Result<(), String> {
    Err("Native self-update is only supported on Windows".into())
}

#[cfg(any(target_os = "windows", test))]
fn validate_staged_update_for_spawn_with(
    canon_staged: &Path,
    expected_sha256: Option<&str>,
    strict_signature: bool,
    current_exe_signed: bool,
) -> Result<String, String> {
    if strict_signature {
        if expected_sha256
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_none()
        {
            return Err("Strict update verification requires a verified SHA-256 checksum".into());
        }
        if should_require_authenticode(strict_signature, current_exe_signed) {
            verify_authenticode_signature(canon_staged)?;
        }
    }
    let verified = verify_staged_binary(canon_staged, expected_sha256)?;
    if strict_signature && !verified {
        return Err("Pre-elevation SHA-256 verification failed".into());
    }
    match expected_sha256.map(str::trim).filter(|s| !s.is_empty()) {
        Some(exp) => Ok(exp.to_ascii_lowercase()),
        None if strict_signature => {
            Err("Strict update verification requires a verified SHA-256 checksum".into())
        }
        None => compute_binary_sha256_hex(canon_staged),
    }
}

#[cfg(target_os = "windows")]
pub fn spawn_windows_self_updater(
    staged_exe: &Path,
    expected_sha256: Option<&str>,
    strict_signature: bool,
    new_version: Option<&str>,
    data_dir: &Path,
) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let upd_dir = updates_dir(data_dir);
    let canon_staged = validate_staged_path_in_dir(staged_exe, &upd_dir)?;

    let sha256 = validate_staged_update_for_spawn_with(
        &canon_staged,
        expected_sha256,
        strict_signature,
        is_current_exe_authenticode_signed(),
    )?;

    let current_exe = std::env::current_exe()
        .map_err(|e| format!("Failed resolving current executable path: {e}"))?;
    let exe_dir = current_exe
        .parent()
        .ok_or_else(|| "Current executable has no parent directory".to_string())?;

    // Probe write permission before exiting: Program Files installs need UAC elevation
    let probe_path = exe_dir.join(format!(".aether-write-probe-{}", std::process::id()));
    let needs_elevation = match File::create(&probe_path) {
        Ok(f) => {
            drop(f);
            let _ = fs::remove_file(&probe_path);
            false
        }
        Err(_) => true,
    };

    // Invoke the installed protected executable directly (never stage/run an elevated helper
    // from user-writable updates/ where DLL hijacking could occur).
    let apply_args = ApplyUpdateArgs {
        pid: std::process::id(),
        target_exe: current_exe.clone(),
        staged_exe: canon_staged,
        sha256,
        new_version: new_version.map(String::from),
        elevated: needs_elevation,
        data_dir: if needs_elevation {
            None
        } else {
            Some(data_dir.to_path_buf())
        },
    };
    let cli_args = build_apply_update_cli_args(&apply_args);

    if !needs_elevation {
        std::process::Command::new(&current_exe)
            .args(&cli_args)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Failed launching native self-updater process: {e}"))?;
    } else {
        let verb = HSTRING::from("runas");
        let file = HSTRING::from(current_exe.as_os_str());
        let joined_params = cli_args
            .iter()
            .map(|a| format_win32_cmdline_arg(a))
            .collect::<Vec<_>>()
            .join(" ");
        let params = HSTRING::from(joined_params);
        // SAFETY: `verb`, `file`, and `params` are valid null-terminated UTF-16 `HSTRING`s for `ShellExecuteW`.
        let res = unsafe { ShellExecuteW(None, &verb, &file, &params, PCWSTR::null(), SW_HIDE) };
        let code = res.0 as isize;
        if code <= 32 {
            if code == 5 {
                return Err(
                    "Administrator permission (UAC) was cancelled. Approve the prompt to update Aether Browser in Program Files."
                        .into(),
                );
            }
            return Err(format!(
                "Failed launching elevated updater (ShellExecuteW code {code})"
            ));
        }
    }

    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn spawn_windows_self_updater(
    _staged_exe: &Path,
    _expected_sha256: Option<&str>,
    _strict_signature: bool,
    _new_version: Option<&str>,
    _data_dir: &Path,
) -> Result<(), String> {
    Err("Self-update relaunch is only supported on Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parsing_and_comparison_handle_prefixes_and_multidigit() {
        assert_eq!(parse_semver("v2.1.0"), Some((2, 1, 0)));
        assert_eq!(parse_semver("V2.10.3-rc.1"), Some((2, 10, 3)));
        assert_eq!(parse_semver("invalid"), None);
        assert!(is_newer_version("2.1.0", "v2.1.1"));
        assert!(is_newer_version("2.1.9", "v2.1.10"));
        assert!(is_newer_version("2.1.9", "2.2.0"));
        assert!(!is_newer_version("2.1.0", "v2.1.0"));
        assert!(!is_newer_version("2.2.0", "v2.1.9"));
    }

    #[test]
    fn allowed_release_url_restricts_to_github_https() {
        assert!(is_allowed_release_url(
            "https://api.github.com/repos/MuharremDidici/aether-browser/releases/latest"
        ));
        assert!(is_allowed_release_url(
            "https://github.com/MuharremDidici/aether-browser/releases/download/v2.1.1/aether-browser-v2.1.1-windows-x64.exe"
        ));
        assert!(is_allowed_release_url(
            "https://objects.githubusercontent.com/github-production-release-asset-123/test.exe"
        ));
        assert!(is_allowed_release_url(
            "https://release-assets.githubusercontent.com/github-production-release-asset-123/test.exe"
        ));
        assert!(!is_allowed_release_url("http://github.com/test.exe"));
        assert!(!is_allowed_release_url("https://evil.example.com/test.exe"));
        assert!(!is_allowed_release_url(
            "https://github.com/evil/repo/releases/download/v1/x.exe"
        ));
        assert!(!is_allowed_release_url(
            "https://raw.githubusercontent.com/evil/repo/main/x.exe"
        ));
        assert!(!is_allowed_release_url(
            "https://api.github.com/repos/evil/repo/releases/latest"
        ));
    }

    #[test]
    fn parse_sha256_sums_matches_standard_and_star_formats() {
        let sample = "\
            ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789  aether-browser-v2.1.1-windows-x64.exe\n\
            1111111111111111111111111111111111111111111111111111111111111111 *other-file.zip\n";
        assert_eq!(
            parse_sha256_sums(sample, "aether-browser-v2.1.1-windows-x64.exe").as_deref(),
            Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789")
        );
        assert_eq!(
            parse_sha256_sums(sample, "other-file.zip").as_deref(),
            Some("1111111111111111111111111111111111111111111111111111111111111111")
        );
        assert_eq!(parse_sha256_sums(sample, "missing.exe"), None);
    }

    #[test]
    fn parse_github_release_json_detects_available_and_ignores_drafts_or_equal() {
        let release_json = r#"{
            "tag_name": "v2.1.1",
            "name": "Aether Browser v2.1.1",
            "body": "- Auto updater support",
            "html_url": "https://github.com/MuharremDidici/aether-browser/releases/tag/v2.1.1",
            "published_at": "2026-12-02T12:00:00Z",
            "draft": false,
            "prerelease": false,
            "assets": [
                {
                    "name": "aether-browser-v2.1.1-windows-x64.exe",
                    "browser_download_url": "https://github.com/MuharremDidici/aether-browser/releases/download/v2.1.1/aether-browser-v2.1.1-windows-x64.exe",
                    "size": 9956352
                },
                {
                    "name": "SHA256SUMS.txt",
                    "browser_download_url": "https://github.com/MuharremDidici/aether-browser/releases/download/v2.1.1/SHA256SUMS.txt",
                    "size": 120
                }
            ]
        }"#;

        let available = parse_github_release_json("2.1.0", release_json, 1234).unwrap();
        assert_eq!(available.status, "available");
        assert_eq!(available.latest_version.as_deref(), Some("2.1.1"));
        assert_eq!(
            available.asset_name.as_deref(),
            Some("aether-browser-v2.1.1-windows-x64.exe")
        );
        assert!(available.sha256_url.is_some());

        let up_to_date = parse_github_release_json("2.1.1", release_json, 1234).unwrap();
        assert_eq!(up_to_date.status, "up-to-date");

        let draft_json = release_json.replace("\"draft\": false", "\"draft\": true");
        let draft_state = parse_github_release_json("2.1.0", &draft_json, 1234).unwrap();
        assert_eq!(draft_state.status, "up-to-date");
    }

    #[test]
    fn parse_github_release_json_skips_setup_installer_exe_for_portable_update() {
        let release_json = r#"{
            "tag_name": "v2.2.0",
            "draft": false,
            "prerelease": false,
            "assets": [
                {
                    "name": "aether-browser-v2.2.0-windows-x64-setup.exe",
                    "browser_download_url": "https://github.com/MuharremDidici/aether-browser/releases/download/v2.2.0/aether-browser-v2.2.0-windows-x64-setup.exe",
                    "size": 12000000
                },
                {
                    "name": "aether-browser-v2.2.0-windows-x64.exe",
                    "browser_download_url": "https://github.com/MuharremDidici/aether-browser/releases/download/v2.2.0/aether-browser-v2.2.0-windows-x64.exe",
                    "size": 10000000
                }
            ]
        }"#;
        let parsed = parse_github_release_json("2.1.1", release_json, 999).unwrap();
        assert_eq!(parsed.status, "available");
        assert_eq!(
            parsed.asset_name.as_deref(),
            Some("aether-browser-v2.2.0-windows-x64.exe")
        );
    }

    #[test]
    fn verify_staged_binary_validates_mz_header_and_sha256() {
        let tmp = std::env::temp_dir().join(format!("aether-upd-test-{}.exe", std::process::id()));
        let content = b"MZ\x90\x00test-binary-payload";
        fs::write(&tmp, content).unwrap();

        let expected = format!("{:x}", Sha256::digest(content));
        assert_eq!(verify_staged_binary(&tmp, Some(&expected)), Ok(true));
        assert_eq!(verify_staged_binary(&tmp, None), Ok(false));
        assert!(verify_staged_binary(
            &tmp,
            Some("0000000000000000000000000000000000000000000000000000000000000000")
        )
        .is_err());

        fs::write(&tmp, b"NOTMZ").unwrap();
        assert!(verify_staged_binary(&tmp, None).is_err());
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn native_apply_update_cli_args_and_post_elevation_sha256_verify() {
        let tmp_dir =
            std::env::temp_dir().join(format!("aether-apply-upd-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&tmp_dir).unwrap();
        let target = tmp_dir.join("aether-browser.exe");
        let staged = tmp_dir.join("aether-browser-2.3.2.exe");
        fs::write(&target, b"MZ\x90\x00old-exe").unwrap();
        let new_bytes = b"MZ\x90\x00new-exe-payload";
        fs::write(&staged, new_bytes).unwrap();
        let good_sha = compute_binary_sha256_hex(&staged).unwrap();

        let args = ApplyUpdateArgs {
            pid: 4242,
            target_exe: target.clone(),
            staged_exe: staged.clone(),
            sha256: good_sha.clone(),
            new_version: Some("v2.3.2".into()),
            elevated: true,
            data_dir: None,
        };
        let cli = build_apply_update_cli_args(&args);
        assert_eq!(cli[0], "--apply-update");
        assert!(cli.contains(&"--elevated".to_string()));
        assert!(cli.contains(&good_sha));

        // Tampered SHA-256 must fail post-elevation verification without touching target
        let mut bad_args = args.clone();
        bad_args.sha256 = "0".repeat(64);
        assert!(apply_staged_update_to_target(&bad_args).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"MZ\x90\x00old-exe");

        // Valid SHA-256 replaces target atomically and cleans staged file
        apply_staged_update_to_target(&args).unwrap();
        assert_eq!(fs::read(&target).unwrap(), new_bytes);
        assert!(!staged.exists());

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn strict_signature_rejects_missing_or_unparseable_sha256_while_nonstrict_falls_back() {
        let valid_hash = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";

        // 1. Missing sha256_url: strict rejects, non-strict falls back to None
        let strict_missing = resolve_expected_sha256_with(
            None,
            "aether-browser-v2.1.1-windows-x64.exe",
            true,
            |_, _| Ok(valid_hash.to_string()),
        );
        assert!(strict_missing.is_err());

        let nonstrict_missing = resolve_expected_sha256_with(
            Some("   "),
            "aether-browser-v2.1.1-windows-x64.exe",
            false,
            |_, _| Ok(valid_hash.to_string()),
        );
        assert_eq!(nonstrict_missing, Ok(None));

        // 2. Fetch / parse failure when sha256_url is advertised: BOTH strict and non-strict fail closed
        let sha_url = Some("https://github.com/MuharremDidici/aether-browser/releases/download/v2.1.1/SHA256SUMS.txt");
        let strict_fetch_err = resolve_expected_sha256_with(
            sha_url,
            "aether-browser-v2.1.1-windows-x64.exe",
            true,
            |_, _| Err("404 Not Found".to_string()),
        );
        assert!(strict_fetch_err.is_err());

        let nonstrict_fetch_err = resolve_expected_sha256_with(
            sha_url,
            "aether-browser-v2.1.1-windows-x64.exe",
            false,
            |_, _| Err("404 Not Found".to_string()),
        );
        assert!(nonstrict_fetch_err
            .unwrap_err()
            .contains("Failed fetching/parsing SHA256SUMS.txt"));

        // 3. Valid hash succeeds in both modes
        assert_eq!(
            resolve_expected_sha256_with(
                sha_url,
                "aether-browser-v2.1.1-windows-x64.exe",
                true,
                |_, _| Ok(valid_hash.to_string()),
            ),
            Ok(Some(valid_hash.to_string()))
        );
        assert_eq!(
            resolve_expected_sha256_with(
                sha_url,
                "aether-browser-v2.1.1-windows-x64.exe",
                false,
                |_, _| Ok(valid_hash.to_string()),
            ),
            Ok(Some(valid_hash.to_string()))
        );

        // 4. Full download_and_verify_update rejects immediately in strict mode when sha256_url is absent
        let mut st = AppUpdateState::idle("2.1.0");
        st.latest_version = Some("2.1.1".into());
        st.download_url = Some(
            "https://github.com/MuharremDidici/aether-browser/releases/download/v2.1.1/aether-browser-v2.1.1-windows-x64.exe"
                .into(),
        );
        st.sha256_url = None;
        let res = download_and_verify_update(&st, true, &std::env::temp_dir(), |_, _, _| {});
        assert!(res.is_err());
    }

    #[test]
    fn prefer_ipv4_sorts_v4_before_v6() {
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
        let v6_a = SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 443);
        let v4_a = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 443);
        let v6_b = SocketAddr::new(
            IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1)),
            443,
        );
        let v4_b = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(140, 82, 121, 4)), 443);

        let sorted = prefer_ipv4_addrs(vec![v6_a, v4_a, v6_b, v4_b]);
        assert_eq!(sorted, vec![v4_a, v4_b, v6_a, v6_b]);
    }

    #[test]
    fn parse_latest_tag_from_redirect_location_handles_full_and_relative_urls() {
        assert_eq!(
            parse_latest_tag_from_redirect_location(
                "https://github.com/MuharremDidici/aether-browser/releases/tag/v2.2.5"
            )
            .as_deref(),
            Some("v2.2.5")
        );
        assert_eq!(
            parse_latest_tag_from_redirect_location(
                "https://github.com/MuharremDidici/aether-browser/releases/tag/v2.2.5?ref=latest#top"
            ).as_deref(),
            Some("v2.2.5")
        );
        assert_eq!(
            parse_latest_tag_from_redirect_location(
                "/MuharremDidici/aether-browser/releases/tag/v2.2.4"
            )
            .as_deref(),
            Some("v2.2.4")
        );
        assert_eq!(
            parse_latest_tag_from_redirect_location(
                "/MuharremDidici/aether-browser/releases/tag/2.2.5/"
            )
            .as_deref(),
            Some("2.2.5")
        );
        assert_eq!(
            parse_latest_tag_from_redirect_location(
                "https://evil.example.com/MuharremDidici/aether-browser/releases/tag/v2.2.5"
            ),
            None
        );
        assert_eq!(
            parse_latest_tag_from_redirect_location(
                "https://github.com/MuharremDidici/aether-browser/releases/latest"
            ),
            None
        );
        assert_eq!(parse_latest_tag_from_redirect_location(""), None);
    }

    #[test]
    fn build_web_fallback_state_detects_newer_and_up_to_date() {
        let newer = build_web_fallback_state("2.2.4", "v2.2.5", 12345).unwrap();
        assert_eq!(newer.status, "available");
        assert_eq!(newer.latest_version.as_deref(), Some("2.2.5"));
        assert_eq!(
            newer.release_url.as_deref(),
            Some("https://github.com/MuharremDidici/aether-browser/releases/tag/v2.2.5")
        );
        assert_eq!(
            newer.asset_name.as_deref(),
            Some("aether-browser-v2.2.5-windows-x64.exe")
        );
        assert_eq!(
            newer.download_url.as_deref(),
            Some("https://github.com/MuharremDidici/aether-browser/releases/download/v2.2.5/aether-browser-v2.2.5-windows-x64.exe")
        );
        assert_eq!(
            newer.sha256_url.as_deref(),
            Some("https://github.com/MuharremDidici/aether-browser/releases/download/v2.2.5/SHA256SUMS.txt")
        );
        assert_eq!(newer.checked_at, Some(12345));
        assert!(is_allowed_release_url(
            newer.release_url.as_deref().unwrap()
        ));
        assert!(is_allowed_release_url(
            newer.download_url.as_deref().unwrap()
        ));
        assert!(is_allowed_release_url(newer.sha256_url.as_deref().unwrap()));

        let same = build_web_fallback_state("2.2.5", "v2.2.5", 12345).unwrap();
        assert_eq!(same.status, "up-to-date");

        let older_tag = build_web_fallback_state("2.2.6", "v2.2.5", 12345).unwrap();
        assert_eq!(older_tag.status, "up-to-date");
    }

    #[test]
    fn apply_staged_update_requires_valid_64_hex_sha256() {
        let bad = ApplyUpdateArgs {
            pid: 0,
            target_exe: PathBuf::from("aether.exe"),
            staged_exe: PathBuf::from("staged.exe"),
            sha256: "not-a-valid-sha256".to_string(),
            elevated: false,
            new_version: None,
            data_dir: None,
        };
        let err = apply_staged_update_to_target(&bad).unwrap_err();
        assert!(err.contains("64-char SHA-256"));
    }

    #[test]
    fn resolve_netloc_ipv4_first_handles_literals_localhost_and_bad_inputs() {
        assert_eq!(
            resolve_netloc_ipv4_first("140.82.121.5:443").unwrap(),
            vec!["140.82.121.5:443".parse::<SocketAddr>().unwrap()]
        );
        assert_eq!(
            resolve_netloc_ipv4_first("[::1]:8443").unwrap(),
            vec!["[::1]:8443".parse::<SocketAddr>().unwrap()]
        );
        let local = resolve_netloc_ipv4_first("localhost:8080").unwrap();
        assert!(!local.is_empty());
        assert!(local[0].is_ipv4());
        assert_eq!(local[0].port(), 8080);

        assert!(resolve_netloc_ipv4_first("").is_err());
        assert!(resolve_netloc_ipv4_first("example.com").is_err());
        assert!(resolve_netloc_ipv4_first("[::1").is_err());
        assert!(resolve_host_port_ipv4_first("", 443).is_err());
    }

    #[test]
    fn validate_native_apply_update_paths_enforces_updates_dir_and_exe_target() {
        let tmp_dir =
            std::env::temp_dir().join(format!("aether-allowlist-test-{}", uuid::Uuid::new_v4()));
        let updates = tmp_dir.join("updates");
        let outside = tmp_dir.join("outside");
        fs::create_dir_all(&updates).unwrap();
        fs::create_dir_all(&outside).unwrap();

        let good_staged = updates.join("aether-browser-v2.6.5.exe");
        let evil_staged = outside.join("evil.exe");
        let arbitrary_target = outside.join("aether-browser.exe");
        let bad_target = outside.join("readme.txt");
        let cur_exe = std::env::current_exe().unwrap();
        fs::write(&good_staged, b"MZ\x90\x00").unwrap();
        fs::write(&evil_staged, b"MZ\x90\x00").unwrap();
        fs::write(&arbitrary_target, b"MZ\x90\x00").unwrap();
        fs::write(&bad_target, b"not-exe").unwrap();

        // Non-elevated allows matching current_exe
        assert!(
            validate_native_apply_update_paths(&good_staged, &cur_exe, &updates, false).is_ok()
        );
        // Elevated rejects arbitrary current_exe / outside exe targets not in Program Files or LocalAppData
        assert!(
            validate_native_apply_update_paths(&good_staged, &cur_exe, &updates, true).is_err()
        );
        assert!(validate_native_apply_update_paths(
            &good_staged,
            &arbitrary_target,
            &updates,
            false
        )
        .is_err());
        assert!(validate_native_apply_update_paths(
            &good_staged,
            &arbitrary_target,
            &updates,
            true
        )
        .is_err());

        // Known install path allowlist allows canonicalized known paths even when elevated
        let known_target = outside
            .join("Program Files")
            .join("Aether Browser")
            .join("aether-browser.exe");
        fs::create_dir_all(known_target.parent().unwrap()).unwrap();
        fs::write(&known_target, b"MZ\x90\x00").unwrap();
        assert!(is_allowed_apply_target_exe(
            &known_target.canonicalize().unwrap(),
            true,
            std::slice::from_ref(&known_target),
            Some(&cur_exe),
        ));

        assert!(
            validate_native_apply_update_paths(&evil_staged, &cur_exe, &updates, false).is_err()
        );
        let traversal = updates.join("..").join("outside").join("evil.exe");
        assert!(validate_native_apply_update_paths(&traversal, &cur_exe, &updates, false).is_err());
        assert!(
            validate_native_apply_update_paths(&good_staged, &bad_target, &updates, false).is_err()
        );
        assert!(validate_native_apply_update_paths(
            &good_staged,
            &outside.join("missing.exe"),
            &updates,
            false
        )
        .is_err());

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn verify_authenticode_signature_rejects_unsigned_binary_and_respects_host_signing_policy() {
        let tmp_dir =
            std::env::temp_dir().join(format!("aether-auth-test-{}", uuid::Uuid::new_v4()));
        let updates = updates_dir(&tmp_dir);
        fs::create_dir_all(&updates).unwrap();
        let unsigned = updates.join("aether-browser-2.6.8.exe");
        let payload = b"MZ\x90\x00unsigned-payload";
        fs::write(&unsigned, payload).unwrap();
        let sha = format!("{:x}", Sha256::digest(payload));
        let canon_staged = validate_staged_path_in_dir(&unsigned, &updates).unwrap();

        assert!(verify_authenticode_signature(&unsigned).is_err());

        // Signed host + strict mode => unsigned staged binary MUST be rejected by Authenticode
        assert!(should_require_authenticode(true, true));
        let signed_host_err =
            validate_staged_update_for_spawn_with(&canon_staged, Some(&sha), true, true)
                .unwrap_err();
        assert!(signed_host_err.contains("Authenticode"));

        // Unsigned host + strict mode => Authenticode is skipped, SHA-256 is strictly enforced
        assert!(!should_require_authenticode(true, false));
        assert!(!should_require_authenticode(false, true));
        assert!(!should_require_authenticode(false, false));
        let unsigned_host_ok =
            validate_staged_update_for_spawn_with(&canon_staged, Some(&sha), true, false).unwrap();
        assert_eq!(unsigned_host_ok, sha);

        // Tampered or missing SHA-256 MUST still fail in strict mode even on unsigned host
        let wrong_sha = "0".repeat(64);
        let bad_sha_err =
            validate_staged_update_for_spawn_with(&canon_staged, Some(&wrong_sha), true, false)
                .unwrap_err();
        assert!(bad_sha_err.contains("SHA-256"));
        let err_missing_sha =
            spawn_windows_self_updater(&unsigned, None, true, Some("2.6.8"), &tmp_dir).unwrap_err();
        assert!(err_missing_sha.contains("SHA-256"));

        // Thumbprint comparison normalizes colons/case and rejects mismatches.
        let fp = "AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99";
        let fp_hex = "aabbccddeeff00112233445566778899aabbccddeeff00112233445566778899";
        assert!(compare_signer_thumbprints(fp_hex, fp));
        assert!(!compare_signer_thumbprints(&"0".repeat(64), fp));

        // Signed SHA256SUMS.txt sidecar re-verification enforces Ed25519 + hash membership.
        let sk = ed25519_dalek::SigningKey::from_bytes(&[0x42; 32]);
        let pk = sk.verifying_key().to_bytes();
        let sums = format!("{sha}  aether-browser-2.6.8.exe\n");
        let sig = ed25519_dalek::Signer::sign(&sk, sums.as_bytes()).to_bytes();
        verify_signed_sums_sidecar(sums.as_bytes(), &sig, &sha, &pk, true).unwrap();
        assert!(
            verify_signed_sums_sidecar(sums.as_bytes(), &sig, &"1".repeat(64), &pk, true).is_err()
        );
        assert!(verify_signed_sums_sidecar(b"tampered", &sig, &sha, &pk, true).is_err());

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn ed25519_detached_signature_hook_verifies_rfc8032_and_skips_unconfigured_key() {
        let msg = b"abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789  aether.exe\n";
        let sha_url = "https://github.com/MuharremDidici/aether-browser/releases/download/v2.9.0/SHA256SUMS.txt";

        // Unconfigured zero key => skips signature fetch cleanly
        assert!(!has_configured_release_signing_key(
            &RELEASE_SIGNING_ED25519_PUBLIC_KEY
        ));
        let mut fetched = false;
        verify_optional_sha256_sums_signature_with(
            sha_url,
            msg,
            &RELEASE_SIGNING_ED25519_PUBLIC_KEY,
            &Ed25519ReleaseVerifier,
            |_| {
                fetched = true;
                Err("should not fetch".into())
            },
        )
        .unwrap();
        assert!(!fetched);

        // RFC 8032 Section 7.1 TEST 1 (empty message) & TEST 2 (1-byte 0x72) & TEST 3 (2-byte 0xaf82)
        let pk1: [u8; 32] = [
            0xd7, 0x5a, 0x98, 0x01, 0x82, 0xb1, 0x0a, 0xb7, 0xd5, 0x4b, 0xfe, 0xd3, 0xc9, 0x64,
            0x07, 0x3a, 0x0e, 0xe1, 0x72, 0xf3, 0xda, 0xa6, 0x23, 0x25, 0xaf, 0x02, 0x1a, 0x68,
            0xf7, 0x07, 0x51, 0x1a,
        ];
        let sig1: [u8; 64] = [
            0xe5, 0x56, 0x43, 0x00, 0xc3, 0x60, 0xac, 0x72, 0x90, 0x86, 0xe2, 0xcc, 0x80, 0x6e,
            0x82, 0x8a, 0x84, 0x87, 0x7f, 0x1e, 0xb8, 0xe5, 0xd9, 0x74, 0xd8, 0x73, 0xe0, 0x65,
            0x22, 0x49, 0x01, 0x55, 0x5f, 0xb8, 0x82, 0x15, 0x90, 0xa3, 0x3b, 0xac, 0xc6, 0x1e,
            0x39, 0x70, 0x1c, 0xf9, 0xb4, 0x6b, 0xd2, 0x5b, 0xf5, 0xf0, 0x59, 0x5b, 0xbe, 0x24,
            0x65, 0x51, 0x41, 0x43, 0x8e, 0x7a, 0x10, 0x0b,
        ];
        verify_optional_sha256_sums_signature_with(
            sha_url,
            b"",
            &pk1,
            &Ed25519ReleaseVerifier,
            |url| {
                assert!(url.ends_with("SHA256SUMS.txt.sig"));
                Ok(sig1.to_vec())
            },
        )
        .unwrap();

        // Minisign "Ed" formatted signature wrapper around sig1
        let mut minisign_bin = Vec::with_capacity(74);
        minisign_bin.extend_from_slice(b"Ed");
        minisign_bin.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        minisign_bin.extend_from_slice(&sig1);
        let minisign_txt = format!(
            "untrusted comment: aether release key\n{}\n",
            base64::engine::general_purpose::STANDARD.encode(&minisign_bin)
        );
        verify_sha256_sums_detached_sig(b"", minisign_txt.as_bytes(), &pk1).unwrap();

        // Tampered message MUST fail verification when non-zero key is configured
        assert!(verify_sha256_sums_detached_sig(b"tampered", &sig1, &pk1).is_err());

        // RFC 8032 TEST 3
        let pk3: [u8; 32] = [
            0xfc, 0x51, 0xcd, 0x8e, 0x62, 0x18, 0xa1, 0xa3, 0x8d, 0xa4, 0x7e, 0xd0, 0x02, 0x30,
            0xf0, 0x58, 0x08, 0x16, 0xed, 0x13, 0xba, 0x33, 0x03, 0xac, 0x5d, 0xeb, 0x91, 0x15,
            0x48, 0x90, 0x80, 0x25,
        ];
        let sig3: [u8; 64] = [
            0x62, 0x91, 0xd6, 0x57, 0xde, 0xec, 0x24, 0x02, 0x48, 0x27, 0xe6, 0x9c, 0x3a, 0xbe,
            0x01, 0xa3, 0x0c, 0xe5, 0x48, 0xa2, 0x84, 0x74, 0x3a, 0x44, 0x5e, 0x36, 0x80, 0xd7,
            0xdb, 0x5a, 0xc3, 0xac, 0x18, 0xff, 0x9b, 0x53, 0x8d, 0x16, 0xf2, 0x90, 0xae, 0x67,
            0xf7, 0x60, 0x98, 0x4d, 0xc6, 0x59, 0x4a, 0x7c, 0x15, 0xe9, 0x71, 0x6e, 0xd2, 0x8d,
            0xc0, 0x27, 0xbe, 0xce, 0xea, 0x1e, 0xc4, 0x0a,
        ];
        verify_sha256_sums_detached_sig(&[0xaf, 0x82], &sig3, &pk3).unwrap();
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn resolve_system_explorer_exe_returns_absolute_explorer_path() {
        let explorer = resolve_system_explorer_exe();
        assert!(explorer.is_absolute());
        assert!(explorer
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.eq_ignore_ascii_case("explorer.exe"))
            .unwrap_or(false));
    }

    #[test]
    fn elevated_apply_update_ignores_untrusted_data_dir() {
        let untrusted = PathBuf::from(r"C:\Temp\attacker-data-dir");
        let default_dir = StorageManager::default_data_dir();
        assert_eq!(
            resolve_apply_update_data_dir(true, Some(&untrusted)),
            default_dir
        );
        assert_eq!(
            resolve_apply_update_data_dir(false, Some(&untrusted)),
            untrusted
        );
        assert_eq!(resolve_apply_update_data_dir(false, None), default_dir);
    }

    #[test]
    fn ed25519_pubkey_hex_parser_and_node_base64_sig_compat() {
        let valid_hex = " d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a \n";
        let pk = parse_ed25519_public_key_hex(valid_hex).expect("valid 64-hex key");
        assert_eq!(pk[0], 0xd7);
        assert_eq!(pk[31], 0x1a);
        assert!(parse_ed25519_public_key_hex("").is_none());
        assert!(parse_ed25519_public_key_hex("deadbeef").is_none());
        assert!(parse_ed25519_public_key_hex(&"zz".repeat(32)).is_none());
        assert_eq!(
            active_release_signing_public_key(),
            RELEASE_SIGNING_ED25519_PUBLIC_KEY
        );

        // Verify base64-encoded 64-byte signature matching `scripts/sign-release-ed25519.mjs --sign`
        let sig1_bytes: [u8; 64] = [
            0xe5, 0x56, 0x43, 0x00, 0xc3, 0x60, 0xac, 0x72, 0x90, 0x86, 0xe2, 0xcc, 0x80, 0x6e,
            0x82, 0x8a, 0x84, 0x87, 0x7f, 0x1e, 0xb8, 0xe5, 0xd9, 0x74, 0xd8, 0x73, 0xe0, 0x65,
            0x22, 0x49, 0x01, 0x55, 0x5f, 0xb8, 0x82, 0x15, 0x90, 0xa3, 0x3b, 0xac, 0xc6, 0x1e,
            0x39, 0x70, 0x1c, 0xf9, 0xb4, 0x6b, 0xd2, 0x5b, 0xf5, 0xf0, 0x59, 0x5b, 0xbe, 0x24,
            0x65, 0x51, 0x41, 0x43, 0x8e, 0x7a, 0x10, 0x0b,
        ];
        let mut b64_sig = base64::engine::general_purpose::STANDARD.encode(sig1_bytes);
        b64_sig.push('\n');
        verify_sha256_sums_detached_sig(b"", b64_sig.as_bytes(), &pk).unwrap();
    }

    #[test]
    fn ed25519_dalek_verify_strict_rejects_malleable_and_small_order_signatures() {
        // RFC 8032 TEST 1 public key and signature
        let pk1: [u8; 32] = [
            0xd7, 0x5a, 0x98, 0x01, 0x82, 0xb1, 0x0a, 0xb7, 0xd5, 0x4b, 0xfe, 0xd3, 0xc9, 0x64,
            0x07, 0x3a, 0x0e, 0xe1, 0x72, 0xf3, 0xda, 0xa6, 0x23, 0x25, 0xaf, 0x02, 0x1a, 0x68,
            0xf7, 0x07, 0x51, 0x1a,
        ];
        let sig1: [u8; 64] = [
            0xe5, 0x56, 0x43, 0x00, 0xc3, 0x60, 0xac, 0x72, 0x90, 0x86, 0xe2, 0xcc, 0x80, 0x6e,
            0x82, 0x8a, 0x84, 0x87, 0x7f, 0x1e, 0xb8, 0xe5, 0xd9, 0x74, 0xd8, 0x73, 0xe0, 0x65,
            0x22, 0x49, 0x01, 0x55, 0x5f, 0xb8, 0x82, 0x15, 0x90, 0xa3, 0x3b, 0xac, 0xc6, 0x1e,
            0x39, 0x70, 0x1c, 0xf9, 0xb4, 0x6b, 0xd2, 0x5b, 0xf5, 0xf0, 0x59, 0x5b, 0xbe, 0x24,
            0x65, 0x51, 0x41, 0x43, 0x8e, 0x7a, 0x10, 0x0b,
        ];

        // Malleability 1: S' = S + L (non-canonical scalar >= L; L < 2^253 so S+L fits in 256 bits)
        const L_BYTES_LE: [u8; 32] = [
            0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9,
            0xde, 0x14, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x10,
        ];
        let mut malleable_s_sig = sig1;
        let mut carry: u16 = 0;
        for i in 0..32 {
            let sum = malleable_s_sig[32 + i] as u16 + L_BYTES_LE[i] as u16 + carry;
            malleable_s_sig[32 + i] = sum as u8;
            carry = sum >> 8;
        }
        assert_eq!(carry, 0);
        assert!(verify_sha256_sums_detached_sig(b"", &malleable_s_sig, &pk1).is_err());

        // Malleability 2: small-order identity public key & small-order R (passes non-strict [8] checks)
        let mut small_order_pk = [0u8; 32];
        small_order_pk[0] = 1; // Compressed Edwards identity point (0, 1)
        let mut small_order_sig = [0u8; 64];
        small_order_sig[0] = 1; // R = identity, S = 0
        assert!(
            verify_sha256_sums_detached_sig(b"test", &small_order_sig, &small_order_pk).is_err()
        );

        // Fail-closed signing policy rejects zero key and missing .sig when require_signing=true
        let sha_url = "https://github.com/MuharremDidici/aether-browser/releases/download/v2.9.2/SHA256SUMS.txt";
        let err_zero = verify_sha256_sums_signature_with_policy(
            sha_url,
            b"",
            &RELEASE_SIGNING_ED25519_PUBLIC_KEY,
            true,
            &Ed25519ReleaseVerifier,
            |_| Ok(sig1.to_vec()),
        )
        .unwrap_err();
        assert!(err_zero.contains("Release signing is required"));

        let err_missing_sig = verify_sha256_sums_signature_with_policy(
            sha_url,
            b"",
            &pk1,
            true,
            &Ed25519ReleaseVerifier,
            |_| Err("404 Not Found".into()),
        )
        .unwrap_err();
        assert!(err_missing_sig.contains("404 Not Found"));
    }
}
