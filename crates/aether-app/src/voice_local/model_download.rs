//! Pinned Whisper GGML model download, atomic replacement, and SHA-256 verification.

use super::{
    MAX_DOWNLOAD_REDIRECTS, MAX_VOICE_MODEL_BYTES, PINNED_MODEL_SHA256, PINNED_MODEL_URL_PREFIX,
};
use aether_core::sync::constant_time_eq;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use uuid::Uuid;

pub(super) fn pinned_model_sha256(model_id: &str) -> Option<&'static str> {
    PINNED_MODEL_SHA256
        .iter()
        .find(|(id, _)| *id == model_id)
        .map(|(_, digest)| *digest)
}

/// Verifies that `path` is a regular non-symlink file whose streaming SHA-256 matches
/// `expected_sha256_hex` in constant time.
pub(super) fn verify_regular_file_sha256(
    path: &Path,
    expected_sha256_hex: &str,
    label: &str,
) -> Result<(), String> {
    use sha2::{Digest, Sha256};

    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("Failed inspecting {label} '{}': {e}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(format!(
            "Refusing symlink or non-regular file for {label}: {}",
            path.display()
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        #[cfg(all(target_os = "linux", any(target_arch = "arm", target_arch = "aarch64")))]
        opts.custom_flags(0o0100000); // O_NOFOLLOW (Linux arm/aarch64)
        #[cfg(all(
            target_os = "linux",
            not(any(target_arch = "arm", target_arch = "aarch64"))
        ))]
        opts.custom_flags(0o0400000); // O_NOFOLLOW (Linux x86/x86_64/etc.)
        #[cfg(any(
            target_os = "macos",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd"
        ))]
        opts.custom_flags(0x0100); // O_NOFOLLOW (macOS/BSD)
    }
    let mut file = opts
        .open(path)
        .map_err(|e| format!("Failed opening {label} '{}': {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Failed reading {label} '{}': {e}", path.display()))?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > MAX_VOICE_MODEL_BYTES {
            return Err(format!("{label} exceeds maximum permitted size"));
        }
        hasher.update(&buf[..n]);
    }
    if total == 0 {
        return Err(format!("{label} file is empty"));
    }
    let digest = hasher.finalize();
    let mut actual_hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(actual_hex, "{b:02x}");
    }
    let expected_lower = expected_sha256_hex.trim().to_ascii_lowercase();
    if !constant_time_eq(actual_hex.as_bytes(), expected_lower.as_bytes()) {
        return Err(format!(
            "SHA-256 verification failed for {label}: expected {expected_lower}, got {actual_hex}"
        ));
    }
    Ok(())
}

/// Optional build-time pinned SHA-256 digest for bundled `whisper-cli`.
pub(super) fn optional_pinned_whisper_binary_sha256() -> Option<&'static str> {
    option_env!("AETHER_WHISPER_CLI_SHA256").filter(|s| s.trim().len() == 64)
}

#[cfg(test)]
pub(super) fn verify_model_sha256(model_id: &str, bytes: &[u8]) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let Some(expected_hex) = pinned_model_sha256(model_id) else {
        return Err(format!(
            "No pinned SHA-256 digest registered for Whisper model '{model_id}'"
        ));
    };
    let digest = Sha256::digest(bytes);
    let mut actual_hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(actual_hex, "{b:02x}");
    }
    if !constant_time_eq(actual_hex.as_bytes(), expected_hex.as_bytes()) {
        return Err(format!(
            "SHA-256 verification failed for '{model_id}': expected {expected_hex}, got {actual_hex}"
        ));
    }
    Ok(())
}

/// Removes a staged `.tmp` model file on drop unless disarmed after atomic rename.
struct TempModelFileGuard {
    path: PathBuf,
    armed: bool,
}

impl TempModelFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempModelFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn replace_file_atomic(tmp_path: &Path, dst_path: &Path) -> Result<(), String> {
    aether_core::storage::replace_file_atomic(tmp_path, dst_path)
        .map_err(|e| format!("Atomic file replace failed: {e}"))
}

/// Streams a model response directly to a same-directory `.tmp` file in 64 KiB chunks while
/// incrementally computing SHA-256, enforcing `max_bytes`, and atomically renaming to
/// `model_path` ONLY after the pinned SHA-256 digest matches.
pub(super) fn stream_and_verify_model_to_path_cancellable<R: Read, F: Fn() -> bool>(
    mut reader: R,
    model_id: &str,
    expected_sha256_hex: &str,
    model_path: &Path,
    max_bytes: u64,
    is_cancelled: F,
) -> Result<(), String> {
    use sha2::{Digest, Sha256};

    if is_cancelled() {
        return Err("Model download cancelled".to_string());
    }
    let parent = model_path
        .parent()
        .ok_or_else(|| "Model path has no parent directory".to_string())?;
    fs::create_dir_all(parent)
        .map_err(|e| format!("Failed creating local Whisper models directory: {e}"))?;

    let tmp_path = parent.join(format!(".{model_id}.{}.tmp", Uuid::new_v4().simple()));
    let mut tmp_guard = TempModelFileGuard::new(tmp_path.clone());

    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts
        .open(&tmp_path)
        .map_err(|e| format!("Failed creating temporary model file: {e}"))?;

    let mut hasher = Sha256::new();
    let mut total_bytes: u64 = 0;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        if is_cancelled() {
            return Err("Model download cancelled".to_string());
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Failed reading model stream: {e}"))?;
        if n == 0 {
            break;
        }
        total_bytes = total_bytes
            .checked_add(n as u64)
            .ok_or_else(|| "Model file size overflow".to_string())?;
        if total_bytes > max_bytes {
            return Err(format!(
                "Model file exceeds the {} MiB hard cap",
                MAX_VOICE_MODEL_BYTES / (1024 * 1024)
            ));
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])
            .map_err(|e| format!("Failed writing temporary model file: {e}"))?;
    }
    if is_cancelled() {
        return Err("Model download cancelled".to_string());
    }
    if total_bytes == 0 {
        return Err("Downloaded model file was empty".to_string());
    }
    file.sync_all()
        .map_err(|e| format!("Failed flushing temporary model file: {e}"))?;
    drop(file);

    let digest = hasher.finalize();
    let mut actual_hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(actual_hex, "{b:02x}");
    }
    let expected_lower = expected_sha256_hex.trim().to_ascii_lowercase();
    if !constant_time_eq(actual_hex.as_bytes(), expected_lower.as_bytes()) {
        return Err(format!(
            "SHA-256 verification failed for '{model_id}': expected {expected_lower}, got {actual_hex}"
        ));
    }
    if is_cancelled() {
        return Err("Model download cancelled".to_string());
    }

    replace_file_atomic(&tmp_path, model_path)?;
    tmp_guard.disarm();
    Ok(())
}

#[cfg(test)]
pub(super) fn stream_and_verify_model_to_path<R: Read>(
    reader: R,
    model_id: &str,
    expected_sha256_hex: &str,
    model_path: &Path,
    max_bytes: u64,
) -> Result<(), String> {
    stream_and_verify_model_to_path_cancellable(
        reader,
        model_id,
        expected_sha256_hex,
        model_path,
        max_bytes,
        || false,
    )
}

pub(super) fn is_allowed_model_download_url(raw: &str) -> bool {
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
    host == "huggingface.co" || host.ends_with(".huggingface.co") || host.ends_with(".hf.co")
}

pub(super) fn build_model_download_agent_with_proxy(
    proxy_url: Option<&str>,
) -> Result<ureq::Agent, String> {
    let mut builder = ureq::AgentBuilder::new()
        .redirects(0)
        .max_idle_connections(0)
        .max_idle_connections_per_host(0)
        .timeout_connect(Duration::from_secs(12))
        .timeout_read(Duration::from_secs(30))
        .timeout(Duration::from_secs(300));
    if let Some(raw_proxy) = proxy_url {
        let trimmed = raw_proxy.trim();
        if trimmed.is_empty() {
            return Err(
                "Configured proxy URL is empty; refusing direct clearnet download".to_string(),
            );
        }
        let proxy = ureq::Proxy::new(trimmed).map_err(|e| {
            format!("Invalid configured proxy URL; refusing direct clearnet fallback: {e}")
        })?;
        return Ok(builder.proxy(proxy).build());
    }
    builder = builder.resolver(crate::translator::SsrfSafePublicResolver);
    Ok(builder.build())
}

fn build_model_download_agent() -> Result<ureq::Agent, String> {
    let proxy_url = crate::translator::active_proxy_url();
    build_model_download_agent_with_proxy(proxy_url.as_deref())
}

pub(super) fn download_pinned_model_to_path_cancellable<F: Fn() -> bool>(
    model_id: &'static str,
    model_path: &Path,
    is_cancelled: F,
) -> Result<(), String> {
    if is_cancelled() {
        return Err("Model download cancelled".to_string());
    }
    let Some(expected_sha256) = pinned_model_sha256(model_id) else {
        return Err(format!(
            "No pinned SHA-256 digest registered for Whisper model '{model_id}'"
        ));
    };
    let agent = build_model_download_agent()?;
    let initial_url = format!("{PINNED_MODEL_URL_PREFIX}{model_id}");
    let mut current_url =
        url::Url::parse(&initial_url).map_err(|e| format!("Invalid model URL: {e}"))?;
    if !is_allowed_model_download_url(current_url.as_str()) {
        return Err("Blocked untrusted Whisper model download URL".to_string());
    }

    let resp = (|| -> Result<ureq::Response, String> {
        for _hop in 0..=MAX_DOWNLOAD_REDIRECTS {
            if is_cancelled() {
                return Err("Model download cancelled".to_string());
            }
            let resp = agent
                .get(current_url.as_str())
                .set(
                    "User-Agent",
                    concat!(
                        "AetherBrowser/",
                        env!("CARGO_PKG_VERSION"),
                        " (LocalWhisper)"
                    ),
                )
                .set("Accept-Encoding", "identity")
                .call()
                .map_err(|e| format!("Download request failed: {e}"))?;
            if matches!(resp.status(), 301 | 302 | 303 | 307 | 308) {
                let loc = resp
                    .header("Location")
                    .ok_or_else(|| "Redirect missing Location header".to_string())?;
                let next_url = current_url
                    .join(loc)
                    .map_err(|e| format!("Invalid redirect URL: {e}"))?;
                if !is_allowed_model_download_url(next_url.as_str()) {
                    return Err(
                        "Blocked untrusted redirect host while downloading model".to_string()
                    );
                }
                current_url = next_url;
                continue;
            }
            if !(200..300).contains(&resp.status()) {
                return Err(format!("Unexpected HTTP status {}", resp.status()));
            }
            return Ok(resp);
        }
        Err("Too many redirects while downloading local Whisper model".to_string())
    })()?;

    if let Some(len_hdr) = resp.header("Content-Length") {
        if let Ok(len) = len_hdr.trim().parse::<u64>() {
            if len > MAX_VOICE_MODEL_BYTES {
                return Err(format!(
                    "Model file exceeds the {} MiB hard cap",
                    MAX_VOICE_MODEL_BYTES / (1024 * 1024)
                ));
            }
        }
    }

    stream_and_verify_model_to_path_cancellable(
        resp.into_reader(),
        model_id,
        expected_sha256,
        model_path,
        MAX_VOICE_MODEL_BYTES,
        is_cancelled,
    )
}
