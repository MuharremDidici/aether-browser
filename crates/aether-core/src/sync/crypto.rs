//! Key derivation (`scrypt`, `HKDF-SHA256`), recovery secrets, and `SyncEnvelope` v1 AEAD/MAC.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use hmac::{Hmac, Mac};
use rand::rngs::OsRng;
use rand::RngCore;
use scrypt::{scrypt, Params as ScryptParams};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

use super::sanitize::{sanitize_snapshot_for_export, sanitize_snapshot_on_import};
use super::types::{SyncEnvelope, SyncKdfMeta, SyncSnapshot, SyncSubkeys};
use super::{
    MAX_SCRYPT_LOG_N, MAX_SCRYPT_MEM_BYTES, MAX_SCRYPT_P, MAX_SCRYPT_R, MAX_SYNC_BUNDLE_BYTES,
    MIN_SCRYPT_LOG_N, MIN_SCRYPT_P, MIN_SCRYPT_R, MIN_SYNC_PASSPHRASE_LEN, SYNC_ENVELOPE_VERSION,
    SYNC_KEY_LEN, SYNC_MAX_SALT_LEN, SYNC_MIN_SALT_LEN, SYNC_NONCE_LEN, SYNC_SALT_LEN,
};

type HmacSha256 = Hmac<Sha256>;

/// **Legacy import compatibility only.** Derives a deterministic 32-byte pairing salt from
/// `secret` (`SHA-256("aether-sync:v1:deterministic-salt:" || normalized_secret)`).
/// New vault setups MUST use [`random_sync_salt`] / [`generate_random_sync_keys`] and transfer
/// `(salt, kdf, root_key)` via X25519 pairing or recovery bundle so passphrase equality is never
/// leaked and cross-user precomputation is prevented.
pub fn derive_deterministic_sync_salt(secret: &str) -> [u8; SYNC_SALT_LEN] {
    let mut hasher = Sha256::new();
    hasher.update(b"aether-sync:v1:deterministic-salt:");
    if let Ok(norm) = parse_and_normalize_recovery_secret(secret) {
        hasher.update(norm.as_bytes());
    } else {
        hasher.update(secret.as_bytes());
    }
    hasher.finalize().into()
}

/// Generates fresh per-vault random-salt sync material `(kdf, root_key, namespace_id)`.
pub fn generate_random_sync_keys(
    passphrase_or_secret: &str,
    is_recovery_secret: bool,
) -> Result<(SyncKdfMeta, Zeroizing<[u8; SYNC_KEY_LEN]>, String), String> {
    let normalized = normalize_sync_secret(passphrase_or_secret, is_recovery_secret)?;
    let salt = random_sync_salt();
    let kdf = SyncKdfMeta::new_scrypt(&salt);
    let root_key = derive_sync_root_key(&normalized, &salt, kdf.log_n, kdf.r, kdf.p)?;
    let subkeys = derive_sync_subkeys(&root_key, &salt)?;
    Ok((kdf, root_key, subkeys.namespace_id))
}

/// **Legacy import compatibility only.** Derives deterministic multi-device pairing material
/// `(kdf, root_key, namespace_id)` from a passphrase or 256-bit recovery secret.
/// New setups must use [`generate_random_sync_keys`].
pub fn derive_sync_pairing_keys(
    passphrase_or_secret: &str,
    is_recovery_secret: bool,
) -> Result<(SyncKdfMeta, Zeroizing<[u8; SYNC_KEY_LEN]>, String), String> {
    let normalized = normalize_sync_secret(passphrase_or_secret, is_recovery_secret)?;
    let salt = derive_deterministic_sync_salt(&normalized);
    let kdf = SyncKdfMeta::new_scrypt(&salt);
    let root_key = derive_sync_root_key(&normalized, &salt, kdf.log_n, kdf.r, kdf.p)?;
    let subkeys = derive_sync_subkeys(&root_key, &salt)?;
    Ok((kdf, root_key, subkeys.namespace_id))
}

/// Returns `true` if `candidate` weakens any `scrypt` cost parameter relative to `current`.
pub fn is_kdf_downgrade(current: &SyncKdfMeta, candidate: &SyncKdfMeta) -> bool {
    candidate.log_n < current.log_n || candidate.r < current.r || candidate.p < current.p
}

/// Derives a domain-separated 32-byte AES-256-GCM subkey for a specific Sync wire format
/// (`delta-v2`, `checkpoint-v2`, `send-tab`) so distinct formats never share a nonce space.
pub fn derive_sync_format_key(
    base_key: &[u8; SYNC_KEY_LEN],
    domain: &[u8],
) -> Zeroizing<[u8; SYNC_KEY_LEN]> {
    let prk = hkdf_sha256_extract(b"aether-sync:v2:format-subkey-salt", base_key);
    let mut out = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    let _ = hkdf_sha256_expand(&prk, domain, &mut *out);
    out
}

/// Generates a random 32-byte salt suitable for `scrypt`.
pub fn random_sync_salt() -> [u8; SYNC_SALT_LEN] {
    let mut salt = [0u8; SYNC_SALT_LEN];
    OsRng.fill_bytes(&mut salt);
    salt
}

/// Generates a 256-bit (32-byte) recovery secret formatted as
/// `AETHER-XXXXXXXX-...-XXXX` (8 x 8 hex chars + 4-hex SHA-256 checksum).
pub fn generate_recovery_secret() -> Zeroizing<String> {
    let mut raw = Zeroizing::new([0u8; 32]);
    OsRng.fill_bytes(&mut *raw);
    Zeroizing::new(format_recovery_secret(&raw))
}

fn format_recovery_secret(raw: &[u8; 32]) -> String {
    let checksum = recovery_secret_checksum(raw);
    let mut hex_payload = String::with_capacity(64);
    for b in raw {
        hex_payload.push_str(&format!("{b:02X}"));
    }
    let mut out = String::from("AETHER");
    for chunk in hex_payload.as_bytes().chunks(8) {
        out.push('-');
        out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
    }
    out.push('-');
    out.push_str(&format!("{:02X}{:02X}", checksum[0], checksum[1]));
    out
}

fn recovery_secret_checksum(raw: &[u8; 32]) -> [u8; 2] {
    let mut hasher = Sha256::new();
    hasher.update(b"aether-sync:recovery-secret-v1:");
    hasher.update(raw);
    let digest = hasher.finalize();
    [digest[0], digest[1]]
}

/// Validates and canonicalizes a 256-bit recovery secret with checksum verification.
pub fn parse_and_normalize_recovery_secret(raw_input: &str) -> Result<Zeroizing<String>, String> {
    let mut cleaned: Zeroizing<String> = Zeroizing::new(
        raw_input
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .collect::<String>()
            .to_ascii_uppercase(),
    );
    if let Some(stripped) = cleaned.strip_prefix("AETHER") {
        *cleaned = stripped.to_string();
    }
    if cleaned.len() != 68 || !cleaned.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid 256-bit recovery secret format".to_string());
    }
    let mut raw_bytes = Zeroizing::new([0u8; 32]);
    for i in 0..32 {
        let pair = &cleaned[i * 2..i * 2 + 2];
        raw_bytes[i] = u8::from_str_radix(pair, 16)
            .map_err(|_| "Invalid hex digit in recovery secret".to_string())?;
    }
    let cs0 = u8::from_str_radix(&cleaned[64..66], 16)
        .map_err(|_| "Invalid checksum in recovery secret".to_string())?;
    let cs1 = u8::from_str_radix(&cleaned[66..68], 16)
        .map_err(|_| "Invalid checksum in recovery secret".to_string())?;
    let expected = recovery_secret_checksum(&raw_bytes);
    if !constant_time_eq(&[cs0, cs1], &expected) {
        return Err("Recovery secret checksum verification failed".to_string());
    }
    Ok(Zeroizing::new(format_recovery_secret(&raw_bytes)))
}

/// Normalizes either a user passphrase (`>= 12` chars) or a 256-bit recovery secret.
pub fn normalize_sync_secret(
    input: &str,
    is_recovery_secret: bool,
) -> Result<Zeroizing<String>, String> {
    if is_recovery_secret {
        parse_and_normalize_recovery_secret(input)
    } else {
        if input.chars().count() < MIN_SYNC_PASSPHRASE_LEN {
            return Err(format!(
                "Sync passphrase must be at least {MIN_SYNC_PASSPHRASE_LEN} characters"
            ));
        }
        Ok(Zeroizing::new(input.to_string()))
    }
}

/// Constant-time equality comparison backed by `subtle::ConstantTimeEq`.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    bool::from(a.ct_eq(b))
}

/// Validates `scrypt` parameters against DoS / OOM bounds (`<= 256 MiB`).
pub fn validate_scrypt_params(log_n: u8, r: u32, p: u32) -> Result<(), String> {
    if !(MIN_SCRYPT_LOG_N..=MAX_SCRYPT_LOG_N).contains(&log_n) {
        return Err(format!(
            "Sync KDF log_n {log_n} outside allowed range {MIN_SCRYPT_LOG_N}..={MAX_SCRYPT_LOG_N}"
        ));
    }
    if !(MIN_SCRYPT_R..=MAX_SCRYPT_R).contains(&r) {
        return Err(format!(
            "Sync KDF r {r} outside allowed range {MIN_SCRYPT_R}..={MAX_SCRYPT_R}"
        ));
    }
    if !(MIN_SCRYPT_P..=MAX_SCRYPT_P).contains(&p) {
        return Err(format!(
            "Sync KDF p {p} outside allowed range {MIN_SCRYPT_P}..={MAX_SCRYPT_P}"
        ));
    }
    let n = 1u64
        .checked_shl(log_n as u32)
        .ok_or_else(|| "Sync KDF log_n overflow".to_string())?;
    let mem_bytes = 128u64
        .checked_mul(n)
        .and_then(|v| v.checked_mul(r as u64))
        .and_then(|v| v.checked_mul(p as u64))
        .ok_or_else(|| "Sync KDF memory product overflow".to_string())?;
    if mem_bytes > MAX_SCRYPT_MEM_BYTES {
        return Err(format!(
            "Sync KDF memory cost {mem_bytes} bytes exceeds cap of {MAX_SCRYPT_MEM_BYTES} bytes"
        ));
    }
    Ok(())
}

/// Validates `SyncKdfMeta` and returns the decoded salt bytes.
pub fn validate_sync_kdf_meta(kdf: &SyncKdfMeta) -> Result<Vec<u8>, String> {
    if kdf.algorithm != "scrypt" {
        return Err(format!("Unsupported sync KDF algorithm: {}", kdf.algorithm));
    }
    validate_scrypt_params(kdf.log_n, kdf.r, kdf.p)?;
    if kdf.key_len != SYNC_KEY_LEN {
        return Err(format!("Invalid sync KDF key_len: {}", kdf.key_len));
    }
    let salt = B64
        .decode(&kdf.salt)
        .map_err(|e| format!("Invalid sync KDF salt encoding: {e}"))?;
    if salt.len() < SYNC_MIN_SALT_LEN {
        return Err(format!(
            "Sync KDF salt too short ({} bytes, minimum {SYNC_MIN_SALT_LEN})",
            salt.len()
        ));
    }
    if salt.len() > SYNC_MAX_SALT_LEN {
        return Err("Sync KDF salt exceeds maximum allowed length".to_string());
    }
    Ok(salt)
}

/// Derives the 32-byte `sync_root_key` via `scrypt`.
pub fn derive_sync_root_key(
    secret: &str,
    salt: &[u8],
    log_n: u8,
    r: u32,
    p: u32,
) -> Result<Zeroizing<[u8; SYNC_KEY_LEN]>, String> {
    validate_scrypt_params(log_n, r, p)?;
    if salt.len() < SYNC_MIN_SALT_LEN || salt.len() > SYNC_MAX_SALT_LEN {
        return Err("Sync salt length out of bounds".to_string());
    }
    let params = ScryptParams::new(log_n, r, p, SYNC_KEY_LEN)
        .map_err(|e| format!("Invalid scrypt parameters: {e}"))?;
    let mut key = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    scrypt(secret.as_bytes(), salt, &params, &mut *key)
        .map_err(|e| format!("scrypt key derivation failed: {e}"))?;
    Ok(key)
}

/// RFC 5869 `HKDF-Extract(salt, IKM) -> PRK` using `HMAC-SHA256`.
pub fn hkdf_sha256_extract(salt: &[u8], ikm: &[u8]) -> Zeroizing<[u8; 32]> {
    let effective_salt = if salt.is_empty() {
        &[0u8; 32][..]
    } else {
        salt
    };
    let mut mac = <HmacSha256 as Mac>::new_from_slice(effective_salt)
        .expect("HMAC-SHA256 accepts any key length");
    mac.update(ikm);
    let bytes = mac.finalize().into_bytes();
    let mut prk = Zeroizing::new([0u8; 32]);
    prk.copy_from_slice(&bytes);
    prk
}

/// RFC 5869 `HKDF-Expand(PRK, info, L) -> OKM` using `HMAC-SHA256`.
pub fn hkdf_sha256_expand(prk: &[u8; 32], info: &[u8], out: &mut [u8]) -> Result<(), String> {
    const HASH_LEN: usize = 32;
    if out.len() > 255 * HASH_LEN {
        return Err("HKDF-Expand requested output length exceeds RFC 5869 limit".to_string());
    }
    if out.is_empty() {
        return Ok(());
    }
    let mut t = Zeroizing::new([0u8; HASH_LEN]);
    let mut t_len = 0usize;
    let mut offset = 0usize;
    let mut counter: u8 = 1;
    while offset < out.len() {
        let mut mac =
            <HmacSha256 as Mac>::new_from_slice(prk).expect("HMAC-SHA256 accepts 32-byte PRK");
        if t_len > 0 {
            mac.update(&t[..t_len]);
        }
        mac.update(info);
        mac.update(&[counter]);
        let block = mac.finalize().into_bytes();
        t.copy_from_slice(&block);
        t_len = HASH_LEN;
        let take = (out.len() - offset).min(HASH_LEN);
        out[offset..offset + take].copy_from_slice(&t[..take]);
        offset += take;
        counter = counter
            .checked_add(1)
            .ok_or_else(|| "HKDF-Expand counter overflow".to_string())?;
    }
    Ok(())
}

/// Derives `enc_key`, `mac_key`, per-format AES-256-GCM subkeys (`delta_v2_key`,
/// `checkpoint_v2_key`, `send_tab_key`), and opaque 32-hex `namespace_id` from
/// `sync_root_key` + `sync_salt`.
pub fn derive_sync_subkeys(
    sync_root_key: &[u8; SYNC_KEY_LEN],
    sync_salt: &[u8],
) -> Result<SyncSubkeys, String> {
    if sync_salt.len() < SYNC_MIN_SALT_LEN {
        return Err("Sync salt too short for subkey derivation".to_string());
    }
    let prk = hkdf_sha256_extract(sync_salt, sync_root_key);

    let mut enc_key = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    hkdf_sha256_expand(&prk, b"aether-sync:v1:aes-256-gcm", &mut *enc_key)?;

    let mut mac_key = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    hkdf_sha256_expand(&prk, b"aether-sync:v1:envelope-mac", &mut *mac_key)?;

    let mut delta_v2_key = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    hkdf_sha256_expand(&prk, b"aether-sync:v2:delta-aes-256-gcm", &mut *delta_v2_key)?;

    let mut checkpoint_v2_key = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    hkdf_sha256_expand(
        &prk,
        b"aether-sync:v2:checkpoint-aes-256-gcm",
        &mut *checkpoint_v2_key,
    )?;

    let mut send_tab_key = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    hkdf_sha256_expand(
        &prk,
        b"aether-sync:v2:send-tab-aes-256-gcm",
        &mut *send_tab_key,
    )?;

    let mut ns_raw = [0u8; 16];
    hkdf_sha256_expand(&prk, b"aether-sync:v1:byos-namespace-id", &mut ns_raw)?;
    let mut namespace_id = String::with_capacity(32);
    for b in ns_raw {
        namespace_id.push_str(&format!("{b:02x}"));
    }

    Ok(SyncSubkeys {
        enc_key,
        mac_key,
        delta_v2_key,
        checkpoint_v2_key,
        send_tab_key,
        namespace_id,
    })
}

/// Builds the canonical AES-256-GCM AAD for a `SyncEnvelope`.
pub fn build_sync_aad(
    version: u32,
    namespace_id: &str,
    device_id: &str,
    revision: u64,
    created_at_ms: u64,
) -> Vec<u8> {
    format!("aether-sync:v{version}:{namespace_id}:{device_id}:{revision}:{created_at_ms}")
        .into_bytes()
}

fn hmac_sha256(key: &[u8; 32], msg: &[u8]) -> [u8; 32] {
    let mut mac =
        <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC-SHA256 accepts 32-byte key");
    mac.update(msg);
    let bytes = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    out
}

/// Computes the canonical HMAC-SHA256 tag over `SyncEnvelope` metadata, nonce, and ciphertext.
pub fn compute_envelope_mac(env: &SyncEnvelope, mac_key: &[u8; 32]) -> String {
    let mut msg = Zeroizing::new(Vec::with_capacity(
        128 + env.namespace_id.len()
            + env.device_id.len()
            + env.kdf.salt.len()
            + env.nonce.len()
            + env.ciphertext.len(),
    ));
    msg.extend_from_slice(b"aether-sync:envelope-mac:v1");
    msg.extend_from_slice(&env.version.to_le_bytes());
    msg.extend_from_slice(&(env.namespace_id.len() as u64).to_le_bytes());
    msg.extend_from_slice(env.namespace_id.as_bytes());
    msg.extend_from_slice(&(env.device_id.len() as u64).to_le_bytes());
    msg.extend_from_slice(env.device_id.as_bytes());
    msg.extend_from_slice(&env.revision.to_le_bytes());
    msg.extend_from_slice(&env.created_at_ms.to_le_bytes());
    msg.extend_from_slice(&(env.kdf.algorithm.len() as u64).to_le_bytes());
    msg.extend_from_slice(env.kdf.algorithm.as_bytes());
    msg.extend_from_slice(&(env.kdf.salt.len() as u64).to_le_bytes());
    msg.extend_from_slice(env.kdf.salt.as_bytes());
    msg.push(env.kdf.log_n);
    msg.extend_from_slice(&env.kdf.r.to_le_bytes());
    msg.extend_from_slice(&env.kdf.p.to_le_bytes());
    msg.extend_from_slice(&(env.kdf.key_len as u64).to_le_bytes());
    msg.extend_from_slice(&(env.nonce.len() as u64).to_le_bytes());
    msg.extend_from_slice(env.nonce.as_bytes());
    msg.extend_from_slice(&(env.ciphertext.len() as u64).to_le_bytes());
    msg.extend_from_slice(env.ciphertext.as_bytes());

    let mut tag = hmac_sha256(mac_key, &msg);
    let encoded = B64.encode(tag);
    tag.zeroize();
    encoded
}

/// Seals a `SyncSnapshot` into a `SyncEnvelope` v1 using a derived `sync_root_key` and `SyncKdfMeta`.
pub fn seal_snapshot_with_root_key(
    snapshot: &SyncSnapshot,
    sync_root_key: &[u8; SYNC_KEY_LEN],
    kdf: SyncKdfMeta,
    device_id: &str,
    revision: u64,
    created_at_ms: u64,
) -> Result<SyncEnvelope, String> {
    let salt = validate_sync_kdf_meta(&kdf)?;
    let subkeys = derive_sync_subkeys(sync_root_key, &salt)?;
    let aad = build_sync_aad(
        SYNC_ENVELOPE_VERSION,
        &subkeys.namespace_id,
        device_id,
        revision,
        created_at_ms,
    );

    let sanitized_snapshot = sanitize_snapshot_for_export(snapshot);
    let plaintext = Zeroizing::new(
        serde_json::to_vec(&sanitized_snapshot)
            .map_err(|e| format!("Failed to serialize sync snapshot: {e}"))?,
    );

    let cipher = Aes256Gcm::new_from_slice(&*subkeys.enc_key)
        .map_err(|e| format!("Failed to initialize sync AES-256-GCM cipher: {e}"))?;
    let mut nonce_bytes = [0u8; SYNC_NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: &plaintext,
                aad: &aad,
            },
        )
        .map_err(|e| format!("Sync AES-256-GCM encryption failed: {e}"))?;

    let mut env = SyncEnvelope {
        version: SYNC_ENVELOPE_VERSION,
        namespace_id: subkeys.namespace_id,
        device_id: device_id.to_string(),
        revision,
        created_at_ms,
        kdf,
        nonce: B64.encode(nonce_bytes),
        ciphertext: B64.encode(ciphertext),
        integrity_mac: String::new(),
    };
    env.integrity_mac = compute_envelope_mac(&env, &subkeys.mac_key);

    let serialized_len = serde_json::to_vec(&env)
        .map_err(|e| format!("Failed to measure sync envelope size: {e}"))?
        .len();
    if serialized_len > MAX_SYNC_BUNDLE_BYTES {
        return Err(format!(
            "Sync bundle exceeds maximum allowed size of {MAX_SYNC_BUNDLE_BYTES} bytes"
        ));
    }
    Ok(env)
}

/// Seals a `SyncSnapshot` directly from a passphrase or 256-bit recovery secret
/// using a fresh random per-bundle salt and fresh random AES-GCM nonce.
pub fn seal_snapshot_with_passphrase(
    snapshot: &SyncSnapshot,
    passphrase_or_secret: &str,
    is_recovery_secret: bool,
    device_id: &str,
    revision: u64,
    created_at_ms: u64,
) -> Result<SyncEnvelope, String> {
    let normalized = normalize_sync_secret(passphrase_or_secret, is_recovery_secret)?;
    let salt = random_sync_salt();
    let kdf = SyncKdfMeta::new_scrypt(&salt);
    let root_key = derive_sync_root_key(&normalized, &salt, kdf.log_n, kdf.r, kdf.p)?;
    seal_snapshot_with_root_key(snapshot, &root_key, kdf, device_id, revision, created_at_ms)
}

/// Parses and validates structural + KDF bounds on raw `SyncEnvelope` JSON bytes (`<= 32 MiB`).
pub fn parse_and_validate_envelope_bytes(bytes: &[u8]) -> Result<SyncEnvelope, String> {
    if bytes.len() > MAX_SYNC_BUNDLE_BYTES {
        return Err(format!(
            "Sync bundle exceeds maximum allowed size of {MAX_SYNC_BUNDLE_BYTES} bytes"
        ));
    }
    let env: SyncEnvelope =
        serde_json::from_slice(bytes).map_err(|e| format!("Invalid sync envelope JSON: {e}"))?;
    validate_envelope_structure(&env)?;
    Ok(env)
}

/// Validates version, KDF parameters (`<= 256 MiB`), nonce length, and non-empty MAC before crypto.
pub fn validate_envelope_structure(env: &SyncEnvelope) -> Result<Vec<u8>, String> {
    if env.version != SYNC_ENVELOPE_VERSION {
        return Err(format!(
            "Unsupported sync envelope version: {}",
            env.version
        ));
    }
    if env.namespace_id.trim().is_empty() || env.device_id.trim().is_empty() {
        return Err("Sync envelope missing namespaceId or deviceId".to_string());
    }
    let salt = validate_sync_kdf_meta(&env.kdf)?;
    let nonce = B64
        .decode(&env.nonce)
        .map_err(|e| format!("Invalid sync envelope nonce encoding: {e}"))?;
    if nonce.len() != SYNC_NONCE_LEN {
        return Err("Invalid sync envelope nonce length".to_string());
    }
    if env.ciphertext.trim().is_empty() || env.integrity_mac.trim().is_empty() {
        return Err("Sync envelope missing ciphertext or integrityMac".to_string());
    }
    Ok(salt)
}

/// Verifies HMAC-SHA256 + AES-256-GCM + AAD on `SyncEnvelope` using a derived `sync_root_key`.
pub fn open_envelope_with_root_key(
    env: &SyncEnvelope,
    sync_root_key: &[u8; SYNC_KEY_LEN],
) -> Result<SyncSnapshot, String> {
    let salt = validate_envelope_structure(env)?;
    let subkeys = derive_sync_subkeys(sync_root_key, &salt)?;
    if !constant_time_eq(env.namespace_id.as_bytes(), subkeys.namespace_id.as_bytes()) {
        return Err("Sync envelope namespace mismatch or wrong key".to_string());
    }

    let expected_mac = compute_envelope_mac(env, &subkeys.mac_key);
    if !constant_time_eq(env.integrity_mac.as_bytes(), expected_mac.as_bytes()) {
        return Err("Sync envelope integrity MAC verification failed".to_string());
    }

    let nonce_bytes = B64
        .decode(&env.nonce)
        .map_err(|e| format!("Invalid sync envelope nonce encoding: {e}"))?;
    if nonce_bytes.len() != SYNC_NONCE_LEN {
        return Err("Invalid sync envelope nonce length".to_string());
    }
    let ciphertext = B64
        .decode(&env.ciphertext)
        .map_err(|e| format!("Invalid sync envelope ciphertext encoding: {e}"))?;

    let aad = build_sync_aad(
        env.version,
        &env.namespace_id,
        &env.device_id,
        env.revision,
        env.created_at_ms,
    );
    let cipher = Aes256Gcm::new_from_slice(&*subkeys.enc_key)
        .map_err(|e| format!("Failed to initialize sync AES-256-GCM cipher: {e}"))?;
    let plaintext = Zeroizing::new(
        cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: &ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| "Sync envelope AES-256-GCM authentication failed".to_string())?,
    );

    let snapshot: SyncSnapshot = serde_json::from_slice(&plaintext)
        .map_err(|e| format!("Invalid decrypted sync snapshot JSON: {e}"))?;
    Ok(sanitize_snapshot_on_import(&snapshot))
}

/// Verifies and decrypts `SyncEnvelope` using a passphrase or 256-bit recovery secret.
pub fn open_envelope_with_passphrase(
    env: &SyncEnvelope,
    passphrase_or_secret: &str,
    is_recovery_secret: bool,
) -> Result<SyncSnapshot, String> {
    let salt = validate_envelope_structure(env)?;
    let normalized = normalize_sync_secret(passphrase_or_secret, is_recovery_secret)?;
    let root_key = derive_sync_root_key(&normalized, &salt, env.kdf.log_n, env.kdf.r, env.kdf.p)?;
    open_envelope_with_root_key(env, &root_key)
}
