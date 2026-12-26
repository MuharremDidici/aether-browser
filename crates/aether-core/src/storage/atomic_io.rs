use crate::secrets::harden_path_user_only_acl;
use serde::{de::DeserializeOwned, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;
use uuid::Uuid;

pub(crate) fn backup_corrupt_file(path: &Path) {
    let bak_path = PathBuf::from(format!("{}.corrupt.bak", path.to_string_lossy()));
    let _ = fs::remove_file(&bak_path);
    if fs::rename(path, &bak_path).is_err() {
        let _ = fs::copy(path, &bak_path);
    }
    if bak_path.exists() {
        if let Err(err) = harden_sensitive_file(&bak_path) {
            eprintln!(
                "[aether-storage] warning: could not harden ACL on {}: {err}",
                bak_path.display()
            );
        }
    }
}

pub(crate) fn read_json_inner<T: DeserializeOwned>(path: &Path, allow_backup: bool) -> Option<T> {
    let raw = fs::read_to_string(path).ok()?;
    match serde_json::from_str(&raw) {
        Ok(val) => Some(val),
        Err(_) => {
            if allow_backup && !raw.trim().is_empty() {
                backup_corrupt_file(path);
            }
            None
        }
    }
}

#[cfg(windows)]
fn move_file_replace_atomic_win32(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(
            lp_existing_file_name: *const u16,
            lp_new_file_name: *const u16,
            dw_flags: u32,
        ) -> i32;
    }

    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_SHARING_VIOLATION: i32 = 32;

    fn encode_wide(os: &OsStr) -> Vec<u16> {
        os.encode_wide().chain(std::iter::once(0)).collect()
    }

    let tmp_w = encode_wide(tmp.as_os_str());
    let dest_w = encode_wide(dest.as_os_str());
    for attempt in 0..4 {
        // SAFETY: Both buffers are NUL-terminated UTF-16 paths valid for this call.
        let ok = unsafe {
            MoveFileExW(
                tmp_w.as_ptr(),
                dest_w.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok != 0 {
            return Ok(());
        }
        let err = std::io::Error::last_os_error();
        let code = err.raw_os_error().unwrap_or_default();
        if attempt < 3 && (code == ERROR_ACCESS_DENIED || code == ERROR_SHARING_VIOLATION) {
            thread::sleep(Duration::from_millis(15));
            continue;
        }
        return Err(err);
    }
    Err(std::io::Error::other("MoveFileExW retries exhausted"))
}

pub(crate) fn is_sensitive_filename(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    name.eq_ignore_ascii_case("vault.enc.json")
        || name.eq_ignore_ascii_case("vault.enc.json.bak")
        || name.eq_ignore_ascii_case("vault.enc.json.pre-sync.bak")
        || name.eq_ignore_ascii_case("vault.hello.json")
        || name.eq_ignore_ascii_case("vault.lockout.json")
        || name.eq_ignore_ascii_case("vault.lockout.key")
        || name.eq_ignore_ascii_case("vault.devicekey.json")
        || name.eq_ignore_ascii_case("sync.state.json")
        || name.eq_ignore_ascii_case("sync_tier.json")
        || name.eq_ignore_ascii_case("sync_v2_byoc.json")
        || name.eq_ignore_ascii_case("settings.json")
        || name.eq_ignore_ascii_case("profiles.json")
        || name.eq_ignore_ascii_case("extensions.json")
        || name.eq_ignore_ascii_case("mcp-bridge.json")
        || name.eq_ignore_ascii_case("ai_key_origins.json")
        || name.eq_ignore_ascii_case("pilot_memory.json")
        || name.eq_ignore_ascii_case("pilot_rag_index.json")
        || lower.ends_with(".corrupt.bak")
        || lower.ends_with(".aethersync")
        || lower.ends_with(".v2bak")
}

/// Atomically replaces `dest` with `tmp` on the same volume (`MoveFileExW` with
/// `MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH` and transient sharing-violation retry
/// on Windows; `rename` + parent dir `fsync` on Unix).
pub fn replace_file_atomic(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        move_file_replace_atomic_win32(tmp, dest)
    }
    #[cfg(not(windows))]
    {
        fs::rename(tmp, dest)?;
        #[cfg(unix)]
        {
            let parent = dest
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            if let Ok(dir) = fs::File::open(parent) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    }
}

/// Applies user-only ACL hardening (`harden_path_user_only_acl`) to a sensitive persisted file.
pub fn harden_sensitive_file(path: &Path) -> Result<(), String> {
    harden_path_user_only_acl(path)
}

/// Atomically writes `bytes` to `path` via a synced temp file (`create_new`, `0o600` on Unix)
/// + OS atomic replace (`MoveFileExW` on Windows, `rename` + parent dir `fsync` on Unix),
///   and hardens user-only ACLs on sensitive files if not already hardened.
pub fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!("{e}.{}.tmp", Uuid::new_v4()))
        .unwrap_or_else(|| format!("{}.tmp", Uuid::new_v4()));
    let tmp = path.with_extension(ext);

    let sensitive = is_sensitive_filename(path);
    let write_res = (|| -> std::io::Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if sensitive {
            // Harden ACL on the temp file BEFORE atomic rename and fail closed on error
            // so sensitive files are never briefly exposed at their final path.
            harden_path_user_only_acl(&tmp)
                .map_err(|err| std::io::Error::new(std::io::ErrorKind::PermissionDenied, err))?;
        }
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }

    if let Err(err) = replace_file_atomic(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

pub(crate) fn write_string_atomic(path: &Path, serialized: &str) -> std::io::Result<()> {
    write_bytes_atomic(path, serialized.as_bytes())
}

pub fn write_json_atomic<T: Serialize>(path: &Path, data: &T) -> std::io::Result<()> {
    let serialized = serde_json::to_string_pretty(data)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    write_string_atomic(path, &serialized)
}

#[cfg(test)]
mod tests {
    use super::is_sensitive_filename;
    use std::path::Path;

    #[test]
    fn sensitive_filenames_cover_mcp_pilot_and_v2bak() {
        for name in [
            "mcp-bridge.json",
            "MCP-BRIDGE.JSON",
            "ai_key_origins.json",
            "AI_KEY_ORIGINS.JSON",
            "pilot_memory.json",
            "pilot_rag_index.json",
            "vault.enc.json.bak",
            "vault.enc.json.pre-sync.bak",
            "settings.json.corrupt.bak",
            "VAULT.ENC.JSON.CORRUPT.BAK",
            "vault.enc.json.v2bak",
            "backup.V2BAK",
            "profile.aethersync",
        ] {
            assert!(
                is_sensitive_filename(Path::new(name)),
                "expected {name} to be marked sensitive"
            );
        }
        assert!(!is_sensitive_filename(Path::new("history.json")));
        assert!(!is_sensitive_filename(Path::new("notes.txt")));
    }
}
