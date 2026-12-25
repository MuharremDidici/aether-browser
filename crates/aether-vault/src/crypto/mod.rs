//! Cryptographic primitives, KDF validation, atomic vault persistence, and memory zeroization
//! for `aether-vault`.

mod primitives;
#[cfg(test)]
mod tests;
mod vault_file;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

pub(crate) use self::primitives::{
    compute_lockout_mac, compute_lockout_mac_legacy_v1, constant_time_eq, decrypt_bytes_with_aad,
    derive_key, encrypt_bytes_with_aad, hmac_sha256, random_salt, sha1, sha1_upper_hex,
    validate_kdf_meta, zeroize_address, zeroize_addresses_map, zeroize_card, zeroize_cards_map,
    zeroize_entries_map, zeroize_entry,
};
#[cfg(test)]
pub(crate) use self::vault_file::compute_vault_mac;
pub(crate) use self::vault_file::{
    build_persisted_vault_v4, decrypt_persisted_vault_data_v4, persist_vault_atomic,
    verify_persisted_password, verify_v2_vault_mac, DecryptedVaultData, VaultMacMatch,
    VaultSnapshotRef,
};

pub(crate) const VAULT_VERSION: u32 = 2;
pub(crate) const VAULT_VERSION_V4: u32 = 4;

#[cfg(not(test))]
pub(crate) const SCRYPT_LOG_N: u8 = 17; // N = 131,072 (~128 MiB)
#[cfg(test)]
pub(crate) const SCRYPT_LOG_N: u8 = 12; // Fast tests (<50ms)

pub(crate) const SCRYPT_R: u32 = 8;
pub(crate) const SCRYPT_P: u32 = 1;
pub(crate) const KEY_LEN: usize = 32;
pub(crate) const SALT_LEN: usize = 32;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedBlob {
    pub iv: String,
    pub ciphertext: String, // includes 16-byte GCM authentication tag appended by aes-gcm
}

impl Zeroize for EncryptedBlob {
    fn zeroize(&mut self) {
        self.iv.zeroize();
        self.ciphertext.zeroize();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PersistedVaultEntry {
    pub(crate) id: String,
    pub(crate) encrypted: EncryptedBlob,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KdfMeta {
    pub(crate) algorithm: String,
    pub(crate) salt: String,
    pub(crate) log_n: u8,
    pub(crate) r: u32,
    pub(crate) p: u32,
    pub(crate) key_len: usize,
}

impl KdfMeta {
    pub fn new_scrypt(salt: &[u8; SALT_LEN]) -> Self {
        Self {
            algorithm: "scrypt".to_string(),
            salt: B64.encode(salt),
            log_n: SCRYPT_LOG_N,
            r: SCRYPT_R,
            p: SCRYPT_P,
            key_len: KEY_LEN,
        }
    }

    pub fn salt_bytes(&self) -> Option<Vec<u8>> {
        B64.decode(&self.salt).ok()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PersistedVaultFile {
    pub(crate) version: u32,
    pub(crate) kdf: KdfMeta,
    pub(crate) verifier: EncryptedBlob,
    pub(crate) entries: Vec<PersistedVaultEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) cards: Vec<PersistedVaultEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) addresses: Vec<PersistedVaultEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) passkeys: Vec<PersistedVaultEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) ssh_keys: Vec<PersistedVaultEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) api_secrets: Vec<PersistedVaultEntry>,
    pub(crate) updated_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) integrity_mac: Option<String>,
}
