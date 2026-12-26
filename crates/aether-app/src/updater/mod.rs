//! Native GitHub Releases version checker, SHA-256 verified binary downloader,
//! and atomic Windows self-updater for Aether Browser.

mod apply;
mod authenticode;
mod network;
#[cfg(test)]
mod tests;

use aether_core::models::AppUpdateState;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[cfg(all(test, target_os = "windows"))]
pub use apply::resolve_system_explorer_exe;
#[cfg(test)]
pub use apply::{
    apply_staged_update_to_target, validate_native_apply_update_paths, validate_staged_path_in_dir,
};
#[cfg(test)]
pub(crate) use apply::{
    enforce_monotonic_version_floor, ensure_elevated_verification_satisfied,
    extract_version_from_release_filename, is_allowed_apply_target_exe, known_aether_install_paths,
    read_persisted_version_floor, verify_staged_sidecar_policy,
};
pub use apply::{run_native_apply_update, spawn_windows_self_updater};

#[cfg(test)]
pub(crate) use authenticode::compare_signer_thumbprints;
pub use authenticode::verify_authenticode_signature;

#[cfg(test)]
pub use network::is_allowed_release_redirect_url;
pub use network::parse_semver;
#[cfg(test)]
pub(crate) use network::{apply_proxy_to_builder, redact_url_userinfo};
use network::{build_download_agent, build_metadata_agent, get_with_validated_redirects};
#[cfg(test)]
pub use network::{
    build_web_fallback_state, is_newer_version, parse_github_release_json,
    parse_latest_tag_from_redirect_location, parse_sha256_sums, prefer_ipv4_addrs,
};
pub use network::{
    check_for_updates, is_allowed_release_url, resolve_host_port_ipv4_first,
    resolve_netloc_ipv4_first,
};

pub use crate::updater_signing::{
    active_release_signing_public_key, has_configured_release_signing_key,
    is_current_exe_authenticode_signed, is_release_signing_required, should_require_authenticode,
    verify_sha256_sums_detached_sig, verify_sha256_sums_signature_with_policy,
    Ed25519ReleaseVerifier,
};
/// Optional 32-byte Ed25519 release signing public key for `SHA256SUMS.txt.sig`.
#[cfg(test)]
pub use crate::updater_signing::{
    parse_ed25519_public_key_hex, verify_optional_sha256_sums_signature_with,
    RELEASE_SIGNING_ED25519_PUBLIC_KEY,
};

pub const MAX_UPDATE_BYTES: u64 = 150 * 1024 * 1024;
const MAX_API_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_SHA_FILE_BYTES: u64 = 256 * 1024;
const MAX_SIG_FILE_BYTES: u64 = 16 * 1024;
const RETRY_BACKOFF: Duration = Duration::from_millis(400);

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

pub fn updates_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("updates")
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
pub(super) fn format_win32_cmdline_arg(arg: &str) -> String {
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

/// Reads up to `max_bytes` from `path`, rejecting any file strictly larger than `max_bytes`.
pub(crate) fn read_bounded_file(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|e| format!("Failed opening '{}': {e}", path.display()))?;
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
    if (buf.len() as u64) > max_bytes {
        return Err(format!(
            "Sidecar file '{}' exceeds maximum allowed size ({max_bytes} bytes)",
            path.display()
        ));
    }
    Ok(buf)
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

pub fn verify_staged_binary(path: &Path, expected_sha256: Option<&str>) -> Result<bool, String> {
    let mut file = File::open(path).map_err(|e| format!("Failed to open downloaded file: {e}"))?;
    verify_open_staged_binary(&mut file, expected_sha256)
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

fn fetch_detached_sha256_sig(sig_url: &str, ua: &str) -> Result<Vec<u8>, String> {
    if !is_allowed_release_url(sig_url) {
        return Err("Blocked untrusted SHA256SUMS.txt.sig URL".into());
    }
    let agent = build_metadata_agent();
    let resp = get_with_validated_redirects(&agent, sig_url, ua, None, true)
        .map_err(|e| format!("Failed downloading SHA256SUMS.txt.sig: {e}"))?;
    let mut sig_bytes = Vec::new();
    resp.into_reader()
        .take(MAX_SIG_FILE_BYTES + 1)
        .read_to_end(&mut sig_bytes)
        .map_err(|e| format!("Failed reading SHA256SUMS.txt.sig: {e}"))?;
    if (sig_bytes.len() as u64) > MAX_SIG_FILE_BYTES {
        return Err(format!(
            "SHA256SUMS.txt.sig exceeds maximum allowed size ({MAX_SIG_FILE_BYTES} bytes)"
        ));
    }
    Ok(sig_bytes)
}

fn sums_sidecar_paths(staged_exe: &Path) -> (PathBuf, PathBuf) {
    let base = staged_exe.to_string_lossy();
    (
        PathBuf::from(format!("{base}.SHA256SUMS.txt")),
        PathBuf::from(format!("{base}.SHA256SUMS.txt.sig")),
    )
}

fn strip_sums_filename_prefix(raw: &str) -> &str {
    let trimmed = raw.trim().trim_start_matches('*').trim();
    trimmed
        .strip_prefix("./")
        .or_else(|| trimmed.strip_prefix(".\\"))
        .unwrap_or(trimmed)
}

pub(crate) fn sums_manifest_contains_hash(
    sums_text: &str,
    expected_sha256: &str,
    expected_filename: Option<&str>,
) -> bool {
    let target = expected_sha256.trim().to_ascii_lowercase();
    if target.len() != 64 || !target.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    let want_clean = expected_filename.map(strip_sums_filename_prefix);
    sums_text.lines().any(|line| {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            return false;
        }
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let Some(hash) = parts.next() else {
            return false;
        };
        if !hash.eq_ignore_ascii_case(&target) {
            return false;
        }
        let Some(want) = want_clean else {
            return true;
        };
        let Some(rest) = parts.next() else {
            return false;
        };
        let entry_name = strip_sums_filename_prefix(rest);
        if !entry_name.to_ascii_lowercase().ends_with(".exe") {
            return false;
        }
        #[cfg(target_os = "windows")]
        {
            entry_name.eq_ignore_ascii_case(want)
        }
        #[cfg(not(target_os = "windows"))]
        {
            entry_name == want
        }
    })
}

pub(crate) fn verify_signed_sums_sidecar(
    sums_bytes: &[u8],
    sig_bytes: &[u8],
    expected_sha256: &str,
    expected_filename: Option<&str>,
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
    if !sums_manifest_contains_hash(text, expected_sha256, expected_filename) {
        return Err(
            "Signed SHA256SUMS.txt does not authorize the staged binary SHA-256 and filename"
                .into(),
        );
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
                let mut raw = Vec::new();
                match response
                    .into_reader()
                    .take(MAX_SHA_FILE_BYTES + 1)
                    .read_to_end(&mut raw)
                {
                    Ok(_) => {
                        if (raw.len() as u64) > MAX_SHA_FILE_BYTES {
                            return Err(format!(
                                "SHA256SUMS.txt exceeds maximum allowed size ({MAX_SHA_FILE_BYTES} bytes)"
                            ));
                        }
                        let body = String::from_utf8(raw)
                            .map_err(|_| "SHA256SUMS.txt is not valid UTF-8".to_string())?;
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
                        let expected_sha = network::parse_sha256_sums(&body, asset_name)
                            .ok_or_else(|| {
                                format!("SHA256SUMS.txt does not contain checksum for {asset_name}")
                            })?;
                        if !sums_manifest_contains_hash(&body, &expected_sha, Some(asset_name)) {
                            return Err(format!(
                                "SHA256SUMS.txt entry for {asset_name} failed strict executable filename validation"
                            ));
                        }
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

fn sanitize_staged_exe_filename(asset_name: &str, latest_ver: &str) -> String {
    let cleaned: String = asset_name
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-' || *c == '_')
        .collect();
    if !cleaned.is_empty()
        && !cleaned.contains("..")
        && cleaned.to_ascii_lowercase().ends_with(".exe")
    {
        cleaned
    } else {
        format!("aether-browser-{latest_ver}.exe")
    }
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
    let persisted_floor = apply::read_persisted_version_floor(&dir);
    apply::enforce_monotonic_version_floor(
        &state.current_version,
        state.latest_version.as_deref(),
        persisted_floor.as_deref(),
        Some(asset_name),
    )?;
    fs::create_dir_all(&dir).map_err(|e| format!("Failed creating updates directory: {e}"))?;

    // Save under sanitized asset filename so canon_staged.file_name() matches SHA256SUMS.txt.
    let staged_filename = sanitize_staged_exe_filename(asset_name, &latest_ver);
    let part_path = dir.join(format!("{staged_filename}.part"));
    let final_path = dir.join(&staged_filename);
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
        if let Err(err) = fs::write(&sums_path, &sums_bytes) {
            eprintln!(
                "[aether-updater] warning: failed writing sidecar '{}': {err}",
                sums_path.display()
            );
        }
        if let Some(sig_bytes) = sig_bytes_opt {
            if let Err(err) = fs::write(&sig_path, &sig_bytes) {
                eprintln!(
                    "[aether-updater] warning: failed writing signature sidecar '{}': {err}",
                    sig_path.display()
                );
            }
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
