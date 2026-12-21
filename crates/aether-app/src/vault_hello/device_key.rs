//! Device-bound key wrapping (`vault.devicekey.json`) for passwordless `device-seamless` mode.
//!
//! Uses Windows DPAPI (`encrypt_secret_bytes_with_entropy` / `decrypt_secret_bytes_with_entropy`)
//! with deterministic entropy bound to both the vault's KDF salt and the canonical profile
//! directory: `SHA-256("aether-vault:device-key-v1:" || vault_salt || canonical_profile_dir)`.
//!
//! // TODO(security): Integrate OS Keyring (macOS Keychain / Linux Secret Service) for non-Windows device-seamless key wrapping.

use super::{hex_encode, sha256_bytes, ZeroizedKey};
use aether_core::models::now_millis;
use aether_core::secrets::{
    decrypt_secret_bytes_with_entropy, encrypt_secret_bytes_with_entropy, zeroize_bytes,
};
use aether_core::storage::{harden_sensitive_file, write_bytes_atomic};
use aether_core::sync::constant_time_eq;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

pub const VAULT_DEVICE_KEY_FILE: &str = "vault.devicekey.json";
pub const PROTECTION_MODE_NONE: &str = "none";
pub const PROTECTION_MODE_DEVICE_SEAMLESS: &str = "device-seamless";
pub const PROTECTION_MODE_DEVICE_HELLO: &str = "device-hello";
pub const PROTECTION_MODE_MASTER_PASSWORD: &str = "master-password";

const DEVICE_KEY_CONTEXT_PREFIX: &[u8] = b"aether-vault:device-key-v1:";
const DEVICE_KEY_PAYLOAD_MAGIC: &[u8; 16] = b"AETHER-DEVKEY-V1";
const DEVICE_KEY_PAYLOAD_LEN: usize = 16 + 32 + 32; // 80 bytes
const DEVICE_KEY_RECORD_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VaultDeviceKeyRecord {
    pub version: u32,
    pub mode: String,
    pub vault_salt_sha256: String,
    pub sealed_key: String,
    pub created_at: u64,
    #[serde(default)]
    pub require_verify_on_reveal: bool,
}

pub fn device_key_file_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(VAULT_DEVICE_KEY_FILE)
}

/// Computes deterministic DPAPI optional entropy bound to both the vault's KDF salt and
/// the canonicalized profile directory:
/// `SHA-256("aether-vault:device-key-v1:" || vault_salt || canonical_profile_dir)`.
pub fn compute_device_key_entropy(vault_salt: &[u8], profile_dir: &Path) -> [u8; 32] {
    let canonical = profile_dir
        .canonicalize()
        .unwrap_or_else(|_| profile_dir.to_path_buf());
    let canonical_utf8 = canonical.to_string_lossy();
    let mut hasher = Sha256::new();
    hasher.update(DEVICE_KEY_CONTEXT_PREFIX);
    hasher.update(vault_salt);
    hasher.update(canonical_utf8.as_bytes());
    hasher.finalize().into()
}

/// Parses and validates a `vault.devicekey.json` v1 record string.
pub fn parse_device_key_record(raw: &str) -> Option<VaultDeviceKeyRecord> {
    let record = serde_json::from_str::<VaultDeviceKeyRecord>(raw).ok()?;
    if record.version != DEVICE_KEY_RECORD_VERSION
        || record.mode != PROTECTION_MODE_DEVICE_SEAMLESS
        || record.vault_salt_sha256.is_empty()
        || record.sealed_key.is_empty()
    {
        return None;
    }
    Some(record)
}

pub fn read_device_key_record(profile_dir: &Path) -> Option<VaultDeviceKeyRecord> {
    let raw = fs::read_to_string(device_key_file_path(profile_dir)).ok()?;
    parse_device_key_record(&raw)
}

pub fn is_device_key_enrolled(profile_dir: &Path, vault_salt: Option<&[u8]>) -> bool {
    let Some(record) = read_device_key_record(profile_dir) else {
        return false;
    };
    let Some(salt) = vault_salt else {
        return false;
    };
    let expected = hex_encode(&sha256_bytes(salt));
    constant_time_eq(record.vault_salt_sha256.as_bytes(), expected.as_bytes())
}

pub fn require_verify_on_reveal(profile_dir: &Path) -> bool {
    read_device_key_record(profile_dir).is_some_and(|r| r.require_verify_on_reveal)
}

fn persist_device_key_record(
    profile_dir: &Path,
    record: &VaultDeviceKeyRecord,
) -> Result<(), String> {
    let path = device_key_file_path(profile_dir);
    let json_bytes = serde_json::to_vec_pretty(record)
        .map_err(|e| format!("Failed to serialize vault.devicekey.json: {e}"))?;
    write_bytes_atomic(&path, &json_bytes)
        .map_err(|e| format!("Failed to atomically persist vault.devicekey.json: {e}"))?;
    if let Err(err) = harden_sensitive_file(&path) {
        eprintln!(
            "[aether-vault] warning: could not harden ACL on {}: {err}",
            path.display()
        );
    }
    Ok(())
}

/// Seals a 32-byte vault key into `vault.devicekey.json` using DPAPI + salt/profile entropy.
/// Payload layout (80B): `b"AETHER-DEVKEY-V1" (16B) || vault_salt_sha256 (32B) || vault_key (32B)`.
pub fn seal_device_key(
    profile_dir: &Path,
    vault_salt: &[u8],
    vault_key: &[u8; 32],
    require_verify_on_reveal: bool,
) -> Result<(), String> {
    if vault_salt.len() < 16 {
        return Err("Vault salt is too short for device key binding".to_string());
    }
    let salt_hash = sha256_bytes(vault_salt);
    let salt_hash_hex = hex_encode(&salt_hash);

    let mut payload = [0u8; DEVICE_KEY_PAYLOAD_LEN];
    payload[..16].copy_from_slice(DEVICE_KEY_PAYLOAD_MAGIC);
    payload[16..48].copy_from_slice(&salt_hash);
    payload[48..80].copy_from_slice(vault_key);

    let mut entropy = compute_device_key_entropy(vault_salt, profile_dir);
    let sealed_res = encrypt_secret_bytes_with_entropy(&payload, &entropy);
    zeroize_bytes(&mut payload);
    zeroize_bytes(&mut entropy);
    let sealed_key = sealed_res?;

    let record = VaultDeviceKeyRecord {
        version: DEVICE_KEY_RECORD_VERSION,
        mode: PROTECTION_MODE_DEVICE_SEAMLESS.to_string(),
        vault_salt_sha256: salt_hash_hex,
        sealed_key,
        created_at: now_millis(),
        require_verify_on_reveal,
    };
    persist_device_key_record(profile_dir, &record)
}

/// Unseals and verifies `vault.devicekey.json`, checking magic, salt hash, and profile entropy.
pub fn unseal_device_key(profile_dir: &Path, vault_salt: &[u8]) -> Result<ZeroizedKey, String> {
    let record = read_device_key_record(profile_dir)
        .ok_or_else(|| "Device-seamless key is not configured for this vault".to_string())?;
    let expected_salt_sha256 = sha256_bytes(vault_salt);
    let expected_salt_hex = hex_encode(&expected_salt_sha256);
    if !constant_time_eq(
        record.vault_salt_sha256.as_bytes(),
        expected_salt_hex.as_bytes(),
    ) {
        return Err("Device key record does not match active vault identity".to_string());
    }

    let mut entropy = compute_device_key_entropy(vault_salt, profile_dir);
    let decrypt_res = decrypt_secret_bytes_with_entropy(&record.sealed_key, &entropy);
    zeroize_bytes(&mut entropy);
    let mut plain = decrypt_res?;

    if plain.len() != DEVICE_KEY_PAYLOAD_LEN
        || !constant_time_eq(&plain[..16], DEVICE_KEY_PAYLOAD_MAGIC)
        || !constant_time_eq(&plain[16..48], &expected_salt_sha256)
    {
        zeroize_bytes(&mut plain);
        return Err("Unsealed device key payload failed identity verification".to_string());
    }

    let mut out = ZeroizedKey([0u8; 32]);
    out.0.copy_from_slice(&plain[48..80]);
    zeroize_bytes(&mut plain);
    Ok(out)
}

/// Updates `require_verify_on_reveal` on an existing matching `vault.devicekey.json` record.
pub fn set_require_verify_on_reveal(
    profile_dir: &Path,
    vault_salt: &[u8],
    required: bool,
) -> Result<(), String> {
    let mut record = read_device_key_record(profile_dir)
        .ok_or_else(|| "Device-seamless key is not configured for this vault".to_string())?;
    let expected_salt_hex = hex_encode(&sha256_bytes(vault_salt));
    if !constant_time_eq(
        record.vault_salt_sha256.as_bytes(),
        expected_salt_hex.as_bytes(),
    ) {
        return Err("Device key record does not match active vault identity".to_string());
    }
    record.require_verify_on_reveal = required;
    persist_device_key_record(profile_dir, &record)
}

/// Overwrites `vault.devicekey.json` with zeros if present and removes it from disk.
pub fn wipe_device_key_state(profile_dir: &Path) {
    let path = device_key_file_path(profile_dir);
    if let Ok(meta) = fs::metadata(&path) {
        let len = usize::try_from(meta.len()).unwrap_or(4096).min(64 * 1024);
        if len > 0 {
            let zeros = vec![0u8; len];
            let _ = fs::write(&path, &zeros);
        }
    }
    let _ = fs::remove_file(&path);
}
