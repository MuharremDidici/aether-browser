//! Atomic disk persistence helpers, constant-time primitives, and on-disk record schemas.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;

pub(super) fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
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

pub(super) fn validate_path_segment(seg: &str) -> bool {
    seg.len() >= 4
        && seg.len() <= 128
        && seg != "."
        && seg != ".."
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
    if let Ok(raw) = fs::read(&secret_path) {
        if raw.len() == 32 {
            let mut key = [0u8; 32];
            key.copy_from_slice(&raw);
            return Ok(key);
        }
    }
    let mut key = [0u8; 32];
    let mut rng_bytes = [0u8; 32];
    let u1 = Uuid::new_v4();
    let u2 = Uuid::new_v4();
    rng_bytes[..16].copy_from_slice(u1.as_bytes());
    rng_bytes[16..].copy_from_slice(u2.as_bytes());
    let digest = Sha256::digest(rng_bytes);
    key.copy_from_slice(&digest);
    write_bytes_atomic_sync(&secret_path, &key)?;
    Ok(key)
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
    pub(super) deltas: BTreeMap<u64, DeltaMeta>,
    /// Legacy in-meta inbox retained for read migration only; never written back into `meta.json`.
    #[serde(default, skip_serializing)]
    pub(super) send_tab_inbox: Vec<SendTabRecord>,
}
