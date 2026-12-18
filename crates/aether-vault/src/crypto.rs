//! Cryptographic primitives, KDF validation, atomic vault persistence, and memory zeroization
//! for `aether-vault`.

use std::collections::HashMap;
use std::path::Path;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use hmac::{Hmac, Mac};
use rand::rngs::OsRng;
use rand::RngCore;
use scrypt::{scrypt, Params as ScryptParams};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

type HmacSha256 = Hmac<Sha256>;

use aether_core::models::{now_millis, VaultAddress, VaultCard, VaultEntry};

use crate::dev_secrets::{
    zeroize_api_secrets_map, zeroize_ssh_keys_map, VaultApiSecret, VaultSshKey,
};
use crate::passkeys::{zeroize_passkeys_map, VaultPasskeyEntry};

pub(crate) const VAULT_VERSION: u32 = 2;
pub(crate) const VAULT_VERSION_V4: u32 = 4;

#[cfg(not(test))]
pub(crate) const SCRYPT_LOG_N: u8 = 17; // N = 131,072 (~128 MiB)
#[cfg(test)]
pub(crate) const SCRYPT_LOG_N: u8 = 12; // Fast tests (<50ms)

pub(crate) const SCRYPT_R: u32 = 8;
pub(crate) const SCRYPT_P: u32 = 1;
const MIN_SCRYPT_LOG_N: u8 = 12;
const MAX_SCRYPT_LOG_N: u8 = 18;
const MIN_SCRYPT_R: u32 = 1;
const MAX_SCRYPT_R: u32 = 8;
const MIN_SCRYPT_P: u32 = 1;
const MAX_SCRYPT_P: u32 = 4;
const MAX_SCRYPT_MEM_BYTES: u64 = 256 * 1024 * 1024; // 256 MiB cap

pub(crate) const KEY_LEN: usize = 32;
pub(crate) const SALT_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const VERIFIER_PLAINTEXT: &[u8] = b"aether-vault-v2-verified";
const VERIFIER_AAD: &[u8] = b"aether-vault:v2:verifier";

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
pub(crate) struct KdfMeta {
    pub(crate) algorithm: String,
    pub(crate) salt: String,
    pub(crate) log_n: u8,
    pub(crate) r: u32,
    pub(crate) p: u32,
    pub(crate) key_len: usize,
}

impl KdfMeta {
    pub(crate) fn new_scrypt(salt: &[u8; SALT_LEN]) -> Self {
        Self {
            algorithm: "scrypt".to_string(),
            salt: B64.encode(salt),
            log_n: SCRYPT_LOG_N,
            r: SCRYPT_R,
            p: SCRYPT_P,
            key_len: KEY_LEN,
        }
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

pub(crate) fn random_salt() -> [u8; SALT_LEN] {
    let mut salt = [0u8; SALT_LEN];
    OsRng.fill_bytes(&mut salt);
    salt
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VaultMacMatch {
    Current,
    LegacyV2NoTimestamp,
    LegacyV1NoMac,
}

pub(crate) fn verify_v2_vault_mac(
    persisted: &PersistedVaultFile,
    key: &[u8; KEY_LEN],
) -> Option<VaultMacMatch> {
    let stored_mac = persisted.integrity_mac.as_deref()?;
    let expected_mac = compute_vault_mac(persisted, key);
    if constant_time_eq(stored_mac.as_bytes(), expected_mac.as_bytes()) {
        return Some(VaultMacMatch::Current);
    }
    // Backwards compatibility for v2.0.0–v2.6.4 vaults created before commit `07b3517` added
    // `updated_at` to `compute_vault_mac` (without bumping `VAULT_VERSION`). Modern vaults
    // still fail both checks if `updated_at`, entries, KDF, or verifier are tampered with.
    if persisted.version == VAULT_VERSION
        && persisted.cards.is_empty()
        && persisted.addresses.is_empty()
        && persisted.passkeys.is_empty()
        && persisted.ssh_keys.is_empty()
        && persisted.api_secrets.is_empty()
    {
        let legacy_mac = compute_vault_mac_legacy_v2_no_timestamp(persisted, key);
        if constant_time_eq(stored_mac.as_bytes(), legacy_mac.as_bytes()) {
            return Some(VaultMacMatch::LegacyV2NoTimestamp);
        }
    }
    None
}

pub(crate) type VerifiedVaultKey = (Zeroizing<[u8; KEY_LEN]>, VaultMacMatch);

pub(crate) fn verify_persisted_password(
    persisted: &PersistedVaultFile,
    password: &str,
) -> Result<Option<VerifiedVaultKey>, String> {
    validate_kdf_meta(&persisted.kdf)?;

    let salt = B64
        .decode(&persisted.kdf.salt)
        .map_err(|e| format!("Invalid vault salt: {e}"))?;
    if salt.len() < 16 {
        return Err("Vault salt is too short".to_string());
    }

    let candidate_key = derive_key(
        password,
        &salt,
        persisted.kdf.log_n,
        persisted.kdf.r,
        persisted.kdf.p,
    )?;

    let is_v2 = persisted.version >= 2;
    let verifier_aad: &[u8] = if is_v2 { VERIFIER_AAD } else { b"" };

    let verified = match decrypt_bytes_with_aad(&persisted.verifier, &candidate_key, verifier_aad) {
        Ok(mut pt) => {
            let eq = constant_time_eq(&pt, VERIFIER_PLAINTEXT);
            pt.zeroize();
            eq
        }
        Err(_) => false,
    };

    if !verified {
        return Ok(None);
    }

    let mac_match = if is_v2 {
        let Some(matched) = verify_v2_vault_mac(persisted, &candidate_key) else {
            return Ok(None);
        };
        matched
    } else {
        VaultMacMatch::LegacyV1NoMac
    };

    Ok(Some((candidate_key, mac_match)))
}

fn decrypt_persisted_collection<T, FId, FAad, FZero>(
    items: &[PersistedVaultEntry],
    key: &[u8; KEY_LEN],
    is_v2: bool,
    get_id: FId,
    make_aad: FAad,
    zeroize_map: FZero,
) -> Result<HashMap<String, T>, String>
where
    T: serde::de::DeserializeOwned,
    FId: Fn(&T) -> &str,
    FAad: Fn(&str) -> Vec<u8>,
    FZero: Fn(&mut HashMap<String, T>),
{
    let mut decrypted = HashMap::with_capacity(items.len());
    for item in items {
        let aad = if is_v2 {
            make_aad(&item.id)
        } else {
            Vec::new()
        };
        let mut plaintext = match decrypt_bytes_with_aad(&item.encrypted, key, &aad) {
            Ok(pt) => pt,
            Err(err) => {
                zeroize_map(&mut decrypted);
                return Err(err);
            }
        };
        let parsed_res = serde_json::from_slice::<T>(&plaintext);
        plaintext.zeroize();
        let val = match parsed_res {
            Ok(v) if !is_v2 || get_id(&v) == item.id => v,
            _ => {
                zeroize_map(&mut decrypted);
                return Err("Vault entry integrity check failed".to_string());
            }
        };
        let id = get_id(&val).to_string();
        if decrypted.contains_key(&id) {
            zeroize_map(&mut decrypted);
            return Err("Duplicate vault entry ID detected".to_string());
        }
        decrypted.insert(id, val);
    }
    Ok(decrypted)
}

fn encrypt_persisted_collection<T, FId, FAad>(
    items: &HashMap<String, T>,
    key: &[u8; KEY_LEN],
    get_id: FId,
    make_aad: FAad,
) -> Result<Vec<PersistedVaultEntry>, String>
where
    T: Serialize,
    FId: Fn(&T) -> &str,
    FAad: Fn(&str) -> Vec<u8>,
{
    let mut encrypted_items = Vec::with_capacity(items.len());
    for item in items.values() {
        let mut json = Zeroizing::new(Vec::with_capacity(512));
        serde_json::to_writer(&mut *json, item)
            .map_err(|e| format!("Failed to serialize vault item: {e}"))?;
        let id = get_id(item);
        let aad = make_aad(id);
        let encrypted = encrypt_bytes_with_aad(&json, key, &aad)?;
        encrypted_items.push(PersistedVaultEntry {
            id: id.to_string(),
            encrypted,
        });
    }
    encrypted_items.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(encrypted_items)
}

/// RAII container for decrypted vault collections that automatically zeroizes all
/// remaining entries, payment cards, addresses, passkeys, SSH keys, and API secrets on
/// `Drop` (including early `?` returns and unwinds).
#[derive(Default)]
pub(crate) struct DecryptedVaultData {
    pub(crate) entries: HashMap<String, VaultEntry>,
    pub(crate) cards: HashMap<String, VaultCard>,
    pub(crate) addresses: HashMap<String, VaultAddress>,
    pub(crate) passkeys: HashMap<String, VaultPasskeyEntry>,
    pub(crate) ssh_keys: HashMap<String, VaultSshKey>,
    pub(crate) api_secrets: HashMap<String, VaultApiSecret>,
}

impl DecryptedVaultData {
    /// Transfers ownership of the three legacy collections out of this guard (leaving empty maps
    /// for `Drop`).
    #[cfg(test)]
    pub(crate) fn take_into(
        mut self,
    ) -> (
        HashMap<String, VaultEntry>,
        HashMap<String, VaultCard>,
        HashMap<String, VaultAddress>,
    ) {
        (
            std::mem::take(&mut self.entries),
            std::mem::take(&mut self.cards),
            std::mem::take(&mut self.addresses),
        )
    }

    /// Transfers ownership of all six decrypted collections out of this guard (leaving empty maps
    /// for `Drop`).
    pub(crate) fn take_all(&mut self) -> DecryptedVaultMaps {
        (
            std::mem::take(&mut self.entries),
            std::mem::take(&mut self.cards),
            std::mem::take(&mut self.addresses),
            std::mem::take(&mut self.passkeys),
            std::mem::take(&mut self.ssh_keys),
            std::mem::take(&mut self.api_secrets),
        )
    }

    /// Explicitly zeroizes all six decrypted collections immediately.
    pub(crate) fn zeroize_all(&mut self) {
        zeroize_entries_map(&mut self.entries);
        zeroize_cards_map(&mut self.cards);
        zeroize_addresses_map(&mut self.addresses);
        zeroize_passkeys_map(&mut self.passkeys);
        zeroize_ssh_keys_map(&mut self.ssh_keys);
        zeroize_api_secrets_map(&mut self.api_secrets);
    }
}

pub(crate) type DecryptedVaultMaps = (
    HashMap<String, VaultEntry>,
    HashMap<String, VaultCard>,
    HashMap<String, VaultAddress>,
    HashMap<String, VaultPasskeyEntry>,
    HashMap<String, VaultSshKey>,
    HashMap<String, VaultApiSecret>,
);

impl Drop for DecryptedVaultData {
    fn drop(&mut self) {
        self.zeroize_all();
    }
}

pub(crate) fn decrypt_persisted_vault_data_v4(
    persisted: &PersistedVaultFile,
    key: &[u8; KEY_LEN],
    is_v2: bool,
) -> Result<DecryptedVaultData, String> {
    let mut data = DecryptedVaultData::default();
    data.entries = decrypt_persisted_collection(
        &persisted.entries,
        key,
        is_v2,
        |e: &VaultEntry| e.id.as_str(),
        entry_aad_bytes,
        zeroize_entries_map,
    )?;
    data.cards = decrypt_persisted_collection(
        &persisted.cards,
        key,
        is_v2,
        |c: &VaultCard| c.id.as_str(),
        card_aad_bytes,
        zeroize_cards_map,
    )?;
    data.addresses = decrypt_persisted_collection(
        &persisted.addresses,
        key,
        is_v2,
        |a: &VaultAddress| a.id.as_str(),
        address_aad_bytes,
        zeroize_addresses_map,
    )?;
    data.passkeys = decrypt_persisted_collection(
        &persisted.passkeys,
        key,
        is_v2,
        |p: &VaultPasskeyEntry| p.id.as_str(),
        passkey_aad_bytes,
        zeroize_passkeys_map,
    )?;
    data.ssh_keys = decrypt_persisted_collection(
        &persisted.ssh_keys,
        key,
        is_v2,
        |k: &VaultSshKey| k.id.as_str(),
        ssh_key_aad_bytes,
        zeroize_ssh_keys_map,
    )?;
    data.api_secrets = decrypt_persisted_collection(
        &persisted.api_secrets,
        key,
        is_v2,
        |s: &VaultApiSecret| s.id.as_str(),
        api_secret_aad_bytes,
        zeroize_api_secrets_map,
    )?;
    Ok(data)
}

pub(crate) struct VaultSnapshotRef<'a> {
    pub(crate) entries: &'a HashMap<String, VaultEntry>,
    pub(crate) cards: &'a HashMap<String, VaultCard>,
    pub(crate) addresses: &'a HashMap<String, VaultAddress>,
    pub(crate) passkeys: &'a HashMap<String, VaultPasskeyEntry>,
    pub(crate) ssh_keys: &'a HashMap<String, VaultSshKey>,
    pub(crate) api_secrets: &'a HashMap<String, VaultApiSecret>,
}

pub(crate) fn build_persisted_vault_v4(
    snapshot: VaultSnapshotRef<'_>,
    key: &[u8; KEY_LEN],
    kdf: KdfMeta,
) -> Result<PersistedVaultFile, String> {
    let encrypted_entries = encrypt_persisted_collection(
        snapshot.entries,
        key,
        |e: &VaultEntry| e.id.as_str(),
        entry_aad_bytes,
    )?;
    let encrypted_cards = encrypt_persisted_collection(
        snapshot.cards,
        key,
        |c: &VaultCard| c.id.as_str(),
        card_aad_bytes,
    )?;
    let encrypted_addresses = encrypt_persisted_collection(
        snapshot.addresses,
        key,
        |a: &VaultAddress| a.id.as_str(),
        address_aad_bytes,
    )?;
    let encrypted_passkeys = encrypt_persisted_collection(
        snapshot.passkeys,
        key,
        |p: &VaultPasskeyEntry| p.id.as_str(),
        passkey_aad_bytes,
    )?;
    let encrypted_ssh_keys = encrypt_persisted_collection(
        snapshot.ssh_keys,
        key,
        |k: &VaultSshKey| k.id.as_str(),
        ssh_key_aad_bytes,
    )?;
    let encrypted_api_secrets = encrypt_persisted_collection(
        snapshot.api_secrets,
        key,
        |s: &VaultApiSecret| s.id.as_str(),
        api_secret_aad_bytes,
    )?;

    let has_v4_items = !encrypted_passkeys.is_empty()
        || !encrypted_ssh_keys.is_empty()
        || !encrypted_api_secrets.is_empty();
    let version = if has_v4_items {
        VAULT_VERSION_V4
    } else {
        VAULT_VERSION
    };

    let mut persisted = PersistedVaultFile {
        version,
        kdf,
        verifier: encrypt_bytes_with_aad(VERIFIER_PLAINTEXT, key, VERIFIER_AAD)?,
        entries: encrypted_entries,
        cards: encrypted_cards,
        addresses: encrypted_addresses,
        passkeys: encrypted_passkeys,
        ssh_keys: encrypted_ssh_keys,
        api_secrets: encrypted_api_secrets,
        updated_at: now_millis(),
        integrity_mac: None,
    };
    persisted.integrity_mac = Some(compute_vault_mac(&persisted, key));
    Ok(persisted)
}

#[allow(dead_code)]
pub(crate) fn build_persisted_vault(
    entries: &HashMap<String, VaultEntry>,
    cards: &HashMap<String, VaultCard>,
    addresses: &HashMap<String, VaultAddress>,
    key: &[u8; KEY_LEN],
    kdf: KdfMeta,
) -> Result<PersistedVaultFile, String> {
    let empty_pk = HashMap::new();
    let empty_ssh = HashMap::new();
    let empty_api = HashMap::new();
    build_persisted_vault_v4(
        VaultSnapshotRef {
            entries,
            cards,
            addresses,
            passkeys: &empty_pk,
            ssh_keys: &empty_ssh,
            api_secrets: &empty_api,
        },
        key,
        kdf,
    )
}

pub(crate) fn persist_vault_atomic(
    path: &Path,
    persisted: &PersistedVaultFile,
) -> Result<(), String> {
    let payload = serde_json::to_string_pretty(persisted)
        .map_err(|e| format!("Failed to serialize vault file: {e}"))?;
    aether_core::storage::write_bytes_atomic(path, payload.as_bytes())
        .map_err(|e| format!("Failed to atomically persist vault: {e}"))
}

pub(crate) fn validate_scrypt_params(log_n: u8, r: u32, p: u32) -> Result<(), String> {
    if !(MIN_SCRYPT_LOG_N..=MAX_SCRYPT_LOG_N).contains(&log_n) {
        return Err(format!(
            "Vault KDF log_n {} outside allowed range {}..={}",
            log_n, MIN_SCRYPT_LOG_N, MAX_SCRYPT_LOG_N
        ));
    }
    if !(MIN_SCRYPT_R..=MAX_SCRYPT_R).contains(&r) {
        return Err(format!(
            "Vault KDF r {} outside allowed range {}..={}",
            r, MIN_SCRYPT_R, MAX_SCRYPT_R
        ));
    }
    if !(MIN_SCRYPT_P..=MAX_SCRYPT_P).contains(&p) {
        return Err(format!(
            "Vault KDF p {} outside allowed range {}..={}",
            p, MIN_SCRYPT_P, MAX_SCRYPT_P
        ));
    }
    let n = 1u64
        .checked_shl(log_n as u32)
        .ok_or_else(|| "Vault KDF log_n overflow".to_string())?;
    let mem_bytes = 128u64
        .checked_mul(n)
        .and_then(|v| v.checked_mul(r as u64))
        .and_then(|v| v.checked_mul(p as u64))
        .ok_or_else(|| "Vault KDF memory product overflow".to_string())?;
    if mem_bytes > MAX_SCRYPT_MEM_BYTES {
        return Err(format!(
            "Vault KDF memory cost {mem_bytes} bytes exceeds cap of {MAX_SCRYPT_MEM_BYTES} bytes"
        ));
    }
    Ok(())
}

pub(crate) fn validate_kdf_meta(kdf: &KdfMeta) -> Result<(), String> {
    if kdf.algorithm != "scrypt" {
        return Err(format!("Unsupported KDF algorithm: {}", kdf.algorithm));
    }
    validate_scrypt_params(kdf.log_n, kdf.r, kdf.p)?;
    if kdf.key_len != KEY_LEN {
        return Err(format!("Invalid vault key_len: {}", kdf.key_len));
    }
    Ok(())
}

pub(crate) fn entry_aad_bytes(entry_id: &str) -> Vec<u8> {
    format!("aether-vault:v2:entry:{entry_id}").into_bytes()
}

pub(crate) fn card_aad_bytes(card_id: &str) -> Vec<u8> {
    format!("aether-vault:v2:card:{card_id}").into_bytes()
}

pub(crate) fn address_aad_bytes(address_id: &str) -> Vec<u8> {
    format!("aether-vault:v2:address:{address_id}").into_bytes()
}

pub(crate) fn passkey_aad_bytes(passkey_id: &str) -> Vec<u8> {
    format!("aether-vault:v4:passkey:{passkey_id}").into_bytes()
}

pub(crate) fn ssh_key_aad_bytes(key_id: &str) -> Vec<u8> {
    format!("aether-vault:v4:ssh:{key_id}").into_bytes()
}

pub(crate) fn api_secret_aad_bytes(secret_id: &str) -> Vec<u8> {
    format!("aether-vault:v4:api-secret:{secret_id}").into_bytes()
}

pub(crate) fn zeroize_entry(entry: &mut VaultEntry) {
    entry.id.zeroize();
    entry.title.zeroize();
    entry.origin.zeroize();
    entry.username.zeroize();
    entry.password.zeroize();
    if let Some(ref mut notes) = entry.notes {
        notes.zeroize();
    }
    if let Some(ref mut totp) = entry.totp_secret {
        totp.zeroize();
    }
}

pub(crate) fn zeroize_entries_map(map: &mut HashMap<String, VaultEntry>) {
    for (_, mut entry) in map.drain() {
        zeroize_entry(&mut entry);
    }
}

pub(crate) fn zeroize_card(card: &mut VaultCard) {
    card.id.zeroize();
    card.label.zeroize();
    card.cardholder_name.zeroize();
    card.brand.zeroize();
    card.last4.zeroize();
    card.card_number.zeroize();
    card.cvc.zeroize();
    card.exp_month = 0;
    card.exp_year = 0;
}

pub(crate) fn zeroize_cards_map(map: &mut HashMap<String, VaultCard>) {
    for (_, mut card) in map.drain() {
        zeroize_card(&mut card);
    }
}

pub(crate) fn zeroize_address(addr: &mut VaultAddress) {
    addr.id.zeroize();
    addr.label.zeroize();
    addr.full_name.zeroize();
    addr.email.zeroize();
    addr.phone.zeroize();
    addr.line1.zeroize();
    addr.line2.zeroize();
    addr.city.zeroize();
    addr.state.zeroize();
    addr.postal_code.zeroize();
    addr.country.zeroize();
}

pub(crate) fn zeroize_addresses_map(map: &mut HashMap<String, VaultAddress>) {
    for (_, mut addr) in map.drain() {
        zeroize_address(&mut addr);
    }
}

pub(crate) fn derive_key(
    password: &str,
    salt: &[u8],
    log_n: u8,
    r: u32,
    p: u32,
) -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    validate_scrypt_params(log_n, r, p)?;
    let params = ScryptParams::new(log_n, r, p, KEY_LEN)
        .map_err(|e| format!("Invalid scrypt parameters: {e}"))?;
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    scrypt(password.as_bytes(), salt, &params, &mut *key)
        .map_err(|e| format!("scrypt key derivation failed: {e}"))?;
    Ok(key)
}

pub(crate) fn encrypt_bytes_with_aad(
    plaintext: &[u8],
    key: &[u8; KEY_LEN],
    aad: &[u8],
) -> Result<EncryptedBlob, String> {
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|e| format!("Failed to initialize AES-256-GCM cipher: {e}"))?;
    let mut nonce_bytes = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(
            nonce,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|e| format!("AES-256-GCM encryption failed: {e}"))?;

    Ok(EncryptedBlob {
        iv: B64.encode(nonce_bytes),
        ciphertext: B64.encode(ciphertext),
    })
}

pub(crate) fn decrypt_bytes_with_aad(
    blob: &EncryptedBlob,
    key: &[u8; KEY_LEN],
    aad: &[u8],
) -> Result<Vec<u8>, String> {
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|e| format!("Failed to initialize AES-256-GCM cipher: {e}"))?;
    let nonce_bytes = B64
        .decode(&blob.iv)
        .map_err(|e| format!("Invalid nonce encoding: {e}"))?;
    if nonce_bytes.len() != NONCE_LEN {
        return Err("Invalid nonce length".to_string());
    }
    let ciphertext = B64
        .decode(&blob.ciphertext)
        .map_err(|e| format!("Invalid ciphertext encoding: {e}"))?;

    cipher
        .decrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: ciphertext.as_ref(),
                aad,
            },
        )
        .map_err(|_| "AES-256-GCM authentication failed".to_string())
}

/// Computes whole-vault HMAC-SHA256 using a domain-separated subkey derived from `master_key`.
pub(crate) fn compute_vault_mac(
    persisted: &PersistedVaultFile,
    master_key: &[u8; KEY_LEN],
) -> String {
    compute_vault_mac_inner(persisted, master_key, true)
}

/// Computes the legacy v2.0.0–v2.6.4 whole-vault HMAC-SHA256 format (pre-`07b3517`), which
/// omitted `updated_at` and predated encrypted `cards`/`addresses`.
pub(crate) fn compute_vault_mac_legacy_v2_no_timestamp(
    persisted: &PersistedVaultFile,
    master_key: &[u8; KEY_LEN],
) -> String {
    compute_vault_mac_inner(persisted, master_key, false)
}

fn compute_vault_mac_inner(
    persisted: &PersistedVaultFile,
    master_key: &[u8; KEY_LEN],
    include_updated_at: bool,
) -> String {
    let mut subkey_hasher = Sha256::new();
    subkey_hasher.update(b"aether-vault-integrity-mac-key-v2");
    subkey_hasher.update(master_key);
    let mut mac_key: [u8; 32] = subkey_hasher.finalize().into();

    let mut msg = Vec::new();
    msg.extend_from_slice(&persisted.version.to_le_bytes());
    msg.extend_from_slice(persisted.kdf.algorithm.as_bytes());
    msg.push(0);
    msg.extend_from_slice(persisted.kdf.salt.as_bytes());
    msg.push(persisted.kdf.log_n);
    msg.extend_from_slice(&persisted.kdf.r.to_le_bytes());
    msg.extend_from_slice(&persisted.kdf.p.to_le_bytes());
    msg.extend_from_slice(&(persisted.kdf.key_len as u64).to_le_bytes());
    if include_updated_at {
        msg.extend_from_slice(&persisted.updated_at.to_le_bytes());
    }
    msg.extend_from_slice(persisted.verifier.iv.as_bytes());
    msg.push(0);
    msg.extend_from_slice(persisted.verifier.ciphertext.as_bytes());
    msg.push(0);

    let mut sorted_entries: Vec<&PersistedVaultEntry> = persisted.entries.iter().collect();
    sorted_entries.sort_by(|a, b| a.id.cmp(&b.id));
    msg.extend_from_slice(&(sorted_entries.len() as u64).to_le_bytes());
    for item in sorted_entries {
        msg.extend_from_slice(item.id.as_bytes());
        msg.push(0);
        msg.extend_from_slice(item.encrypted.iv.as_bytes());
        msg.push(0);
        msg.extend_from_slice(item.encrypted.ciphertext.as_bytes());
        msg.push(0);
    }

    if include_updated_at && (!persisted.cards.is_empty() || !persisted.addresses.is_empty()) {
        msg.extend_from_slice(b"aether-vault:v2:cards-addresses");
        for collection in [&persisted.cards, &persisted.addresses] {
            let mut sorted: Vec<&PersistedVaultEntry> = collection.iter().collect();
            sorted.sort_by(|a, b| a.id.cmp(&b.id));
            msg.extend_from_slice(&(sorted.len() as u64).to_le_bytes());
            for item in sorted {
                msg.extend_from_slice(item.id.as_bytes());
                msg.push(0);
                msg.extend_from_slice(item.encrypted.iv.as_bytes());
                msg.push(0);
                msg.extend_from_slice(item.encrypted.ciphertext.as_bytes());
                msg.push(0);
            }
        }
    }

    if include_updated_at
        && (!persisted.passkeys.is_empty()
            || !persisted.ssh_keys.is_empty()
            || !persisted.api_secrets.is_empty())
    {
        msg.extend_from_slice(b"aether-vault:v4:passkeys-dev-secrets");
        for collection in [
            &persisted.passkeys,
            &persisted.ssh_keys,
            &persisted.api_secrets,
        ] {
            let mut sorted: Vec<&PersistedVaultEntry> = collection.iter().collect();
            sorted.sort_by(|a, b| a.id.cmp(&b.id));
            msg.extend_from_slice(&(sorted.len() as u64).to_le_bytes());
            for item in sorted {
                msg.extend_from_slice(item.id.as_bytes());
                msg.push(0);
                msg.extend_from_slice(item.encrypted.iv.as_bytes());
                msg.push(0);
                msg.extend_from_slice(item.encrypted.ciphertext.as_bytes());
                msg.push(0);
            }
        }
    }

    let mut tag = hmac_sha256(&mac_key, &msg);
    mac_key.zeroize();
    msg.zeroize();
    let encoded = B64.encode(tag);
    tag.zeroize();
    encoded
}

/// Computes the legacy v2.6.8–v2.9.2 salt-keyed lockout MAC (`aether-vault:lockout:v1:`)
/// for one-time migration when upgrading a profile that has not yet created `vault.lockout.key`.
pub(crate) fn compute_lockout_mac_legacy_v1(
    salt_context: &str,
    failed_attempts: u32,
    locked_until_ms: Option<u64>,
    last_attempt_ms: Option<u64>,
) -> String {
    let mut msg = Zeroizing::new(Vec::with_capacity(64 + salt_context.len()));
    msg.extend_from_slice(b"aether-vault:lockout:v1:");
    msg.extend_from_slice(salt_context.as_bytes());
    msg.push(0);
    msg.extend_from_slice(&failed_attempts.to_le_bytes());
    msg.extend_from_slice(&locked_until_ms.unwrap_or(0).to_le_bytes());
    msg.push(u8::from(locked_until_ms.is_some()));
    msg.extend_from_slice(&last_attempt_ms.unwrap_or(0).to_le_bytes());
    msg.push(u8::from(last_attempt_ms.is_some()));

    let mut mac_key: [u8; 32] = Sha256::digest(salt_context.as_bytes()).into();
    let mut tag = hmac_sha256(&mac_key, &msg);
    mac_key.zeroize();
    let encoded = B64.encode(tag);
    tag.zeroize();
    encoded
}

pub(crate) fn compute_lockout_mac(
    pepper: &[u8; 32],
    salt_context: &str,
    header_tag: &str,
    failed_attempts: u32,
    locked_until_ms: Option<u64>,
    last_attempt_ms: Option<u64>,
) -> String {
    let mut msg = Zeroizing::new(Vec::with_capacity(
        80 + salt_context.len() + header_tag.len(),
    ));
    msg.extend_from_slice(b"aether-vault:lockout:v2:");
    msg.extend_from_slice(salt_context.as_bytes());
    msg.push(0);
    msg.extend_from_slice(header_tag.as_bytes());
    msg.push(0);
    msg.extend_from_slice(&failed_attempts.to_le_bytes());
    msg.extend_from_slice(&locked_until_ms.unwrap_or(0).to_le_bytes());
    msg.push(u8::from(locked_until_ms.is_some()));
    msg.extend_from_slice(&last_attempt_ms.unwrap_or(0).to_le_bytes());
    msg.push(u8::from(last_attempt_ms.is_some()));

    let mut key_hasher = Sha256::new();
    key_hasher.update(b"aether-vault:lockout-mac-key:v2:");
    key_hasher.update(pepper);
    key_hasher.update([0u8]);
    key_hasher.update(salt_context.as_bytes());
    key_hasher.update([0u8]);
    key_hasher.update(header_tag.as_bytes());
    let mut mac_key: [u8; 32] = key_hasher.finalize().into();

    let mut tag = hmac_sha256(&mac_key, &msg);
    mac_key.zeroize();
    let encoded = B64.encode(tag);
    tag.zeroize();
    encoded
}

/// Computes RFC 2104 HMAC-SHA256 using workspace `hmac` + `sha2`.
pub(crate) fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let Ok(mut mac) = <HmacSha256 as Mac>::new_from_slice(key) else {
        unreachable!("HMAC-SHA256 accepts keys of any length");
    };
    mac.update(data);
    mac.finalize().into_bytes().into()
}

/// Constant-time equality comparison backed by `subtle::ConstantTimeEq`.
pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    bool::from(a.ct_eq(b))
}

/// Pure-Rust RFC 3174 / FIPS 180-4 SHA-1 digest, zeroizing intermediate padding and schedule buffers.
pub(crate) fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let padded_len = (data.len() + 1 + 8).div_ceil(64) * 64;
    let mut padded = Zeroizing::new(Vec::with_capacity(padded_len));
    padded.extend_from_slice(data);
    padded.push(0x80);
    padded.resize(padded_len - 8, 0);
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 80];
    let (chunks, _) = padded.as_chunks::<64>();
    for chunk in chunks {
        let (words, _) = chunk.as_chunks::<4>();
        for (i, word) in words.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC_u32),
                _ => (b ^ c ^ d, 0xCA62_C1D6u32),
            };
            let mut temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
            temp.zeroize();
        }

        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
        a.zeroize();
        b.zeroize();
        c.zeroize();
        d.zeroize();
        e.zeroize();
    }
    w.zeroize();
    padded.zeroize();

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    h0.zeroize();
    h1.zeroize();
    h2.zeroize();
    h3.zeroize();
    h4.zeroize();
    out
}

/// Computes uppercase 40-char SHA-1 hex digest while zeroizing the raw digest bytes.
pub(crate) fn sha1_upper_hex(data: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut digest = sha1(data);
    let mut hex = String::with_capacity(40);
    for b in &digest {
        let _ = write!(&mut hex, "{b:02X}");
    }
    digest.zeroize();
    hex
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{sample_entry, temp_dir};
    use crate::PasswordVault;
    use std::fs;

    #[test]
    fn detects_ciphertext_aad_entry_deletion_and_kdf_tampering() {
        let dir = temp_dir("tamper");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("MasterKey#9999").unwrap();
        vault
            .save(sample_entry(
                "Bank1",
                "https://bank1.example",
                "alice",
                "BankSecret#4200",
            ))
            .unwrap();
        vault
            .save(sample_entry(
                "Bank2",
                "https://bank2.example",
                "bob",
                "BankSecret#9900",
            ))
            .unwrap();
        vault.lock();

        // 1. Entry deletion attack detected by whole-vault HMAC-SHA256!
        let raw = fs::read_to_string(vault.vault_file_path()).unwrap();
        let mut parsed: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
        let orig_entries = parsed.entries.clone();
        parsed.entries.pop();
        fs::write(
            vault.vault_file_path(),
            serde_json::to_string_pretty(&parsed).unwrap(),
        )
        .unwrap();
        let mut deleted_vault = PasswordVault::new(dir.clone());
        assert!(!deleted_vault.unlock("MasterKey#9999").unwrap());

        // 2. Entry ID swap attack detected by GCM AAD + MAC!
        parsed.entries = orig_entries;
        let id0 = parsed.entries[0].id.clone();
        parsed.entries[0].id = parsed.entries[1].id.clone();
        parsed.entries[1].id = id0;
        fs::write(
            vault.vault_file_path(),
            serde_json::to_string_pretty(&parsed).unwrap(),
        )
        .unwrap();
        let mut swapped_vault = PasswordVault::new(dir.clone());
        assert!(!swapped_vault.unlock("MasterKey#9999").unwrap());

        // 3. Out-of-bounds KDF log_n rejected before scrypt runs
        let mut kdf_bad: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
        kdf_bad.kdf.log_n = 28;
        fs::write(
            vault.vault_file_path(),
            serde_json::to_string_pretty(&kdf_bad).unwrap(),
        )
        .unwrap();
        let mut bad_kdf_vault = PasswordVault::new(dir.clone());
        assert!(bad_kdf_vault.unlock("MasterKey#9999").is_err());

        // File on disk still unlocks with NewMaster#2027
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sha1_matches_fips_180_4_vectors() {
        assert_eq!(
            sha1_upper_hex(b""),
            "DA39A3EE5E6B4B0D3255BFEF95601890AFD80709"
        );
        assert_eq!(
            sha1_upper_hex(b"abc"),
            "A9993E364706816ABA3E25717850C26C9CD0D89D"
        );
        assert_eq!(
            sha1_upper_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "84983E441C3BD26EBAAE4AA1F95129E5E54670F1"
        );
    }

    #[test]
    fn rejects_scrypt_r_above_8_and_updated_at_tampering() {
        let dir = temp_dir("rsec18-crypto");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("MasterKey#9999").unwrap();
        vault.lock();

        let raw = fs::read_to_string(vault.vault_file_path()).unwrap();
        let mut bad_r: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
        bad_r.kdf.r = 9;
        assert!(validate_kdf_meta(&bad_r.kdf).is_err());

        // Capped scrypt log_n (> 18) and memory product (> 256 MiB) must be rejected before allocation
        let mut bad_log_n: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
        bad_log_n.kdf.log_n = 19;
        bad_log_n.kdf.r = 1;
        bad_log_n.kdf.p = 1;
        assert!(validate_kdf_meta(&bad_log_n.kdf).is_err());

        let mut bad_mem_prod: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
        bad_mem_prod.kdf.log_n = 18;
        bad_mem_prod.kdf.r = 8;
        bad_mem_prod.kdf.p = 4; // 128 * 2^18 * 8 * 4 = 1 GiB > 256 MiB cap
        assert!(validate_kdf_meta(&bad_mem_prod.kdf).is_err());

        let mut bad_ts: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
        bad_ts.updated_at = bad_ts.updated_at.saturating_add(1);
        fs::write(
            vault.vault_file_path(),
            serde_json::to_string_pretty(&bad_ts).unwrap(),
        )
        .unwrap();
        let mut reloaded = PasswordVault::new(dir.clone());
        assert!(!reloaded.unlock("MasterKey#9999").unwrap());

        assert!(constant_time_eq(b"aether-secret", b"aether-secret"));
        assert!(!constant_time_eq(b"aether-secret", b"aether-secreX"));
        assert!(!constant_time_eq(b"short", b"longer"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hmac_sha256_matches_rfc4231_vectors_and_decrypted_data_transfers_cleanly() {
        // RFC 4231 Test Case 2: key = "Jefe", data = "what do ya want for nothing?"
        let mac_short = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            mac_short,
            [
                0x5b, 0xdc, 0xc1, 0x46, 0xbf, 0x60, 0x75, 0x4e, 0x6a, 0x04, 0x24, 0x26, 0x08, 0x95,
                0x75, 0xc7, 0x5a, 0x00, 0x3f, 0x08, 0x9d, 0x27, 0x39, 0x83, 0x9d, 0xec, 0x58, 0xb9,
                0x64, 0xec, 0x38, 0x43,
            ]
        );

        // RFC 4231 Test Case 6: key > block size (131 bytes of 0xaa)
        let long_key = [0xaau8; 131];
        let mac_long = hmac_sha256(
            &long_key,
            b"Test Using Larger Than Block-Size Key - Hash Key First",
        );
        assert_eq!(
            mac_long,
            [
                0x60, 0xe4, 0x31, 0x59, 0x1e, 0xe0, 0xb6, 0x7f, 0x0d, 0x8a, 0x26, 0xaa, 0xcb, 0xf5,
                0xb7, 0x7f, 0x8e, 0x0b, 0xc6, 0x21, 0x37, 0x28, 0xc5, 0x14, 0x05, 0x46, 0x04, 0x0f,
                0x0e, 0xe3, 0x7f, 0x54,
            ]
        );

        // DecryptedVaultData transfers ownership intact via `take_into` and drops cleanly on early exit
        let mut guard = DecryptedVaultData::default();
        let entry = sample_entry("Test", "https://example.com", "alice", "Secret#123456");
        guard.entries.insert("e1".to_string(), entry);
        let (entries, cards, addresses) = guard.take_into();
        assert_eq!(entries.len(), 1);
        assert!(cards.is_empty());
        assert!(addresses.is_empty());

        let mut drop_guard = DecryptedVaultData {
            entries,
            cards,
            addresses,
            passkeys: HashMap::new(),
            ssh_keys: HashMap::new(),
            api_secrets: HashMap::new(),
        };
        drop_guard.entries.get_mut("e1").unwrap().password = "WillZeroizeOnDrop".to_string();
        drop(drop_guard);
    }
}
