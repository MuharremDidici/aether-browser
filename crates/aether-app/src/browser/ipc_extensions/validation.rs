//! Path validation, picker token authorization, and directory containment for extensions.

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use uuid::Uuid;

pub(super) const PICKER_TOKEN_TTL: Duration = Duration::from_secs(300);

static PICKER_AUTHORIZED_PATHS: LazyLock<Mutex<HashMap<PathBuf, Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) fn authorize_picker_path_at(path: &Path, now: Instant) {
    if let Ok(canon) = std::fs::canonicalize(path) {
        if let Ok(mut map) = PICKER_AUTHORIZED_PATHS.lock() {
            map.retain(|_, &mut expires_at| expires_at > now);
            map.insert(canon, now + PICKER_TOKEN_TTL);
        }
    }
}

pub(super) fn authorize_picker_path(path: &Path) {
    authorize_picker_path_at(path, Instant::now());
}

fn consume_picker_authorization(canon: &Path, now: Instant) -> bool {
    let Ok(mut map) = PICKER_AUTHORIZED_PATHS.lock() else {
        return false;
    };
    map.retain(|_, &mut expires_at| expires_at > now);
    map.remove(canon).is_some_and(|exp| exp > now)
}

/// Rejects UNC shares, forward-slash network paths, Win32 device namespace paths (`\\.\`),
/// `\\?\GLOBALROOT\`, `\\?\UNC\`, `\\?\Volume{...}`, and any non-drive extended-length path.
pub(crate) fn is_unc_or_network_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    let norm = trimmed.replace('/', "\\");
    if norm.len() >= 2 && norm.starts_with("\\\\") {
        if let Some(rest) = norm.strip_prefix("\\\\?\\") {
            let rest_lower = rest.to_ascii_lowercase();
            if rest_lower.starts_with("unc\\")
                || rest_lower == "unc"
                || rest_lower.starts_with("globalroot\\")
                || rest_lower == "globalroot"
                || rest_lower.starts_with("volume{")
            {
                return true;
            }
            let bytes = rest.as_bytes();
            let is_drive = bytes.len() >= 3
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && bytes[2] == b'\\';
            return !is_drive;
        }
        return true;
    }
    false
}

/// Validates extension archive/unpacked source paths before installing from IPC:
/// rejects control characters, UNC/network/device paths, invalid extensions, and symlink escapes.
pub(crate) fn validate_extension_source_path(
    raw_path: &str,
    is_archive: bool,
    from_picker: bool,
) -> Result<PathBuf, String> {
    if raw_path.chars().any(char::is_control) {
        return Err("Extension path contains disallowed control characters".to_string());
    }
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err("Extension path is empty".to_string());
    }
    if is_unc_or_network_path(trimmed) {
        return Err("Refusing to install extension from a network/UNC or device path".to_string());
    }
    let path = Path::new(trimmed);
    let canon = std::fs::canonicalize(path)
        .map_err(|e| format!("Failed resolving canonical extension path '{trimmed}': {e}"))?;
    let canon_str = canon.to_string_lossy();
    if is_unc_or_network_path(&canon_str) {
        return Err(
            "Refusing to install extension resolving to a network/UNC or device path".to_string(),
        );
    }
    if !from_picker && !consume_picker_authorization(&canon, Instant::now()) {
        return Err(
            "Extension source path was not authorized by a recent native file/folder picker"
                .to_string(),
        );
    }
    if is_archive {
        if !canon.is_file() {
            return Err(format!(
                "Extension archive is not a file: {}",
                canon.display()
            ));
        }
        let ext = canon
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if ext != "zip" && ext != "crx" {
            return Err("Extension archive must have a .zip or .crx extension".to_string());
        }
    } else {
        if !canon.is_dir() {
            return Err(format!(
                "Unpacked extension path is not a directory: {}",
                canon.display()
            ));
        }
        let manifest_path = std::fs::canonicalize(canon.join("manifest.json"))
            .map_err(|e| format!("manifest.json missing or unreadable: {e}"))?;
        if !manifest_path.starts_with(&canon) || !manifest_path.is_file() {
            return Err("manifest.json resolves outside the extension directory".to_string());
        }
    }
    Ok(canon)
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    aether_core::crypto_util::hex_encode(&Sha256::digest(bytes))
}

pub(super) fn remove_dir_all_with_retry(path: &Path, context: &str) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    let mut last_err = String::new();
    for attempt in 0..3 {
        match std::fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(err) => {
                last_err = err.to_string();
                if attempt < 2 {
                    std::thread::sleep(Duration::from_millis(50 * (attempt + 1)));
                }
            }
        }
    }
    eprintln!(
        "[aether-extensions] warning: failed removing directory '{}' ({context}): {last_err}",
        path.display()
    );
    Err(format!(
        "Failed removing directory '{}' ({context}): {last_err}",
        path.display()
    ))
}

pub(crate) fn extensions_install_root(data_dir: &Path) -> PathBuf {
    data_dir.join("extensions")
}

pub(crate) fn sanitize_extension_id(raw: &str) -> String {
    let clean: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = clean.trim_matches('-');
    if trimmed.is_empty() {
        format!("ext-{}", Uuid::new_v4().simple())
    } else {
        let candidate: String = trimmed.chars().take(64).collect();
        if aether_core::extensions_pkg::is_windows_reserved_name(&candidate) {
            format!("ext-{}", candidate.chars().take(60).collect::<String>())
        } else {
            candidate
        }
    }
}

/// Verifies `candidate` resolves canonically inside `root` (refusing `root` itself or outside dirs).
pub(crate) fn is_path_strictly_inside_root(candidate: &Path, root: &Path) -> bool {
    let Ok(canon_root) = std::fs::canonicalize(root) else {
        return false;
    };
    let Ok(canon_cand) = std::fs::canonicalize(candidate) else {
        return false;
    };
    canon_cand != canon_root && canon_cand.starts_with(&canon_root)
}
