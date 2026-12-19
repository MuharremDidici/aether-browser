//! Persisted vault file verification, collection encryption, atomic writes, and whole-vault MAC.

use std::collections::HashMap;
use std::path::Path;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::Serialize;
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use aether_core::models::{now_millis, VaultAddress, VaultCard, VaultEntry};

use super::primitives::{
    address_aad_bytes, api_secret_aad_bytes, card_aad_bytes, constant_time_eq,
    decrypt_bytes_with_aad, derive_key, encrypt_bytes_with_aad, entry_aad_bytes, hmac_sha256,
    passkey_aad_bytes, ssh_key_aad_bytes, validate_kdf_meta, zeroize_addresses_map,
    zeroize_cards_map, zeroize_entries_map,
};
use super::{
    KdfMeta, PersistedVaultEntry, PersistedVaultFile, KEY_LEN, VAULT_VERSION, VAULT_VERSION_V4,
};
use crate::dev_secrets::{
    zeroize_api_secrets_map, zeroize_ssh_keys_map, VaultApiSecret, VaultSshKey,
};
use crate::passkeys::{zeroize_passkeys_map, VaultPasskeyEntry};

const VERIFIER_PLAINTEXT: &[u8] = b"aether-vault-v2-verified";
const VERIFIER_AAD: &[u8] = b"aether-vault:v2:verifier";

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
