//! Atomic `.aethersync` bundle I/O and DPAPI-encrypted `sync.state.json` persistence.

use std::fs;
use std::io::Read;
use std::path::Path;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use zeroize::Zeroizing;

use crate::secrets::{
    decrypt_secret, decrypt_secret_bytes_with_entropy, encrypt_secret,
    encrypt_secret_bytes_with_entropy,
};
use crate::storage::write_bytes_atomic;

use super::crypto::parse_and_validate_envelope_bytes;
use super::types::{SyncEnvelope, SyncLocalState};
use super::{MAX_SYNC_BUNDLE_BYTES, SYNC_KEY_LEN, SYNC_STATE_MAGIC_PREFIX};

const SYNC_STATE_DPAPI_ENTROPY: &[u8] = b"aether-sync:state-v1";

/// Atomically writes a `SyncEnvelope` `.aethersync` file to disk.
pub fn write_sync_bundle_atomic(path: &Path, env: &SyncEnvelope) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(env)
        .map_err(|e| format!("Failed to serialize sync bundle: {e}"))?;
    if bytes.len() > MAX_SYNC_BUNDLE_BYTES {
        return Err(format!(
            "Sync bundle exceeds maximum allowed size of {MAX_SYNC_BUNDLE_BYTES} bytes"
        ));
    }
    write_bytes_atomic(path, &bytes)
        .map_err(|e| format!("Failed to write sync bundle atomically: {e}"))
}

/// Reads and validates a `.aethersync` bundle file bounded to `MAX_SYNC_BUNDLE_BYTES`.
pub fn read_sync_bundle_file(path: &Path) -> Result<SyncEnvelope, String> {
    let meta = fs::metadata(path).map_err(|e| format!("Failed to read sync bundle: {e}"))?;
    if meta.len() > MAX_SYNC_BUNDLE_BYTES as u64 {
        return Err(format!(
            "Sync bundle exceeds maximum allowed size of {MAX_SYNC_BUNDLE_BYTES} bytes"
        ));
    }
    let file = fs::File::open(path).map_err(|e| format!("Failed to open sync bundle: {e}"))?;
    let mut bytes = Vec::new();
    file.take((MAX_SYNC_BUNDLE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Failed to read sync bundle bytes: {e}"))?;
    parse_and_validate_envelope_bytes(&bytes)
}

/// Loads `sync.state.json` from `data_dir`, decrypting DPAPI-protected payloads and
/// transparently migrating legacy plaintext JSON files to encrypted storage on disk.
/// Returns default state if missing or corrupt.
pub fn load_sync_state(data_dir: &Path) -> SyncLocalState {
    let path = data_dir.join("sync.state.json");
    let Ok(raw) = fs::read_to_string(&path) else {
        return SyncLocalState::default();
    };
    let trimmed = raw.trim();
    if let Some(b64_payload) = trimmed.strip_prefix(SYNC_STATE_MAGIC_PREFIX) {
        let Ok(sealed_bytes) = B64.decode(b64_payload.trim()) else {
            return SyncLocalState::default();
        };
        let Ok(sealed_str) = std::str::from_utf8(&sealed_bytes) else {
            return SyncLocalState::default();
        };
        let Ok(plain_bytes) =
            decrypt_secret_bytes_with_entropy(sealed_str, SYNC_STATE_DPAPI_ENTROPY)
                .map(Zeroizing::new)
        else {
            return SyncLocalState::default();
        };
        return serde_json::from_slice(&plain_bytes).unwrap_or_default();
    }
    if trimmed.starts_with('{') {
        if let Ok(state) = serde_json::from_str::<SyncLocalState>(trimmed) {
            let _ = save_sync_state(data_dir, &state);
            return state;
        }
    }
    SyncLocalState::default()
}

/// Atomically persists DPAPI-encrypted `sync.state.json` (`AETHERSYNCSTATE1:<base64>`) to `data_dir`.
pub fn save_sync_state(data_dir: &Path, state: &SyncLocalState) -> Result<(), String> {
    let path = data_dir.join("sync.state.json");
    let json_bytes = Zeroizing::new(
        serde_json::to_vec_pretty(state)
            .map_err(|e| format!("Failed to serialize sync state: {e}"))?,
    );
    let sealed = Zeroizing::new(encrypt_secret_bytes_with_entropy(
        &json_bytes,
        SYNC_STATE_DPAPI_ENTROPY,
    )?);
    let payload = Zeroizing::new(format!(
        "{SYNC_STATE_MAGIC_PREFIX}{}",
        B64.encode(sealed.as_bytes())
    ));
    write_bytes_atomic(&path, payload.as_bytes())
        .map_err(|e| format!("Failed to persist sync state: {e}"))
}

/// Overwrites and deletes `sync.state.json` from `data_dir`.
pub fn wipe_sync_state_file(data_dir: &Path) {
    let path = data_dir.join("sync.state.json");
    if let Ok(meta) = fs::metadata(&path) {
        let len = (meta.len() as usize).min(1024 * 1024);
        if len > 0 {
            let zeros = vec![0u8; len];
            let _ = fs::write(&path, zeros);
        }
    }
    let _ = fs::remove_file(path);
}

/// Seals a 32-byte `sync_root_key` with Windows DPAPI (`dpapi:v1:`) for local `sync.state.json`.
pub fn seal_root_key_dpapi(root_key: &[u8; SYNC_KEY_LEN]) -> Result<String, String> {
    let hex_key = Zeroizing::new(hex_encode_bytes(root_key));
    encrypt_secret(&hex_key)
}

/// Unseals a DPAPI-protected `sync_root_key` from `sync.state.json`.
pub fn unseal_root_key_dpapi(stored: &str) -> Result<Zeroizing<[u8; SYNC_KEY_LEN]>, String> {
    let hex_key = Zeroizing::new(decrypt_secret(stored)?);
    hex_decode_32(&hex_key)
}

/// Seals a BYOS bearer token with Windows DPAPI (`dpapi:v1:`).
pub fn seal_bearer_token_dpapi(token: &str) -> Result<String, String> {
    encrypt_secret(token)
}

/// Unseals a DPAPI-protected BYOS bearer token.
pub fn unseal_bearer_token_dpapi(stored: &str) -> Result<Zeroizing<String>, String> {
    Ok(Zeroizing::new(decrypt_secret(stored)?))
}

pub(super) fn hex_encode_bytes(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn hex_decode_32(hex_str: &str) -> Result<Zeroizing<[u8; 32]>, String> {
    let trimmed = hex_str.trim();
    if trimmed.len() != 64 {
        return Err("Invalid 32-byte hex key length".to_string());
    }
    let mut out = Zeroizing::new([0u8; 32]);
    for i in 0..32 {
        out[i] = u8::from_str_radix(&trimmed[i * 2..i * 2 + 2], 16)
            .map_err(|_| "Invalid hex character in stored sync key".to_string())?;
    }
    Ok(out)
}
