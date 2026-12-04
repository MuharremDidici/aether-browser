//! Native GitHub Releases version checker, SHA-256 verified binary downloader,
//! and atomic Windows self-updater for Aether Browser.

use aether_core::models::{now_millis, AppUpdateState};
use aether_core::storage::StorageManager;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::{SocketAddr, ToSocketAddrs};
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

struct Ipv4FirstResolver;

impl ureq::Resolver for Ipv4FirstResolver {
    fn resolve(&self, netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
        let addrs: Vec<SocketAddr> = netloc.to_socket_addrs()?.collect();
        Ok(prefer_ipv4_addrs(addrs))
    }
}

fn build_metadata_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .max_idle_connections(0)
        .max_idle_connections_per_host(0)
        .resolver(Ipv4FirstResolver)
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(15))
        .timeout(Duration::from_secs(20))
        .build()
}

fn build_redirect_probe_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .max_idle_connections(0)
        .max_idle_connections_per_host(0)
        .resolver(Ipv4FirstResolver)
        .redirects(0)
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(15))
        .timeout(Duration::from_secs(20))
        .build()
}

fn build_download_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .max_idle_connections(0)
        .max_idle_connections_per_host(0)
        .resolver(Ipv4FirstResolver)
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(30))
        .timeout(Duration::from_secs(240))
        .build()
}

pub fn is_allowed_release_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    let Some(host) = parsed.host_str().map(|h| h.to_ascii_lowercase()) else {
        return false;
    };
    matches!(
        host.as_str(),
        "github.com"
            | "api.github.com"
            | "objects.githubusercontent.com"
            | "release-assets.githubusercontent.com"
    ) || host.ends_with(".githubusercontent.com")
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
            let is_preferred = lower.starts_with("aether-browser-") && lower.ends_with("-windows-x64.exe");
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
        trimmed
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .to_string()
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
    let release_url = format!("https://github.com/MuharremDidici/aether-browser/releases/tag/{tag}");
    let asset_name = format!("aether-browser-{tag}-windows-x64.exe");
    let download_url = format!(
        "https://github.com/MuharremDidici/aether-browser/releases/download/{tag}/{asset_name}"
    );
    let sha256_url =
        format!("https://github.com/MuharremDidici/aether-browser/releases/download/{tag}/SHA256SUMS.txt");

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
        let resp = build_metadata_agent()
            .get(LATEST_RELEASE_API)
            .set("Accept", "application/vnd.github+json")
            .set("User-Agent", &ua)
            .set("Connection", "close")
            .set("Accept-Encoding", "identity")
            .call();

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

pub fn verify_staged_binary(path: &Path, expected_sha256: Option<&str>) -> Result<bool, String> {
    let mut file = File::open(path).map_err(|e| format!("Failed to open downloaded file: {e}"))?;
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

fn fetch_expected_sha256(
    sha256_url: &str,
    asset_name: &str,
    ua: &str,
) -> Result<String, String> {
    if !is_allowed_release_url(sha256_url) {
        return Err("Blocked untrusted SHA256SUMS URL".into());
    }
    let mut last_err = String::new();
    for attempt in 0..2 {
        if attempt > 0 {
            std::thread::sleep(RETRY_BACKOFF);
        }
        let resp = build_metadata_agent()
            .get(sha256_url)
            .set("User-Agent", ua)
            .set("Connection", "close")
            .set("Accept-Encoding", "identity")
            .call();
        match resp {
            Ok(response) => {
                let mut body = String::new();
                match response
                    .into_reader()
                    .take(MAX_SHA_FILE_BYTES)
                    .read_to_string(&mut body)
                {
                    Ok(_) => {
                        return parse_sha256_sums(&body, asset_name).ok_or_else(|| {
                            format!("SHA256SUMS.txt does not contain checksum for {asset_name}")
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
        (Some(url), false) => match fetch_fn(url, asset_name) {
            Ok(hash) => Ok(Some(hash)),
            Err(_) => Ok(None),
        },
    }
}

pub fn updates_dir() -> PathBuf {
    StorageManager::default_data_dir().join("updates")
}

pub fn download_and_verify_update<F: FnMut(u64, u64, u8)>(
    state: &AppUpdateState,
    strict_signature: bool,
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

    let ua = format!("AetherBrowser/{}", state.current_version);
    let expected_sha = resolve_expected_sha256_with(
        state.sha256_url.as_deref(),
        asset_name,
        strict_signature,
        |url, name| fetch_expected_sha256(url, name, &ua),
    )?;

    let dir = updates_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Failed creating updates directory: {e}"))?;

    let part_path = dir.join(format!("aether-browser-{latest_ver}.exe.part"));
    let final_path = dir.join(format!("aether-browser-{latest_ver}.exe"));
    let _ = fs::remove_file(&part_path);

    let response = build_download_agent()
        .get(download_url)
        .set("User-Agent", &ua)
        .call()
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
            if last_emit.elapsed() >= Duration::from_millis(200) || pct >= last_pct.saturating_add(2)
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
    if strict_signature && !verified {
        let _ = fs::remove_file(&part_path);
        return Err("Strict signature verification requires a verified SHA-256 checksum".into());
    }

    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&part_path, &final_path)
        .map_err(|e| format!("Failed finalizing staged update binary: {e}"))?;

    on_progress(downloaded, total_bytes.max(downloaded), 100);

    let mut ready = state.clone();
    ready.status = "ready".into();
    ready.downloaded_bytes = downloaded;
    ready.total_bytes = total_bytes.max(downloaded);
    ready.percent = 100;
    ready.sha256_verified = verified;
    ready.staged_path = Some(final_path.to_string_lossy().into_owned());
    ready.error = None;
    Ok(ready)
}

pub fn cleanup_stale_update_artifacts() {
    let dir = updates_dir();
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if (name.starts_with("aether-updater-") && name.ends_with(".cmd"))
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

fn escape_batch_value(path: &Path) -> String {
    path.to_string_lossy().replace('%', "%%")
}

pub fn build_windows_updater_script(
    pid: u32,
    current_exe: &Path,
    staged_exe: &Path,
    elevated: bool,
    new_version: Option<&str>,
) -> String {
    let cur = escape_batch_value(current_exe);
    let old = format!("{cur}.old");
    let stg = escape_batch_value(staged_exe);

    let sanitized_ver: Option<String> = new_version
        .map(|v| {
            v.trim()
                .trim_start_matches(['v', 'V'])
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-' || *c == '_')
                .collect::<String>()
        })
        .filter(|s| !s.is_empty());

    let reg_updates = if let Some(ver) = sanitized_ver {
        let mut lines = String::new();
        if elevated {
            lines.push_str(&format!(
                "reg query \"HKLM\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{{8E9F4A17-B3A5-4F3C-9F3E-6B1D0A5E2110}}_is1\" /v DisplayName >NUL 2>&1 && reg add \"HKLM\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{{8E9F4A17-B3A5-4F3C-9F3E-6B1D0A5E2110}}_is1\" /v DisplayVersion /t REG_SZ /d \"{ver}\" /f >NUL 2>&1\r\n"
            ));
        } else {
            lines.push_str(&format!(
                "reg query \"HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{{8E9F4A17-B3A5-4F3C-9F3E-6B1D0A5E2110}}_is1\" /v DisplayName >NUL 2>&1 && reg add \"HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{{8E9F4A17-B3A5-4F3C-9F3E-6B1D0A5E2110}}_is1\" /v DisplayVersion /t REG_SZ /d \"{ver}\" /f >NUL 2>&1\r\n\
                 reg query \"HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\AetherBrowser\" /v DisplayName >NUL 2>&1 && reg add \"HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\AetherBrowser\" /v DisplayVersion /t REG_SZ /d \"{ver}\" /f >NUL 2>&1\r\n"
            ));
        }
        lines
    } else {
        String::new()
    };

    let relaunch_cmd = if elevated {
        "explorer.exe \"%CUR%\""
    } else {
        "start \"\" \"%CUR%\""
    };

    format!(
        "@echo off\r\n\
chcp 65001 >NUL 2>&1\r\n\
setlocal enableextensions\r\n\
set \"PID={pid}\"\r\n\
set \"CUR={cur}\"\r\n\
set \"OLD={old}\"\r\n\
set \"STG={stg}\"\r\n\
for /L %%I in (1,1,45) do (\r\n\
  tasklist /FI \"PID eq %PID%\" 2>NUL | find /I \"%PID%\" >NUL\r\n\
  if errorlevel 1 goto :replace\r\n\
  ping -n 2 127.0.0.1 >NUL\r\n\
)\r\n\
:replace\r\n\
if exist \"%OLD%\" del /F /Q \"%OLD%\" >NUL 2>&1\r\n\
set \"MOVED_OLD=0\"\r\n\
for /L %%R in (1,1,15) do (\r\n\
  move /Y \"%CUR%\" \"%OLD%\" >NUL 2>&1\r\n\
  if not errorlevel 1 (\r\n\
    set \"MOVED_OLD=1\"\r\n\
    goto :copy_new\r\n\
  )\r\n\
  ping -n 2 127.0.0.1 >NUL\r\n\
)\r\n\
:copy_new\r\n\
if not \"%MOVED_OLD%\"==\"1\" goto :fail\r\n\
copy /Y \"%STG%\" \"%CUR%\" >NUL 2>&1\r\n\
if errorlevel 1 (\r\n\
  move /Y \"%OLD%\" \"%CUR%\" >NUL 2>&1\r\n\
  goto :fail\r\n\
)\r\n\
del /F /Q \"%STG%\" >NUL 2>&1\r\n\
{reg_updates}{relaunch_cmd}\r\n\
del /F /Q \"%OLD%\" >NUL 2>&1\r\n\
:fail\r\n\
del /F /Q \"%~f0\" >NUL 2>&1\r\n"
    )
}

#[cfg(target_os = "windows")]
pub fn spawn_windows_self_updater(
    staged_exe: &Path,
    new_version: Option<&str>,
) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if !staged_exe.exists() {
        return Err("Staged update executable no longer exists on disk".into());
    }
    let mut header = [0u8; 2];
    File::open(staged_exe)
        .and_then(|mut f| f.read_exact(&mut header))
        .map_err(|_| "Staged update executable is unreadable or invalid".to_string())?;
    if &header != b"MZ" {
        return Err("Staged update executable failed PE header check".into());
    }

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

    let dir = updates_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Failed creating updates folder: {e}"))?;
    let script_path = dir.join(format!("aether-updater-{}.cmd", std::process::id()));
    let script = build_windows_updater_script(
        std::process::id(),
        &current_exe,
        staged_exe,
        needs_elevation,
        new_version,
    );
    fs::write(&script_path, script)
        .map_err(|e| format!("Failed writing self-updater script: {e}"))?;

    if !needs_elevation {
        if let Err(e) = std::process::Command::new("cmd.exe")
            .args(["/C", "call", &script_path.to_string_lossy()])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
        {
            let _ = fs::remove_file(&script_path);
            return Err(format!("Failed launching self-updater process: {e}"));
        }
    } else {
        let verb = HSTRING::from("runas");
        let file = HSTRING::from("cmd.exe");
        let params = HSTRING::from(format!("/C call \"{}\"", script_path.to_string_lossy()));
        let res = unsafe {
            ShellExecuteW(
                None,
                &verb,
                &file,
                &params,
                PCWSTR::null(),
                SW_HIDE,
            )
        };
        let code = res.0 as isize;
        if code <= 32 {
            let _ = fs::remove_file(&script_path);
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
    _new_version: Option<&str>,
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
        assert!(!is_allowed_release_url("http://github.com/test.exe"));
        assert!(!is_allowed_release_url("https://evil.example.com/test.exe"));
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
        assert!(verify_staged_binary(&tmp, Some("0000000000000000000000000000000000000000000000000000000000000000")).is_err());

        fs::write(&tmp, b"NOTMZ").unwrap();
        assert!(verify_staged_binary(&tmp, None).is_err());
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn build_windows_updater_script_includes_pid_wait_and_rollback() {
        let script = build_windows_updater_script(
            4242,
            Path::new(r"C:\Apps\aether-browser.exe"),
            Path::new(r"C:\Data\updates\aether-browser-2.2.3.exe"),
            false,
            Some("v2.2.3"),
        );
        assert!(script.contains("PID=4242"));
        assert!(script.contains("ping -n 2 127.0.0.1"));
        assert!(script.contains("move /Y \"%CUR%\" \"%OLD%\""));
        assert!(script.contains("copy /Y \"%STG%\" \"%CUR%\""));
        assert!(script.contains("move /Y \"%OLD%\" \"%CUR%\""));
        assert!(script.contains("start \"\" \"%CUR%\""));
        assert!(!script.contains("explorer.exe"));
        assert!(script.contains(
            r#"reg add "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\{8E9F4A17-B3A5-4F3C-9F3E-6B1D0A5E2110}_is1" /v DisplayVersion /t REG_SZ /d "2.2.3""#
        ));
    }

    #[test]
    fn build_windows_updater_script_elevated_relaunches_unelevated_and_updates_hklm() {
        let script = build_windows_updater_script(
            9001,
            Path::new(r"C:\Program Files\Aether Browser\aether-browser.exe"),
            Path::new(r"C:\Users\100%user\AppData\Local\AetherBrowser\updates\staged.exe"),
            true,
            Some("2.2.3"),
        );
        assert!(script.contains("explorer.exe \"%CUR%\""));
        assert!(!script.contains("start \"\" \"%CUR%\""));
        assert!(script.contains("100%%user"));
        assert!(script.contains(
            r#"reg add "HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall\{8E9F4A17-B3A5-4F3C-9F3E-6B1D0A5E2110}_is1" /v DisplayVersion /t REG_SZ /d "2.2.3""#
        ));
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

        // 2. Fetch / parse failure: strict rejects, non-strict falls back to None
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
        assert_eq!(nonstrict_fetch_err, Ok(None));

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
        let res = download_and_verify_update(&st, true, |_, _, _| {});
        assert!(res.is_err());
    }

    #[test]
    fn prefer_ipv4_sorts_v4_before_v6() {
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
        let v6_a = SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 443);
        let v4_a = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 443);
        let v6_b = SocketAddr::new(IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1)), 443);
        let v4_b = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(140, 82, 121, 4)), 443);

        let sorted = prefer_ipv4_addrs(vec![v6_a, v4_a, v6_b, v4_b]);
        assert_eq!(sorted, vec![v4_a, v4_b, v6_a, v6_b]);
    }

    #[test]
    fn parse_latest_tag_from_redirect_location_handles_full_and_relative_urls() {
        assert_eq!(
            parse_latest_tag_from_redirect_location(
                "https://github.com/MuharremDidici/aether-browser/releases/tag/v2.2.5"
            ).as_deref(),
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
            ).as_deref(),
            Some("v2.2.4")
        );
        assert_eq!(
            parse_latest_tag_from_redirect_location(
                "/MuharremDidici/aether-browser/releases/tag/2.2.5/"
            ).as_deref(),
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
        assert!(is_allowed_release_url(newer.release_url.as_deref().unwrap()));
        assert!(is_allowed_release_url(newer.download_url.as_deref().unwrap()));
        assert!(is_allowed_release_url(newer.sha256_url.as_deref().unwrap()));

        let same = build_web_fallback_state("2.2.5", "v2.2.5", 12345).unwrap();
        assert_eq!(same.status, "up-to-date");

        let older_tag = build_web_fallback_state("2.2.6", "v2.2.5", 12345).unwrap();
        assert_eq!(older_tag.status, "up-to-date");
    }
}
