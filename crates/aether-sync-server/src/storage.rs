//! Atomic disk persistence helpers, constant-time primitives, and on-disk record schemas.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use aether_core::secrets::{harden_path_user_only_acl, harden_path_user_only_acl_if_needed};
use aether_core::sync::{random_sync_root_key, zeroize_sync_bytes};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use uuid::Uuid;

pub(super) fn hex_encode(bytes: &[u8]) -> String {
    aether_core::crypto_util::hex_encode(bytes)
}

pub(super) fn ct_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

pub(super) fn now_millis_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn is_windows_reserved_name(seg: &str) -> bool {
    let base = seg.split('.').next().unwrap_or(seg);
    let upper = base.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CLOCK$"
            | "CONIN$"
            | "CONOUT$"
            | "COM0"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT0"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub(super) fn validate_path_segment(seg: &str) -> bool {
    seg.len() >= 4
        && seg.len() <= 128
        && seg != "."
        && seg != ".."
        && !is_windows_reserved_name(seg)
        && seg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub(super) fn write_bytes_atomic_sync(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_name = format!(
        ".{}.{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("data"),
        Uuid::new_v4().simple()
    );
    let tmp_path = path.with_file_name(tmp_name);
    let write_res = (|| -> std::io::Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        // Apply user-only ACL (protected NTFS DACL on Windows, 0o600 on Unix) before atomic rename.
        harden_path_user_only_acl(&tmp_path)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::PermissionDenied, e))?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

pub(super) fn write_json_atomic<T: Serialize>(path: &Path, val: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(val)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    write_bytes_atomic_sync(path, &bytes)
}

pub(super) fn load_or_init_pepper(data_dir: &Path) -> std::io::Result<[u8; 32]> {
    let secret_path = data_dir.join("server.secret");
    match fs::symlink_metadata(&secret_path) {
        Ok(meta) => {
            if !meta.file_type().is_file() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "server.secret must be a regular file",
                ));
            }
            let mut raw = fs::read(&secret_path)?;
            if raw.len() != 32 {
                zeroize_sync_bytes(&mut raw);
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "corrupt or truncated server.secret: expected 32 bytes, found {}",
                        raw.len()
                    ),
                ));
            }
            harden_path_user_only_acl_if_needed(&secret_path)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::PermissionDenied, e))?;
            let mut key = [0u8; 32];
            key.copy_from_slice(&raw);
            zeroize_sync_bytes(&mut raw);
            Ok(key)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let key = random_sync_root_key();
            write_bytes_atomic_sync(&secret_path, &*key)?;
            Ok(*key)
        }
        Err(e) => Err(e),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PairingMessage {
    pub(super) seq: u64,
    pub(super) sender_role: String,
    pub(super) payload_b64: String,
    pub(super) created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PairingRoomRecord {
    pub(super) room_id: String,
    pub(super) token_hmac: String,
    pub(super) failed_attempts: u32,
    pub(super) max_attempts: u32,
    pub(super) created_at_ms: u64,
    pub(super) expires_at_ms: u64,
    pub(super) locked: bool,
    pub(super) messages: Vec<PairingMessage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DeltaMeta {
    pub(super) seq: u64,
    pub(super) sha256: String,
    pub(super) bytes: usize,
    pub(super) created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SendTabRecord {
    pub(super) seq: u64,
    pub(super) id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) target_device_id: Option<String>,
    pub(super) payload: serde_json::Value,
    pub(super) created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct NamespaceMeta {
    pub(super) namespace_id: String,
    pub(super) auth_hmac: String,
    pub(super) head_seq: u64,
    pub(super) compacted_before_seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) checkpoint_etag: Option<String>,
    pub(super) checkpoint_bytes: usize,
    pub(super) send_tab_head_seq: u64,
    #[serde(default)]
    pub(super) updated_at_ms: u64,
    pub(super) deltas: BTreeMap<u64, DeltaMeta>,
    /// Legacy in-meta inbox retained for read migration only; never written back into `meta.json`.
    #[serde(default, skip_serializing)]
    pub(super) send_tab_inbox: Vec<SendTabRecord>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_path_segment_rejects_windows_reserved_and_special_chars() {
        for bad in [
            "ab",
            "CON",
            "prn",
            "AUX",
            "NUL",
            "COM1",
            "com9",
            "LPT0",
            "lpt4",
            "CLOCK$",
            "ns..1",
            "ns/1",
            "ns\\1",
            "ns 1",
            "ns:1",
            "ns.1",
        ] {
            assert!(!validate_path_segment(bad), "should reject {bad:?}");
        }
        assert!(validate_path_user_ok("ns_valid-1234"));
    }

    fn validate_path_user_ok(s: &str) -> bool {
        validate_path_segment(s)
    }

    #[test]
    fn load_or_init_pepper_fails_closed_on_corrupt_or_truncated_secret() {
        let dir = std::env::temp_dir().join(format!(
            "aether-sync-secret-test-{}",
            Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();

        let first = load_or_init_pepper(&dir).unwrap();
        assert_eq!(load_or_init_pepper(&dir).unwrap(), first);
        assert!(aether_core::secrets::is_path_user_only_acl_hardened(
            &dir.join("server.secret")
        ));

        // Corrupt/truncate secret -> MUST fail closed instead of regenerating and wiping HMACs.
        let secret_path = dir.join("server.secret");
        fs::write(&secret_path, b"short-corrupt").unwrap();
        let err = load_or_init_pepper(&dir).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(fs::read(&secret_path).unwrap(), b"short-corrupt");

        let _ = fs::remove_dir_all(&dir);
    }
}
