//! KDF validation, AES-256-GCM encryption, domain-separated AAD, HMAC/SHA-1, and zeroization.

use std::collections::HashMap;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use hmac::{Hmac, Mac};
use rand::rngs::OsRng;
use rand::RngCore;
use scrypt::{scrypt, Params as ScryptParams};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use aether_core::models::{VaultAddress, VaultCard, VaultEntry};

use super::{EncryptedBlob, KdfMeta, KEY_LEN, SALT_LEN};

type HmacSha256 = Hmac<Sha256>;
const MIN_SCRYPT_LOG_N: u8 = 12;
const MAX_SCRYPT_LOG_N: u8 = 18;
const MIN_SCRYPT_R: u32 = 1;
const MAX_SCRYPT_R: u32 = 8;
const MIN_SCRYPT_P: u32 = 1;
const MAX_SCRYPT_P: u32 = 4;
const MAX_SCRYPT_MEM_BYTES: u64 = 256 * 1024 * 1024; // 256 MiB cap
const NONCE_LEN: usize = 12;

pub(crate) fn random_salt() -> [u8; SALT_LEN] {
    let mut salt = [0u8; SALT_LEN];
    OsRng.fill_bytes(&mut salt);
    salt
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
    for tag in &mut entry.tags {
        tag.zeroize();
    }
    entry.tags.clear();
    if let Some(ref mut cat) = entry.category {
        cat.zeroize();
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

/// Constant-time equality comparison delegated to [`aether_core::crypto_util::constant_time_eq`].
pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    aether_core::crypto_util::constant_time_eq(a, b)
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
