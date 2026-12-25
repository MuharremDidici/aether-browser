//! Device-bound key wrapping (`vault.devicekey.json`) for passwordless `device-seamless` mode.
//!
//! Uses Windows DPAPI (`encrypt_secret_bytes_with_entropy` / `decrypt_secret_bytes_with_entropy`)
//! with deterministic entropy bound to both the vault's KDF salt and the canonical profile
//! directory: `SHA-256("aether-vault:device-key-v1:" || vault_salt || canonical_profile_dir)`.
//!
//! Security policy flags (`require_verify_on_reveal`, `require_hardware_hello`) are authenticated
//! inside the v2 DPAPI-sealed envelope (`AETHER-DEVKEY-V2`); plaintext JSON mirrors are never
//! trusted for authorization on v2 records. Legacy v1 records (`AETHER-DEVKEY-V1`) are migrated
//! and re-sealed into v2 on unseal.
//!
//! Non-Windows platforms currently do not integrate an OS keyring (macOS Keychain / Linux Secret
//! Service) for `device-seamless` wrapping: `aether_core::secrets` fails closed in non-Windows
//! release builds (plaintext fallback is disabled), while test-only builds use an isolated
//! simulation wrapper.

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
const DEVICE_KEY_PAYLOAD_MAGIC_V1: &[u8; 16] = b"AETHER-DEVKEY-V1";
const DEVICE_KEY_PAYLOAD_LEN_V1: usize = 16 + 32 + 32; // 80 bytes
const DEVICE_KEY_PAYLOAD_MAGIC_V2: &[u8; 16] = b"AETHER-DEVKEY-V2";
const DEVICE_KEY_PAYLOAD_LEN_V2: usize = 16 + 32 + 32 + 2; // 82 bytes
const FLAG_REQUIRE_VERIFY_ON_REVEAL: u8 = 0x01;
const FLAG_REQUIRE_HARDWARE_HELLO: u8 = 0x02;
const KNOWN_POLICY_FLAGS_MASK: u8 = FLAG_REQUIRE_VERIFY_ON_REVEAL | FLAG_REQUIRE_HARDWARE_HELLO;
const DEVICE_KEY_RECORD_VERSION_V1: u32 = 1;
const DEVICE_KEY_RECORD_VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DeviceKeyPolicy {
    pub require_verify_on_reveal: bool,
    pub require_hardware_hello: bool,
}

pub struct UnsealedDeviceKey {
    pub key: ZeroizedKey,
    pub policy: DeviceKeyPolicy,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VaultDeviceKeyRecord {
    pub version: u32,
    pub mode: String,
    pub vault_salt_sha256: String,
    pub sealed_key: String,
    pub created_at: u64,
    /// Display/migration mirror only. For v2 envelopes, authorization always reads the policy
    /// flags authenticated inside `sealed_key`.
    #[serde(default)]
    pub require_verify_on_reveal: bool,
    #[serde(default)]
    pub require_hardware_hello: bool,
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

/// Parses and validates a `vault.devicekey.json` v1 or v2 record string.
pub fn parse_device_key_record(raw: &str) -> Option<VaultDeviceKeyRecord> {
    let record = serde_json::from_str::<VaultDeviceKeyRecord>(raw).ok()?;
    if !matches!(
        record.version,
        DEVICE_KEY_RECORD_VERSION_V1 | DEVICE_KEY_RECORD_VERSION
    ) || record.mode != PROTECTION_MODE_DEVICE_SEAMLESS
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

/// Reads and authenticates `DeviceKeyPolicy` from inside the DPAPI-sealed envelope.
/// Drops/zeroizes the unsealed vault key immediately.
pub fn read_device_key_policy(
    profile_dir: &Path,
    vault_salt: &[u8],
) -> Result<DeviceKeyPolicy, String> {
    let unsealed = unseal_device_key_with_policy(profile_dir, vault_salt)?;
    Ok(unsealed.policy)
}

/// Returns the authenticated `require_verify_on_reveal` flag bound inside `sealed_key`.
/// Fails closed (returns `true`) if a device key record exists but cannot be authenticated.
pub fn require_verify_on_reveal_for_vault(profile_dir: &Path, vault_salt: Option<&[u8]>) -> bool {
    let Some(_record) = read_device_key_record(profile_dir) else {
        return false;
    };
    let Some(salt) = vault_salt else {
        return true;
    };
    match read_device_key_policy(profile_dir, salt) {
        Ok(policy) => policy.require_verify_on_reveal,
        Err(_) => true,
    }
}

/// Returns the authenticated `require_hardware_hello` flag bound inside `sealed_key`.
/// Fails closed (returns `true`) if a device key record exists but cannot be authenticated.
pub fn require_hardware_hello_for_vault(profile_dir: &Path, vault_salt: Option<&[u8]>) -> bool {
    let Some(_record) = read_device_key_record(profile_dir) else {
        return false;
    };
    let Some(salt) = vault_salt else {
        return true;
    };
    match read_device_key_policy(profile_dir, salt) {
        Ok(policy) => policy.require_hardware_hello,
        Err(_) => true,
    }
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

/// Seals a 32-byte vault key and policy flags into `vault.devicekey.json` v2 using DPAPI +
/// salt/profile entropy.
/// Payload layout (82B):
/// `b"AETHER-DEVKEY-V2" (16B) || vault_salt_sha256 (32B) || vault_key (32B) || flags (1B) || reserved (1B)`.
#[cfg(test)]
pub fn seal_device_key(
    profile_dir: &Path,
    vault_salt: &[u8],
    vault_key: &[u8; 32],
    require_verify_on_reveal: bool,
) -> Result<(), String> {
    seal_device_key_with_options(
        profile_dir,
        vault_salt,
        vault_key,
        require_verify_on_reveal,
        false,
    )
}

pub fn seal_device_key_with_options(
    profile_dir: &Path,
    vault_salt: &[u8],
    vault_key: &[u8; 32],
    require_verify_on_reveal: bool,
    require_hardware_hello: bool,
) -> Result<(), String> {
    if vault_salt.len() < 16 {
        return Err("Vault salt is too short for device key binding".to_string());
    }
    let salt_hash = sha256_bytes(vault_salt);
    let salt_hash_hex = hex_encode(&salt_hash);

    let mut flags = 0u8;
    if require_verify_on_reveal {
        flags |= FLAG_REQUIRE_VERIFY_ON_REVEAL;
    }
    if require_hardware_hello {
        flags |= FLAG_REQUIRE_HARDWARE_HELLO;
    }

    let mut payload = [0u8; DEVICE_KEY_PAYLOAD_LEN_V2];
    payload[..16].copy_from_slice(DEVICE_KEY_PAYLOAD_MAGIC_V2);
    payload[16..48].copy_from_slice(&salt_hash);
    payload[48..80].copy_from_slice(vault_key);
    payload[80] = flags;
    payload[81] = 0;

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
        require_hardware_hello,
    };
    persist_device_key_record(profile_dir, &record)
}

/// Unseals and verifies `vault.devicekey.json`, checking magic, salt hash, profile entropy,
/// and authenticated v2 policy flags. Legacy v1 envelopes are gracefully migrated and re-sealed
/// into v2 with their plaintext flags bound inside the sealed payload.
pub fn unseal_device_key_with_policy(
    profile_dir: &Path,
    vault_salt: &[u8],
) -> Result<UnsealedDeviceKey, String> {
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

    let (key, policy, needs_reseal) = if plain.len() == DEVICE_KEY_PAYLOAD_LEN_V2
        && constant_time_eq(&plain[..16], DEVICE_KEY_PAYLOAD_MAGIC_V2)
        && constant_time_eq(&plain[16..48], &expected_salt_sha256)
    {
        let flags = plain[80];
        let reserved = plain[81];
        if reserved != 0 || (flags & !KNOWN_POLICY_FLAGS_MASK) != 0 {
            zeroize_bytes(&mut plain);
            return Err("Unsealed device key payload has invalid policy flags".to_string());
        }
        let mut out = ZeroizedKey([0u8; 32]);
        out.0.copy_from_slice(&plain[48..80]);
        let policy = DeviceKeyPolicy {
            require_verify_on_reveal: (flags & FLAG_REQUIRE_VERIFY_ON_REVEAL) != 0,
            require_hardware_hello: (flags & FLAG_REQUIRE_HARDWARE_HELLO) != 0,
        };
        // Repair tampered plaintext mirrors / version downgrades back to canonical v2.
        let tampered_mirror = record.version != DEVICE_KEY_RECORD_VERSION
            || record.require_verify_on_reveal != policy.require_verify_on_reveal
            || record.require_hardware_hello != policy.require_hardware_hello;
        (out, policy, tampered_mirror)
    } else if plain.len() == DEVICE_KEY_PAYLOAD_LEN_V1
        && constant_time_eq(&plain[..16], DEVICE_KEY_PAYLOAD_MAGIC_V1)
        && constant_time_eq(&plain[16..48], &expected_salt_sha256)
    {
        let mut out = ZeroizedKey([0u8; 32]);
        out.0.copy_from_slice(&plain[48..80]);
        let policy = DeviceKeyPolicy {
            require_verify_on_reveal: record.require_verify_on_reveal,
            require_hardware_hello: record.require_hardware_hello,
        };
        (out, policy, true)
    } else {
        zeroize_bytes(&mut plain);
        return Err("Unsealed device key payload failed identity verification".to_string());
    };
    zeroize_bytes(&mut plain);

    if needs_reseal {
        if let Err(err) = seal_device_key_with_options(
            profile_dir,
            vault_salt,
            &key.0,
            policy.require_verify_on_reveal,
            policy.require_hardware_hello,
        ) {
            eprintln!(
                "[aether-vault] warning: failed to migrate/re-seal device key record to v2: {err}"
            );
        }
    }

    Ok(UnsealedDeviceKey { key, policy })
}

/// Unseals and verifies `vault.devicekey.json`, returning the 32-byte vault key.
pub fn unseal_device_key(profile_dir: &Path, vault_salt: &[u8]) -> Result<ZeroizedKey, String> {
    unseal_device_key_with_policy(profile_dir, vault_salt).map(|u| u.key)
}

/// Re-seals `vault.devicekey.json` with updated authenticated policy flags, preserving the
/// existing vault key.
pub fn set_device_key_policy(
    profile_dir: &Path,
    vault_salt: &[u8],
    require_verify_on_reveal: bool,
    require_hardware_hello: bool,
) -> Result<(), String> {
    let unsealed = unseal_device_key_with_policy(profile_dir, vault_salt)?;
    seal_device_key_with_options(
        profile_dir,
        vault_salt,
        &unsealed.key.0,
        require_verify_on_reveal,
        require_hardware_hello,
    )
}

/// Re-seals `vault.devicekey.json` with an updated authenticated `require_verify_on_reveal` flag,
/// preserving the existing vault key and `require_hardware_hello` flag.
#[cfg(test)]
pub fn set_require_verify_on_reveal(
    profile_dir: &Path,
    vault_salt: &[u8],
    required: bool,
) -> Result<(), String> {
    let unsealed = unseal_device_key_with_policy(profile_dir, vault_salt)?;
    seal_device_key_with_options(
        profile_dir,
        vault_salt,
        &unsealed.key.0,
        required,
        unsealed.policy.require_hardware_hello,
    )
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
