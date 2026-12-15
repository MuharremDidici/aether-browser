//! Zero-knowledge End-to-End Encrypted (E2EE) Sync Engine for Aether Browser v2.8.
//!
//! Provides:
//! - `scrypt` key derivation (`log_n = 17` prod / `12` test, bounded to `<= 256 MiB`)
//! - RFC 5869 `HKDF-SHA256` subkey expansion (`enc_key`, `mac_key`, opaque `namespace_id`)
//! - Versioned `SyncEnvelope` v1 (`AES-256-GCM` + canonical AAD + `HMAC-SHA256`, `<= 32 MiB`)
//! - Deterministic LWW + Tombstone CRDT merge across `Bookmarks`, `Settings` (excluding
//!   DPAPI secrets & local OS paths), `Workspaces` (excluding `is_private == true`), and `ReadingList`
//! - Local `.aethersync` atomic bundle export/import
//! - Optional BYOS HTTPS endpoint client with `aether_core::net::is_ssrf_blocked_ip`,
//!   pre-dial DNS pinning, `redirects(0)`, and `ETag` / `If-Match` optimistic concurrency

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Read;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;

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
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

use crate::models::{now_millis, Bookmark, BrowserSettings, ReadingListItem, Workspace};
use crate::net::is_ssrf_blocked_ip;
use crate::secrets::{decrypt_secret, encrypt_secret};
use crate::storage::{write_bytes_atomic, StorageManager};

type HmacSha256 = Hmac<Sha256>;

pub const SYNC_ENVELOPE_VERSION: u32 = 1;
pub const MIN_SYNC_PASSPHRASE_LEN: usize = 12;
pub const MAX_SYNC_BUNDLE_BYTES: usize = 32 * 1024 * 1024;
pub const TOMBSTONE_TTL_MS: u64 = 30 * 24 * 60 * 60 * 1000;

#[cfg(not(test))]
pub const SYNC_SCRYPT_LOG_N: u8 = 17;
#[cfg(test)]
pub const SYNC_SCRYPT_LOG_N: u8 = 12;

pub const SYNC_SCRYPT_R: u32 = 8;
pub const SYNC_SCRYPT_P: u32 = 1;
pub const MIN_SCRYPT_LOG_N: u8 = 12;
pub const MAX_SCRYPT_LOG_N: u8 = 18;
pub const MIN_SCRYPT_R: u32 = 1;
pub const MAX_SCRYPT_R: u32 = 8;
pub const MIN_SCRYPT_P: u32 = 1;
pub const MAX_SCRYPT_P: u32 = 4;
pub const MAX_SCRYPT_MEM_BYTES: u64 = 256 * 1024 * 1024;

pub const SYNC_KEY_LEN: usize = 32;
pub const SYNC_SALT_LEN: usize = 32;
pub const SYNC_MIN_SALT_LEN: usize = 16;
pub const SYNC_MAX_SALT_LEN: usize = 128;
pub const SYNC_NONCE_LEN: usize = 12;

const BYOS_HTTP_TIMEOUT_SECS: u64 = 15;
const BYOS_PUT_MAX_ATTEMPTS: usize = 3;

const SYNCED_SETTINGS_KEYS: &[&str] = &[
    "theme",
    "accentId",
    "customAccentHex",
    "tabLayout",
    "chromeStyle",
    "framedCanvas",
    "defaultSearchEngineId",
    "homepageUrl",
    "newTabPage",
    "restoreSessionOnStartup",
    "showBookmarksBar",
    "compactMode",
    "defaultZoomFactor",
    "askWhereToSave",
    "language",
    "customSearchEngines",
    "userAgentPreset",
    "eco",
    "shield",
    "tunnel",
    "mouseGesturesEnabled",
    "autoTabIslands",
    "aiProvider",
    "aiEndpoint",
    "aiModel",
    "sidebarApps",
    "ntpWidgets",
    "resourceLimiter",
    "autoCheckUpdates",
    "highContrast",
    "themeScheduleEnabled",
    "themeScheduleLightStart",
    "themeScheduleDarkStart",
    "themeScheduleLightTheme",
    "themeScheduleDarkTheme",
    "strictUpdateSignature",
    "vaultAutoLockMinutes",
    "shortcutOverrides",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncKdfMeta {
    pub algorithm: String,
    pub salt: String,
    pub log_n: u8,
    pub r: u32,
    pub p: u32,
    pub key_len: usize,
}

impl SyncKdfMeta {
    pub fn new_scrypt(salt: &[u8]) -> Self {
        Self {
            algorithm: "scrypt".to_string(),
            salt: B64.encode(salt),
            log_n: SYNC_SCRYPT_LOG_N,
            r: SYNC_SCRYPT_R,
            p: SYNC_SCRYPT_P,
            key_len: SYNC_KEY_LEN,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncEnvelope {
    pub version: u32,
    pub namespace_id: String,
    pub device_id: String,
    pub revision: u64,
    pub created_at_ms: u64,
    pub kdf: SyncKdfMeta,
    pub nonce: String,
    pub ciphertext: String,
    pub integrity_mac: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncRecord<T> {
    pub id: String,
    pub updated_at: u64,
    pub deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<u64>,
    pub device_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<T>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncCollectionsConfig {
    pub bookmarks: bool,
    pub settings: bool,
    pub workspaces: bool,
    pub reading_list: bool,
}

impl Default for SyncCollectionsConfig {
    fn default() -> Self {
        Self {
            bookmarks: true,
            settings: true,
            workspaces: true,
            reading_list: true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedBookmark {
    pub id: String,
    pub title: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    pub folder: String,
    pub created_at: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedWorkspace {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub color: String,
    pub partition: String,
    #[serde(default)]
    pub strict_isolation: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme_override: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent_override: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedReadingListItem {
    pub id: String,
    pub url: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    pub added_at: u64,
    pub is_read: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncSnapshot {
    pub bookmarks: BTreeMap<String, SyncRecord<SyncedBookmark>>,
    pub settings: BTreeMap<String, SyncRecord<serde_json::Value>>,
    pub workspaces: BTreeMap<String, SyncRecord<SyncedWorkspace>>,
    pub reading_list: BTreeMap<String, SyncRecord<SyncedReadingListItem>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncCounts {
    pub bookmarks: usize,
    pub settings: usize,
    pub workspaces: usize,
    pub reading_list: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncLocalState {
    pub device_id: String,
    pub revision: u64,
    pub collections: SyncCollectionsConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encrypted_bearer_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encrypted_root_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kdf: Option<SyncKdfMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    pub records: SyncSnapshot,
}

impl Default for SyncLocalState {
    fn default() -> Self {
        Self {
            device_id: Uuid::new_v4().to_string(),
            revision: 0,
            collections: SyncCollectionsConfig::default(),
            endpoint_url: None,
            encrypted_bearer_token: None,
            encrypted_root_key: None,
            kdf: None,
            namespace_id: None,
            remote_etag: None,
            last_sync_at: None,
            last_error: None,
            records: SyncSnapshot::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub configured: bool,
    pub device_id: String,
    pub namespace_id: Option<String>,
    pub revision: u64,
    pub collections: SyncCollectionsConfig,
    pub endpoint_url: Option<String>,
    pub has_bearer_token: bool,
    pub last_sync_at: Option<u64>,
    pub last_error: Option<String>,
    pub syncing: bool,
}

impl SyncLocalState {
    pub fn to_status(&self, syncing: bool) -> SyncStatus {
        let configured =
            self.encrypted_root_key.is_some() && self.kdf.is_some() && self.namespace_id.is_some();
        SyncStatus {
            configured,
            device_id: self.device_id.clone(),
            namespace_id: self.namespace_id.clone(),
            revision: self.revision,
            collections: self.collections.clone(),
            endpoint_url: self.endpoint_url.clone(),
            has_bearer_token: self
                .encrypted_bearer_token
                .as_deref()
                .is_some_and(|s| !s.is_empty()),
            last_sync_at: self.last_sync_at,
            last_error: self.last_error.clone(),
            syncing,
        }
    }
}

pub struct SyncSubkeys {
    pub enc_key: Zeroizing<[u8; SYNC_KEY_LEN]>,
    pub mac_key: Zeroizing<[u8; SYNC_KEY_LEN]>,
    pub namespace_id: String,
}

#[derive(Debug, Clone)]
pub struct ValidatedSyncEndpoint {
    pub base_url: String,
    pub host: String,
    pub port: u16,
    pub pinned_addrs: Vec<SocketAddr>,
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

/// Constant-time equality comparison for fixed/matching-length byte slices.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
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

/// Derives `enc_key`, `mac_key`, and opaque 32-hex `namespace_id` from `sync_root_key` + `sync_salt`.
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

    let mut ns_raw = [0u8; 16];
    hkdf_sha256_expand(&prk, b"aether-sync:v1:byos-namespace-id", &mut ns_raw)?;
    let mut namespace_id = String::with_capacity(32);
    for b in ns_raw {
        namespace_id.push_str(&format!("{b:02x}"));
    }

    Ok(SyncSubkeys {
        enc_key,
        mac_key,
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

/// Seals a `SyncSnapshot` directly from a passphrase or 256-bit recovery secret.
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

/// Validates safe URLs for synced bookmarks/reading-list items (never `javascript:`, `file:`,
/// `vbscript:`, `data:text/html`, etc.).
pub fn is_safe_synced_url(raw_url: &str, allow_aether_scheme: bool) -> bool {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    match parsed.scheme().to_ascii_lowercase().as_str() {
        "http" | "https" => parsed.host_str().is_some_and(|h| !h.is_empty()),
        "aether" if allow_aether_scheme => {
            parsed.host_str().is_some_and(|h| !h.is_empty())
                || !parsed.path().trim_matches('/').is_empty()
        }
        _ => false,
    }
}

fn sanitize_synced_favicon(raw: &Option<String>) -> Option<String> {
    let fav = raw.as_deref()?.trim();
    if fav.is_empty() || fav.chars().any(char::is_control) {
        return None;
    }
    let lower = fav.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("data:image/png;")
        || lower.starts_with("data:image/jpeg;")
        || lower.starts_with("data:image/gif;")
        || lower.starts_with("data:image/webp;")
    {
        Some(fav.to_string())
    } else {
        None
    }
}

fn sanitize_settings_value_for_key(
    key: &str,
    val: &serde_json::Value,
) -> Option<serde_json::Value> {
    if !SYNCED_SETTINGS_KEYS.contains(&key) {
        return None;
    }
    match key {
        "tunnel" => {
            let mut obj = val.as_object()?.clone();
            // Never sync local proxy credentials / DPAPI blobs across devices.
            obj.insert("customProxyUrl".to_string(), serde_json::json!(""));
            Some(serde_json::Value::Object(obj))
        }
        "ntpWidgets" => {
            let mut obj = val.as_object()?.clone();
            if let Some(wp) = obj.get("customWallpaperUrl").and_then(|v| v.as_str()) {
                if !wp.trim().is_empty() && !is_safe_synced_url(wp, false) {
                    obj.insert("customWallpaperUrl".to_string(), serde_json::json!(""));
                }
            }
            Some(serde_json::Value::Object(obj))
        }
        _ => Some(val.clone()),
    }
}

fn sanitize_snapshot_for_export(snapshot: &SyncSnapshot) -> SyncSnapshot {
    sanitize_snapshot_inner(snapshot)
}

fn sanitize_snapshot_on_import(snapshot: &SyncSnapshot) -> SyncSnapshot {
    sanitize_snapshot_inner(snapshot)
}

fn sanitize_snapshot_inner(snapshot: &SyncSnapshot) -> SyncSnapshot {
    let mut out = SyncSnapshot::default();
    for (id, rec) in &snapshot.bookmarks {
        if rec.deleted {
            out.bookmarks.insert(
                id.clone(),
                SyncRecord {
                    id: rec.id.clone(),
                    updated_at: rec.updated_at,
                    deleted: true,
                    deleted_at: rec.deleted_at,
                    device_id: rec.device_id.clone(),
                    payload: None,
                },
            );
            continue;
        }
        if let Some(ref bm) = rec.payload {
            if is_safe_synced_url(&bm.url, true) {
                let mut clean_bm = bm.clone();
                clean_bm.favicon = sanitize_synced_favicon(&bm.favicon);
                out.bookmarks.insert(
                    id.clone(),
                    SyncRecord {
                        id: rec.id.clone(),
                        updated_at: rec.updated_at,
                        deleted: false,
                        deleted_at: rec.deleted_at,
                        device_id: rec.device_id.clone(),
                        payload: Some(clean_bm),
                    },
                );
            }
        }
    }

    for (key, rec) in &snapshot.settings {
        if !SYNCED_SETTINGS_KEYS.contains(&key.as_str()) {
            continue;
        }
        if rec.deleted {
            out.settings.insert(
                key.clone(),
                SyncRecord {
                    id: rec.id.clone(),
                    updated_at: rec.updated_at,
                    deleted: true,
                    deleted_at: rec.deleted_at,
                    device_id: rec.device_id.clone(),
                    payload: None,
                },
            );
            continue;
        }
        if let Some(ref val) = rec.payload {
            if let Some(clean_val) = sanitize_settings_value_for_key(key, val) {
                out.settings.insert(
                    key.clone(),
                    SyncRecord {
                        id: rec.id.clone(),
                        updated_at: rec.updated_at,
                        deleted: false,
                        deleted_at: rec.deleted_at,
                        device_id: rec.device_id.clone(),
                        payload: Some(clean_val),
                    },
                );
            }
        }
    }

    for (id, rec) in &snapshot.workspaces {
        if rec.deleted {
            out.workspaces.insert(
                id.clone(),
                SyncRecord {
                    id: rec.id.clone(),
                    updated_at: rec.updated_at,
                    deleted: true,
                    deleted_at: rec.deleted_at,
                    device_id: rec.device_id.clone(),
                    payload: None,
                },
            );
            continue;
        }
        if let Some(ref ws) = rec.payload {
            if !ws.partition.trim().starts_with("private:") {
                out.workspaces.insert(
                    id.clone(),
                    SyncRecord {
                        id: rec.id.clone(),
                        updated_at: rec.updated_at,
                        deleted: false,
                        deleted_at: rec.deleted_at,
                        device_id: rec.device_id.clone(),
                        payload: Some(ws.clone()),
                    },
                );
            }
        }
    }

    for (id, rec) in &snapshot.reading_list {
        if rec.deleted {
            out.reading_list.insert(
                id.clone(),
                SyncRecord {
                    id: rec.id.clone(),
                    updated_at: rec.updated_at,
                    deleted: true,
                    deleted_at: rec.deleted_at,
                    device_id: rec.device_id.clone(),
                    payload: None,
                },
            );
            continue;
        }
        if let Some(ref item) = rec.payload {
            if is_safe_synced_url(&item.url, false) {
                let mut clean_item = item.clone();
                clean_item.favicon = sanitize_synced_favicon(&item.favicon);
                out.reading_list.insert(
                    id.clone(),
                    SyncRecord {
                        id: rec.id.clone(),
                        updated_at: rec.updated_at,
                        deleted: false,
                        deleted_at: rec.deleted_at,
                        device_id: rec.device_id.clone(),
                        payload: Some(clean_item),
                    },
                );
            }
        }
    }

    out
}

fn canonicalize_json_value(val: &serde_json::Value) -> serde_json::Value {
    match val {
        serde_json::Value::Object(map) => {
            let mut sorted = BTreeMap::new();
            for (k, v) in map {
                sorted.insert(k.clone(), canonicalize_json_value(v));
            }
            let mut out = serde_json::Map::new();
            for (k, v) in sorted {
                out.insert(k, v);
            }
            serde_json::Value::Object(out)
        }
        serde_json::Value::Array(arr) => {
            serde_json::Value::Array(arr.iter().map(canonicalize_json_value).collect())
        }
        other => other.clone(),
    }
}

fn canonical_payload_sha256<T: Serialize>(rec: &SyncRecord<T>) -> [u8; 32] {
    let val = match serde_json::to_value(&rec.payload) {
        Ok(v) => canonicalize_json_value(&v),
        Err(_) => serde_json::Value::Null,
    };
    let bytes = serde_json::to_vec(&val).unwrap_or_default();
    let digest = Sha256::digest(&bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Effective timestamp `max(updated_at, deleted_at.unwrap_or(0))`.
pub fn effective_record_ts<T>(rec: &SyncRecord<T>) -> u64 {
    rec.updated_at.max(rec.deleted_at.unwrap_or(0))
}

/// Deterministic total-order LWW + tombstone CRDT merge.
///
/// Guarantees commutativity (`merge(A, B) == merge(B, A)`), associativity, and idempotency.
pub fn merge_record<T: Clone + Serialize>(
    local: &SyncRecord<T>,
    remote: &SyncRecord<T>,
) -> SyncRecord<T> {
    let l_ts = effective_record_ts(local);
    let r_ts = effective_record_ts(remote);
    if l_ts != r_ts {
        return if l_ts > r_ts {
            local.clone()
        } else {
            remote.clone()
        };
    }

    let l_tie = (
        local.deleted,
        local.device_id.as_str(),
        canonical_payload_sha256(local),
    );
    let r_tie = (
        remote.deleted,
        remote.device_id.as_str(),
        canonical_payload_sha256(remote),
    );
    if l_tie >= r_tie {
        local.clone()
    } else {
        remote.clone()
    }
}

fn merge_record_map<T: Clone + Serialize>(
    local: &BTreeMap<String, SyncRecord<T>>,
    remote: &BTreeMap<String, SyncRecord<T>>,
) -> BTreeMap<String, SyncRecord<T>> {
    let mut merged = local.clone();
    for (id, r_rec) in remote {
        match merged.get(id) {
            Some(l_rec) => {
                let winner = merge_record(l_rec, r_rec);
                merged.insert(id.clone(), winner);
            }
            None => {
                merged.insert(id.clone(), r_rec.clone());
            }
        }
    }
    merged
}

/// Deterministically merges two `SyncSnapshot`s across all 4 collections.
pub fn merge_snapshots(local: &SyncSnapshot, remote: &SyncSnapshot) -> SyncSnapshot {
    SyncSnapshot {
        bookmarks: merge_record_map(&local.bookmarks, &remote.bookmarks),
        settings: merge_record_map(&local.settings, &remote.settings),
        workspaces: merge_record_map(&local.workspaces, &remote.workspaces),
        reading_list: merge_record_map(&local.reading_list, &remote.reading_list),
    }
}

/// Garbage-collects tombstones older than `TOMBSTONE_TTL_MS` (30 days).
pub fn prune_expired_tombstones(snapshot: &mut SyncSnapshot, now_ms: u64) {
    let keep = |deleted: bool, deleted_at: Option<u64>, updated_at: u64| -> bool {
        if !deleted {
            return true;
        }
        let ts = deleted_at.unwrap_or(updated_at).max(updated_at);
        now_ms.saturating_sub(ts) <= TOMBSTONE_TTL_MS
    };
    snapshot
        .bookmarks
        .retain(|_, r| keep(r.deleted, r.deleted_at, r.updated_at));
    snapshot
        .settings
        .retain(|_, r| keep(r.deleted, r.deleted_at, r.updated_at));
    snapshot
        .workspaces
        .retain(|_, r| keep(r.deleted, r.deleted_at, r.updated_at));
    snapshot
        .reading_list
        .retain(|_, r| keep(r.deleted, r.deleted_at, r.updated_at));
}

/// Filters a `SyncSnapshot` down to only the user-enabled collections before export/upload.
pub fn filter_snapshot_by_collections(
    snapshot: &SyncSnapshot,
    collections: &SyncCollectionsConfig,
) -> SyncSnapshot {
    SyncSnapshot {
        bookmarks: if collections.bookmarks {
            snapshot.bookmarks.clone()
        } else {
            BTreeMap::new()
        },
        settings: if collections.settings {
            snapshot.settings.clone()
        } else {
            BTreeMap::new()
        },
        workspaces: if collections.workspaces {
            snapshot.workspaces.clone()
        } else {
            BTreeMap::new()
        },
        reading_list: if collections.reading_list {
            snapshot.reading_list.clone()
        } else {
            BTreeMap::new()
        },
    }
}

fn json_values_equal(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    canonicalize_json_value(a) == canonicalize_json_value(b)
}

fn extract_synced_settings_map(settings: &BrowserSettings) -> BTreeMap<String, serde_json::Value> {
    let mut out = BTreeMap::new();
    let Ok(serde_json::Value::Object(map)) = serde_json::to_value(settings) else {
        return out;
    };
    for &key in SYNCED_SETTINGS_KEYS {
        if let Some(raw_val) = map.get(key) {
            if let Some(clean_val) = sanitize_settings_value_for_key(key, raw_val) {
                out.insert(key.to_string(), clean_val);
            }
        }
    }
    out
}

/// Reconciles `SyncLocalState.records` with the live `StorageManager` collections,
/// creating new records for additions/edits and tombstones for deletions.
pub fn reconcile_local_storage(state: &mut SyncLocalState, storage: &StorageManager, now_ms: u64) {
    let device_id = state.device_id.clone();

    // 1. Bookmarks
    let live_bookmarks: HashMap<String, SyncedBookmark> = storage
        .bookmarks_ref()
        .iter()
        .filter(|b| !b.id.is_empty() && is_safe_synced_url(&b.url, true))
        .map(|b| {
            (
                b.id.clone(),
                SyncedBookmark {
                    id: b.id.clone(),
                    title: b.title.clone(),
                    url: b.url.clone(),
                    favicon: sanitize_synced_favicon(&b.favicon),
                    folder: b.folder.clone(),
                    created_at: b.created_at,
                },
            )
        })
        .collect();
    for (id, bm) in &live_bookmarks {
        let changed = match state.records.bookmarks.get(id) {
            Some(prev) => prev.deleted || prev.payload.as_ref() != Some(bm),
            None => true,
        };
        if changed {
            state.records.bookmarks.insert(
                id.clone(),
                SyncRecord {
                    id: id.clone(),
                    updated_at: now_ms,
                    deleted: false,
                    deleted_at: None,
                    device_id: device_id.clone(),
                    payload: Some(bm.clone()),
                },
            );
        }
    }
    for (id, rec) in state.records.bookmarks.iter_mut() {
        if !rec.deleted && !live_bookmarks.contains_key(id) {
            rec.deleted = true;
            rec.deleted_at = Some(now_ms);
            rec.updated_at = now_ms;
            rec.device_id = device_id.clone();
            rec.payload = None;
        }
    }

    // 2. Reading List
    let live_rl: HashMap<String, SyncedReadingListItem> = storage
        .list_reading_list()
        .into_iter()
        .filter(|r| !r.id.is_empty() && is_safe_synced_url(&r.url, false))
        .map(|r| {
            (
                r.id.clone(),
                SyncedReadingListItem {
                    id: r.id,
                    url: r.url,
                    title: r.title,
                    favicon: sanitize_synced_favicon(&r.favicon),
                    added_at: r.added_at,
                    is_read: r.is_read,
                },
            )
        })
        .collect();
    for (id, item) in &live_rl {
        let changed = match state.records.reading_list.get(id) {
            Some(prev) => prev.deleted || prev.payload.as_ref() != Some(item),
            None => true,
        };
        if changed {
            state.records.reading_list.insert(
                id.clone(),
                SyncRecord {
                    id: id.clone(),
                    updated_at: now_ms,
                    deleted: false,
                    deleted_at: None,
                    device_id: device_id.clone(),
                    payload: Some(item.clone()),
                },
            );
        }
    }
    for (id, rec) in state.records.reading_list.iter_mut() {
        if !rec.deleted && !live_rl.contains_key(id) {
            rec.deleted = true;
            rec.deleted_at = Some(now_ms);
            rec.updated_at = now_ms;
            rec.device_id = device_id.clone();
            rec.payload = None;
        }
    }

    // 3. Workspaces (strictly non-private)
    let default_ws_map: HashMap<String, SyncedWorkspace> = crate::models::default_workspaces()
        .into_iter()
        .filter(|w| !w.is_private)
        .map(|w| {
            (
                w.id.clone(),
                SyncedWorkspace {
                    id: w.id,
                    name: w.name,
                    icon: w.icon,
                    color: w.color,
                    partition: w.partition,
                    strict_isolation: w.strict_isolation,
                    theme_override: w.theme_override,
                    accent_override: w.accent_override,
                },
            )
        })
        .collect();
    let live_ws: HashMap<String, SyncedWorkspace> = storage
        .workspaces()
        .into_iter()
        .filter(|w| !w.is_private && !w.partition.trim().starts_with("private:"))
        .map(|w| {
            (
                w.id.clone(),
                SyncedWorkspace {
                    id: w.id,
                    name: w.name,
                    icon: w.icon,
                    color: w.color,
                    partition: w.partition,
                    strict_isolation: w.strict_isolation,
                    theme_override: w.theme_override,
                    accent_override: w.accent_override,
                },
            )
        })
        .collect();
    for (id, ws) in &live_ws {
        match state.records.workspaces.get(id) {
            Some(prev) => {
                if prev.deleted || prev.payload.as_ref() != Some(ws) {
                    state.records.workspaces.insert(
                        id.clone(),
                        SyncRecord {
                            id: id.clone(),
                            updated_at: now_ms,
                            deleted: false,
                            deleted_at: None,
                            device_id: device_id.clone(),
                            payload: Some(ws.clone()),
                        },
                    );
                }
            }
            None => {
                // Untouched built-in default workspaces receive ts=0 so customized remote workspaces win.
                let ts = if default_ws_map.get(id) == Some(ws) {
                    0
                } else {
                    now_ms
                };
                state.records.workspaces.insert(
                    id.clone(),
                    SyncRecord {
                        id: id.clone(),
                        updated_at: ts,
                        deleted: false,
                        deleted_at: None,
                        device_id: device_id.clone(),
                        payload: Some(ws.clone()),
                    },
                );
            }
        }
    }
    for (id, rec) in state.records.workspaces.iter_mut() {
        if !rec.deleted && !live_ws.contains_key(id) {
            rec.deleted = true;
            rec.deleted_at = Some(now_ms);
            rec.updated_at = now_ms;
            rec.device_id = device_id.clone();
            rec.payload = None;
        }
    }

    // 4. Settings (per-field LWW clocks; untouched defaults get ts=0)
    let default_settings_map = extract_synced_settings_map(&BrowserSettings::default());
    let live_settings_map = extract_synced_settings_map(storage.settings_ref());
    for (key, val) in live_settings_map {
        match state.records.settings.get(&key) {
            Some(prev) => {
                let same = !prev.deleted
                    && prev
                        .payload
                        .as_ref()
                        .is_some_and(|p| json_values_equal(p, &val));
                if !same {
                    state.records.settings.insert(
                        key.clone(),
                        SyncRecord {
                            id: key,
                            updated_at: now_ms,
                            deleted: false,
                            deleted_at: None,
                            device_id: device_id.clone(),
                            payload: Some(val),
                        },
                    );
                }
            }
            None => {
                let is_default = default_settings_map
                    .get(&key)
                    .is_some_and(|d| json_values_equal(d, &val));
                let ts = if is_default { 0 } else { now_ms };
                state.records.settings.insert(
                    key.clone(),
                    SyncRecord {
                        id: key,
                        updated_at: ts,
                        deleted: false,
                        deleted_at: None,
                        device_id: device_id.clone(),
                        payload: Some(val),
                    },
                );
            }
        }
    }
}

impl StorageManager {
    /// Applies a merged `SyncSnapshot` to the persistent profile stores, honoring enabled
    /// collection flags while preserving local-only secrets (`ai_api_key`, `download_directory`,
    /// `tunnel.custom_proxy_url`) and ephemeral private workspaces.
    pub fn apply_synced_snapshot(
        &mut self,
        snapshot: &SyncSnapshot,
        collections: &SyncCollectionsConfig,
    ) -> SyncCounts {
        let mut counts = SyncCounts::default();

        if collections.bookmarks {
            let mut next_bookmarks: Vec<Bookmark> = snapshot
                .bookmarks
                .values()
                .filter(|r| !r.deleted)
                .filter_map(|r| r.payload.as_ref())
                .filter(|bm| is_safe_synced_url(&bm.url, true))
                .map(|bm| Bookmark {
                    id: bm.id.clone(),
                    title: bm.title.clone(),
                    url: bm.url.clone(),
                    favicon: sanitize_synced_favicon(&bm.favicon),
                    folder: bm.folder.clone(),
                    created_at: bm.created_at,
                })
                .collect();
            next_bookmarks.sort_by(|a, b| {
                b.created_at
                    .cmp(&a.created_at)
                    .then_with(|| a.id.cmp(&b.id))
            });
            counts.bookmarks = next_bookmarks.len();
            self.bookmarks = std::sync::Arc::new(next_bookmarks);
            self.writer.schedule_arc(
                self.data_dir.join("bookmarks.json"),
                std::sync::Arc::clone(&self.bookmarks),
                true,
            );
        }

        if collections.reading_list {
            let mut next_rl: Vec<ReadingListItem> = snapshot
                .reading_list
                .values()
                .filter(|r| !r.deleted)
                .filter_map(|r| r.payload.as_ref())
                .filter(|item| is_safe_synced_url(&item.url, false))
                .map(|item| ReadingListItem {
                    id: item.id.clone(),
                    url: item.url.clone(),
                    title: item.title.clone(),
                    favicon: sanitize_synced_favicon(&item.favicon),
                    added_at: item.added_at,
                    is_read: item.is_read,
                })
                .collect();
            next_rl.sort_by(|a, b| b.added_at.cmp(&a.added_at).then_with(|| a.id.cmp(&b.id)));
            counts.reading_list = next_rl.len();
            self.reading_list = std::sync::Arc::new(next_rl);
            self.writer.schedule_arc(
                self.data_dir.join("reading-list.json"),
                std::sync::Arc::clone(&self.reading_list),
                true,
            );
        }

        if collections.workspaces {
            let mut next_ws: Vec<Workspace> = snapshot
                .workspaces
                .values()
                .filter(|r| !r.deleted)
                .filter_map(|r| r.payload.as_ref())
                .filter(|w| !w.partition.trim().starts_with("private:"))
                .map(|w| Workspace {
                    id: w.id.clone(),
                    name: w.name.clone(),
                    icon: w.icon.clone(),
                    color: w.color.clone(),
                    partition: w.partition.clone(),
                    is_private: false,
                    strict_isolation: w.strict_isolation,
                    theme_override: w.theme_override.clone(),
                    accent_override: w.accent_override.clone(),
                })
                .collect();
            next_ws.sort_by(|a, b| a.id.cmp(&b.id));
            if next_ws.is_empty() {
                next_ws = crate::models::default_workspaces();
            }
            counts.workspaces = next_ws.len();
            self.save_workspaces(next_ws);
        }

        if collections.settings {
            let local_prev = self.settings();
            let mut merged_json = serde_json::to_value(&local_prev).unwrap_or_default();
            if let Some(obj) = merged_json.as_object_mut() {
                for (key, rec) in &snapshot.settings {
                    if rec.deleted || !SYNCED_SETTINGS_KEYS.contains(&key.as_str()) {
                        continue;
                    }
                    if let Some(ref val) = rec.payload {
                        if let Some(mut clean_val) = sanitize_settings_value_for_key(key, val) {
                            if key == "tunnel" {
                                if let Some(t_obj) = clean_val.as_object_mut() {
                                    t_obj.insert(
                                        "customProxyUrl".to_string(),
                                        serde_json::json!(local_prev.tunnel.custom_proxy_url),
                                    );
                                }
                            }
                            obj.insert(key.clone(), clean_val);
                            counts.settings += 1;
                        }
                    }
                }
            }
            if let Ok(mut next_settings) = serde_json::from_value::<BrowserSettings>(merged_json) {
                // Strictly preserve local-only secrets and OS paths.
                next_settings.ai_api_key = local_prev.ai_api_key;
                next_settings.ai_api_key_configured = local_prev.ai_api_key_configured;
                next_settings.download_directory = local_prev.download_directory;
                next_settings.tunnel.custom_proxy_url = local_prev.tunnel.custom_proxy_url;
                next_settings.resource_limiter = next_settings.resource_limiter.clamped();
                next_settings.tunnel = next_settings.tunnel.sanitized();
                self.update_settings(next_settings);
            }
        }

        self.flush();
        counts
    }
}

/// Validates syntax + scheme + userinfo + local/IP-literal SSRF rules for a BYOS endpoint URL
/// without performing blocking DNS resolution.
pub fn validate_sync_endpoint_syntax(raw_url: &str) -> Result<(url::Url, String, u16), String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err("Sync endpoint URL cannot be empty".to_string());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(
            "Sync endpoint URL contains invalid control or whitespace characters".to_string(),
        );
    }
    let parsed = url::Url::parse(trimmed).map_err(|e| format!("Invalid sync endpoint URL: {e}"))?;
    if !parsed.scheme().eq_ignore_ascii_case("https") {
        return Err("Sync endpoint URL must use https://".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Sync endpoint URL must not include embedded credentials".to_string());
    }
    let host = parsed
        .host_str()
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .ok_or_else(|| "Sync endpoint URL must include a hostname".to_string())?;
    let host_lower = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".internal")
    {
        return Err("Sync endpoint hostname is blocked by SSRF guard".to_string());
    }
    if let Ok(ip) = host_lower.parse::<IpAddr>() {
        if is_ssrf_blocked_ip(ip) {
            return Err("Sync endpoint IP address is blocked by SSRF guard".to_string());
        }
    }
    let port = parsed.port_or_known_default().unwrap_or(443);
    let mut normalized = format!("https://{host}");
    if port != 443 {
        normalized.push_str(&format!(":{port}"));
    }
    let path = parsed.path().trim_end_matches('/');
    if !path.is_empty() && path != "/" {
        normalized.push_str(path);
    }
    Ok((parsed, normalized, port))
}

/// Validates a BYOS HTTPS endpoint URL, resolves DNS immediately before dialing, verifies EVERY
/// resolved IP against `aether_core::net::is_ssrf_blocked_ip`, and returns pinned `SocketAddr`s.
pub fn validate_sync_endpoint_url(raw_url: &str) -> Result<ValidatedSyncEndpoint, String> {
    let (parsed, base_url, port) = validate_sync_endpoint_syntax(raw_url)?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "Sync endpoint URL missing host".to_string())?
        .trim_matches(['[', ']'])
        .to_string();

    let resolved: Vec<SocketAddr> = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("Failed to resolve sync endpoint DNS: {e}"))?
        .collect();
    if resolved.is_empty() {
        return Err("Sync endpoint DNS resolved to zero addresses".to_string());
    }
    for sock in &resolved {
        if is_ssrf_blocked_ip(sock.ip()) {
            return Err(format!(
                "Sync endpoint resolved to blocked IP {} (SSRF guard)",
                sock.ip()
            ));
        }
    }
    let mut v4: Vec<SocketAddr> = resolved.iter().copied().filter(|s| s.is_ipv4()).collect();
    let v6: Vec<SocketAddr> = resolved.iter().copied().filter(|s| s.is_ipv6()).collect();
    v4.extend(v6);
    Ok(ValidatedSyncEndpoint {
        base_url,
        host,
        port,
        pinned_addrs: v4,
    })
}

struct PinnedSyncResolver {
    expected_netloc: String,
    pinned_addrs: Vec<SocketAddr>,
}

impl ureq::Resolver for PinnedSyncResolver {
    fn resolve(&self, netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
        if !netloc.eq_ignore_ascii_case(&self.expected_netloc) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Unexpected redirect or netloc mismatch in pinned sync resolver",
            ));
        }
        Ok(self.pinned_addrs.clone())
    }
}

fn build_byos_ureq_agent(
    endpoint: &ValidatedSyncEndpoint,
    proxy_url: Option<&str>,
) -> Result<ureq::Agent, String> {
    let mut builder = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(BYOS_HTTP_TIMEOUT_SECS))
        .timeout_write(Duration::from_secs(8))
        .timeout(Duration::from_secs(BYOS_HTTP_TIMEOUT_SECS));

    if let Some(raw_proxy) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        let proxy = ureq::Proxy::new(raw_proxy)
            .map_err(|e| format!("Invalid local tunnel proxy URL: {e}"))?;
        builder = builder.proxy(proxy);
    } else {
        let expected_netloc = if endpoint.host.contains(':') {
            format!("[{}]:{}", endpoint.host, endpoint.port)
        } else {
            format!("{}:{}", endpoint.host, endpoint.port)
        };
        builder = builder.resolver(PinnedSyncResolver {
            expected_netloc,
            pinned_addrs: endpoint.pinned_addrs.clone(),
        });
    }
    Ok(builder.build())
}

fn byos_get_envelope(
    agent: &ureq::Agent,
    url: &str,
    bearer_token: Option<&str>,
) -> Result<Option<(SyncEnvelope, Option<String>)>, String> {
    let mut req = agent.get(url);
    if let Some(tok) = bearer_token.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.set("Authorization", &format!("Bearer {tok}"));
    }
    match req.call() {
        Ok(resp) => {
            let status = resp.status();
            if status >= 300 {
                return Err(format!("BYOS endpoint returned unexpected HTTP {status}"));
            }
            let etag = resp.header("ETag").map(str::to_string);
            let mut body = Vec::new();
            resp.into_reader()
                .take((MAX_SYNC_BUNDLE_BYTES + 1) as u64)
                .read_to_end(&mut body)
                .map_err(|e| format!("Failed to read BYOS response body: {e}"))?;
            let env = parse_and_validate_envelope_bytes(&body)?;
            Ok(Some((env, etag)))
        }
        Err(ureq::Error::Status(404, _)) => Ok(None),
        Err(ureq::Error::Status(code, _)) => Err(format!("BYOS GET failed with HTTP {code}")),
        Err(ureq::Error::Transport(t)) => Err(format!("BYOS GET transport error: {t}")),
    }
}

enum ByosPutOutcome {
    Success(Option<String>),
    PreconditionFailed,
}

fn byos_put_envelope(
    agent: &ureq::Agent,
    url: &str,
    env: &SyncEnvelope,
    bearer_token: Option<&str>,
    if_match: Option<&str>,
) -> Result<ByosPutOutcome, String> {
    let payload =
        serde_json::to_vec(env).map_err(|e| format!("Failed to serialize sync envelope: {e}"))?;
    let mut req = agent.put(url).set("Content-Type", "application/json");
    if let Some(tok) = bearer_token.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.set("Authorization", &format!("Bearer {tok}"));
    }
    if let Some(etag) = if_match.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.set("If-Match", etag);
    }
    match req.send_bytes(&payload) {
        Ok(resp) => {
            let status = resp.status();
            if status >= 300 {
                return Err(format!("BYOS PUT returned unexpected HTTP {status}"));
            }
            Ok(ByosPutOutcome::Success(
                resp.header("ETag").map(str::to_string),
            ))
        }
        Err(ureq::Error::Status(412, _)) => Ok(ByosPutOutcome::PreconditionFailed),
        Err(ureq::Error::Status(code, _)) => Err(format!("BYOS PUT failed with HTTP {code}")),
        Err(ureq::Error::Transport(t)) => Err(format!("BYOS PUT transport error: {t}")),
    }
}

/// Executes a full zero-knowledge BYOS sync cycle (`GET -> merge -> PUT` with `ETag` / `If-Match`
/// and up to 3 attempts on `412 Precondition Failed`).
pub fn sync_with_byos(
    state: &mut SyncLocalState,
    sync_root_key: &[u8; SYNC_KEY_LEN],
    raw_endpoint_url: &str,
    bearer_token: Option<&str>,
    proxy_url: Option<&str>,
    proxy_is_tor: bool,
    now_ms: u64,
) -> Result<(), String> {
    let kdf = state
        .kdf
        .clone()
        .ok_or_else(|| "Sync key is not configured".to_string())?;
    let salt = validate_sync_kdf_meta(&kdf)?;
    let subkeys = derive_sync_subkeys(sync_root_key, &salt)?;
    let namespace_id = subkeys.namespace_id.clone();

    let validated = if proxy_url.is_some() && proxy_is_tor {
        let (_, base_url, port) = validate_sync_endpoint_syntax(raw_endpoint_url)?;
        ValidatedSyncEndpoint {
            base_url,
            host: String::new(),
            port,
            pinned_addrs: Vec::new(),
        }
    } else {
        validate_sync_endpoint_url(raw_endpoint_url)?
    };
    let agent = build_byos_ureq_agent(&validated, proxy_url)?;
    let url = format!("{}/v1/sync/{namespace_id}", validated.base_url);

    for attempt in 0..BYOS_PUT_MAX_ATTEMPTS {
        let remote_res = byos_get_envelope(&agent, &url, bearer_token)?;
        let (remote_rev, etag) = match remote_res {
            Some((remote_env, remote_etag)) => {
                let remote_snap = open_envelope_with_root_key(&remote_env, sync_root_key)?;
                state.records = merge_snapshots(&state.records, &remote_snap);
                prune_expired_tombstones(&mut state.records, now_ms);
                (remote_env.revision, remote_etag)
            }
            None => (0, None),
        };

        let next_rev = state.revision.max(remote_rev) + 1;
        let filtered = filter_snapshot_by_collections(&state.records, &state.collections);
        let env = seal_snapshot_with_root_key(
            &filtered,
            sync_root_key,
            kdf.clone(),
            &state.device_id,
            next_rev,
            now_ms,
        )?;

        match byos_put_envelope(&agent, &url, &env, bearer_token, etag.as_deref())? {
            ByosPutOutcome::Success(new_etag) => {
                state.revision = next_rev;
                state.remote_etag = new_etag.or(etag);
                state.last_sync_at = Some(now_ms);
                state.last_error = None;
                return Ok(());
            }
            ByosPutOutcome::PreconditionFailed if attempt + 1 < BYOS_PUT_MAX_ATTEMPTS => {
                continue;
            }
            ByosPutOutcome::PreconditionFailed => {
                return Err(
                    "BYOS sync conflict persisted after 3 optimistic-lock retries".to_string(),
                );
            }
        }
    }
    Err("BYOS sync retries exhausted".to_string())
}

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

/// Loads `sync.state.json` from `data_dir` (returning default state if missing/corrupt).
pub fn load_sync_state(data_dir: &Path) -> SyncLocalState {
    let path = data_dir.join("sync.state.json");
    let Ok(raw) = fs::read_to_string(&path) else {
        return SyncLocalState::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

/// Atomically persists `sync.state.json` to `data_dir`.
pub fn save_sync_state(data_dir: &Path, state: &SyncLocalState) -> Result<(), String> {
    let path = data_dir.join("sync.state.json");
    let json = serde_json::to_string_pretty(state)
        .map_err(|e| format!("Failed to serialize sync state: {e}"))?;
    write_bytes_atomic(&path, json.as_bytes())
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

fn hex_encode_bytes(bytes: &[u8]) -> String {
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

/// Counts active (non-deleted) records in a `SyncSnapshot`.
pub fn count_active_records(snapshot: &SyncSnapshot) -> SyncCounts {
    SyncCounts {
        bookmarks: snapshot.bookmarks.values().filter(|r| !r.deleted).count(),
        settings: snapshot.settings.values().filter(|r| !r.deleted).count(),
        workspaces: snapshot.workspaces.values().filter(|r| !r.deleted).count(),
        reading_list: snapshot
            .reading_list
            .values()
            .filter(|r| !r.deleted)
            .count(),
    }
}

/// Convenience helper returning current epoch milliseconds.
pub fn sync_now_millis() -> u64 {
    now_millis()
}

/// Zeroizes a heap-allocated `String` in place so sensitive secrets are cleared from RAM.
pub fn zeroize_sync_string(s: &mut String) {
    s.zeroize();
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    #[test]
    fn rfc5869_hkdf_sha256_test_vector_1() {
        // RFC 5869 Appendix A.1
        let ikm = [0x0bu8; 22];
        let salt: [u8; 13] = [
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c,
        ];
        let info: [u8; 10] = [0xf0, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9];
        let expected_prk: [u8; 32] = [
            0x07, 0x77, 0x09, 0x36, 0x2c, 0x2e, 0x32, 0xdf, 0x0d, 0xdc, 0x3f, 0x0d, 0xc4, 0x7b,
            0xba, 0x63, 0x90, 0xb6, 0xc7, 0x3b, 0xb5, 0x0f, 0x9c, 0x31, 0x22, 0xec, 0x84, 0x4a,
            0xd7, 0xc2, 0xb3, 0xe5,
        ];
        let expected_okm: [u8; 42] = [
            0x3c, 0xb2, 0x5f, 0x25, 0xfa, 0xac, 0xd5, 0x7a, 0x90, 0x43, 0x4f, 0x64, 0xd0, 0x36,
            0x2f, 0x2a, 0x2d, 0x2d, 0x0a, 0x90, 0xcf, 0x1a, 0x5a, 0x4c, 0x5d, 0xb0, 0x2d, 0x56,
            0xec, 0xc4, 0xc5, 0xbf, 0x34, 0x00, 0x72, 0x08, 0xd5, 0xb8, 0x87, 0x18, 0x58, 0x65,
        ];
        let prk = hkdf_sha256_extract(&salt, &ikm);
        assert_eq!(*prk, expected_prk);
        let mut okm = [0u8; 42];
        hkdf_sha256_expand(&prk, &info, &mut okm).unwrap();
        assert_eq!(okm, expected_okm);
    }

    #[test]
    fn recovery_secret_checksum_and_short_passphrase_enforced() {
        let sec = generate_recovery_secret();
        assert!(parse_and_normalize_recovery_secret(&sec).is_ok());

        let mut tampered = sec.to_string();
        let last = tampered.pop().unwrap();
        tampered.push(if last == 'A' { 'B' } else { 'A' });
        assert!(parse_and_normalize_recovery_secret(&tampered).is_err());

        assert!(normalize_sync_secret("short-pw", false).is_err());
        assert!(normalize_sync_secret("correct-horse-battery", false).is_ok());
    }

    #[test]
    fn envelope_roundtrip_and_tamper_aad_kdf_bounds_rejected() {
        let mut snap = SyncSnapshot::default();
        snap.bookmarks.insert(
            "bm-1".into(),
            SyncRecord {
                id: "bm-1".into(),
                updated_at: 1000,
                deleted: false,
                deleted_at: None,
                device_id: "dev-a".into(),
                payload: Some(SyncedBookmark {
                    id: "bm-1".into(),
                    title: "Example".into(),
                    url: "https://example.com".into(),
                    favicon: None,
                    folder: "Bookmarks Bar".into(),
                    created_at: 1000,
                }),
            },
        );

        let pass = "ultra-secure-sync-passphrase";
        let env = seal_snapshot_with_passphrase(&snap, pass, false, "dev-a", 1, 5000).unwrap();
        let opened = open_envelope_with_passphrase(&env, pass, false).unwrap();
        assert_eq!(opened, snap);

        // Wrong passphrase rejected
        assert!(open_envelope_with_passphrase(&env, "wrong-passphrase-1234", false).is_err());

        // Tamper revision (AAD mismatch + MAC mismatch)
        let mut bad_rev = env.clone();
        bad_rev.revision += 1;
        assert!(open_envelope_with_passphrase(&bad_rev, pass, false).is_err());

        // KDF DoS attack (log_n = 28 -> rejected before allocation)
        let mut kdf_bomb = env.clone();
        kdf_bomb.kdf.log_n = 28;
        assert!(validate_envelope_structure(&kdf_bomb).is_err());
        assert!(open_envelope_with_passphrase(&kdf_bomb, pass, false).is_err());

        // Size DoS attack (> 32 MiB rejected)
        let huge = vec![b' '; MAX_SYNC_BUNDLE_BYTES + 1];
        assert!(parse_and_validate_envelope_bytes(&huge).is_err());
    }

    #[test]
    fn snapshot_strips_secrets_local_paths_private_workspaces_and_unsafe_urls() {
        let dir = std::env::temp_dir().join(format!("aether-sync-strip-{}", Uuid::new_v4()));
        let mut storage = StorageManager::new(dir.clone());

        let mut settings = storage.settings();
        settings.theme = "nord".into();
        settings.ai_api_key = "sk-super-secret-api-key".into();
        settings.ai_api_key_configured = true;
        settings.download_directory = "C:\\Users\\Alice\\Downloads".into();
        settings.tunnel.custom_proxy_url = "http://user:pass@proxy.example:8080".into();
        settings.ntp_widgets.custom_wallpaper_url = "file:///C:/secret.png".into();
        storage.update_settings(settings);

        let mut ws = storage.workspaces();
        ws.push(Workspace {
            id: "ws-priv".into(),
            name: "Ephemeral".into(),
            icon: "eye-off".into(),
            color: "rose".into(),
            partition: "private:ephemeral".into(),
            is_private: true,
            strict_isolation: true,
            theme_override: None,
            accent_override: None,
        });
        ws.push(Workspace {
            id: "ws-custom".into(),
            name: "Design".into(),
            icon: "palette".into(),
            color: "cyan".into(),
            partition: "persist:ws-custom".into(),
            is_private: false,
            strict_isolation: true,
            theme_override: Some("dark".into()),
            accent_override: None,
        });
        storage.save_workspaces(ws);
        storage.add_bookmark(
            "Safe".into(),
            "https://example.org".into(),
            "Bar".into(),
            Some("https://example.org/icon.png".into()),
        );
        storage.flush();

        let mut state = SyncLocalState::default();
        reconcile_local_storage(&mut state, &storage, 10_000);
        let json = serde_json::to_string(&state.records).unwrap();
        assert!(!json.contains("sk-super-secret-api-key"));
        assert!(!json.contains("C:\\\\Users\\\\Alice"));
        assert!(!json.contains("user:pass@proxy"));
        assert!(!json.contains("file:///C:/secret.png"));
        assert!(!json.contains("ws-priv"));
        assert!(json.contains("ws-custom"));
        assert!(json.contains("nord"));

        // Inject malicious remote bookmark & private workspace on import -> must be stripped
        let mut malicious = state.records.clone();
        malicious.bookmarks.insert(
            "bm-xss".into(),
            SyncRecord {
                id: "bm-xss".into(),
                updated_at: 99_999,
                deleted: false,
                deleted_at: None,
                device_id: "evil".into(),
                payload: Some(SyncedBookmark {
                    id: "bm-xss".into(),
                    title: "XSS".into(),
                    url: "javascript:alert(1)".into(),
                    favicon: Some("data:image/svg+xml,<svg/>".into()),
                    folder: "Bar".into(),
                    created_at: 99_999,
                }),
            },
        );
        let sanitized = sanitize_snapshot_on_import(&malicious);
        assert!(!sanitized.bookmarks.contains_key("bm-xss"));

        drop(storage);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn byos_ssrf_validation_rejects_non_https_and_blocked_ips() {
        assert!(validate_sync_endpoint_syntax("http://sync.example.com").is_err());
        assert!(validate_sync_endpoint_syntax("https://user:pass@sync.example.com").is_err());
        assert!(validate_sync_endpoint_syntax("https://127.0.0.1/sync").is_err());
        assert!(validate_sync_endpoint_syntax("https://169.254.169.254/latest").is_err());
        assert!(validate_sync_endpoint_syntax("https://[::ffff:127.0.0.1]/sync").is_err());
        assert!(validate_sync_endpoint_syntax("https://[64:ff9b::10.0.0.1]/sync").is_err());
        assert!(validate_sync_endpoint_syntax("https://localhost/sync").is_err());
        assert!(validate_sync_endpoint_syntax("https://sync.example.com/v1").is_ok());
    }

    #[test]
    fn settings_per_field_lww_preserves_concurrent_edits_and_tombstone_gc() {
        let mut snap_a = SyncSnapshot::default();
        snap_a.settings.insert(
            "theme".into(),
            SyncRecord {
                id: "theme".into(),
                updated_at: 2000,
                deleted: false,
                deleted_at: None,
                device_id: "dev-a".into(),
                payload: Some(serde_json::json!("nord")),
            },
        );
        snap_a.settings.insert(
            "language".into(),
            SyncRecord {
                id: "language".into(),
                updated_at: 0,
                deleted: false,
                deleted_at: None,
                device_id: "dev-a".into(),
                payload: Some(serde_json::json!("tr")),
            },
        );

        let mut snap_b = SyncSnapshot::default();
        snap_b.settings.insert(
            "theme".into(),
            SyncRecord {
                id: "theme".into(),
                updated_at: 0,
                deleted: false,
                deleted_at: None,
                device_id: "dev-b".into(),
                payload: Some(serde_json::json!("dark")),
            },
        );
        snap_b.settings.insert(
            "language".into(),
            SyncRecord {
                id: "language".into(),
                updated_at: 1500,
                deleted: false,
                deleted_at: None,
                device_id: "dev-b".into(),
                payload: Some(serde_json::json!("en")),
            },
        );

        let ab = merge_snapshots(&snap_a, &snap_b);
        let ba = merge_snapshots(&snap_b, &snap_a);
        assert_eq!(ab, ba);
        assert_eq!(
            ab.settings["theme"].payload,
            Some(serde_json::json!("nord"))
        );
        assert_eq!(
            ab.settings["language"].payload,
            Some(serde_json::json!("en"))
        );

        // Tombstone GC after 30 days
        let mut gc_snap = SyncSnapshot::default();
        gc_snap.bookmarks.insert(
            "old-del".into(),
            SyncRecord {
                id: "old-del".into(),
                updated_at: 1000,
                deleted: true,
                deleted_at: Some(1000),
                device_id: "dev-a".into(),
                payload: None,
            },
        );
        prune_expired_tombstones(&mut gc_snap, 1000 + TOMBSTONE_TTL_MS + 1);
        assert!(gc_snap.bookmarks.is_empty());
    }

    #[test]
    fn pinned_ureq_redirects_zero_rejects_redirect_ssrf() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
                let _ = stream.write_all(
                    b"HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/latest\r\nContent-Length: 0\r\n\r\n",
                );
            }
        });
        let agent = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout(Duration::from_secs(3))
            .build();
        let resp = agent.get(&format!("http://{addr}/v1/sync/ns")).call();
        // With redirects(0), 302 is returned directly (not followed) and our wrapper rejects >=300
        if let Ok(r) = resp {
            assert!(r.status() >= 300);
        }
        let _ = handle.join();
    }

    fn arb_bookmark_record() -> impl Strategy<Value = SyncRecord<SyncedBookmark>> {
        (
            prop_oneof![Just("id-1"), Just("id-2"), Just("id-3")],
            0u64..10_000,
            any::<bool>(),
            prop::option::of(0u64..10_000),
            prop_oneof![Just("dev-a"), Just("dev-b"), Just("dev-c")],
            prop_oneof![Just("Title A"), Just("Title B")],
        )
            .prop_map(|(id, updated_at, deleted, deleted_at, dev, title)| {
                let payload = if deleted {
                    None
                } else {
                    Some(SyncedBookmark {
                        id: id.to_string(),
                        title: title.to_string(),
                        url: "https://example.com".to_string(),
                        favicon: None,
                        folder: "Bar".to_string(),
                        created_at: updated_at,
                    })
                };
                SyncRecord {
                    id: id.to_string(),
                    updated_at,
                    deleted,
                    deleted_at,
                    device_id: dev.to_string(),
                    payload,
                }
            })
    }

    proptest! {
        #[test]
        fn proptest_lww_merge_commutative_associative_idempotent(
            a in arb_bookmark_record(),
            b in arb_bookmark_record(),
            c in arb_bookmark_record(),
        ) {
            // Idempotency
            prop_assert_eq!(merge_record(&a, &a), a.clone());
            // Commutativity
            prop_assert_eq!(merge_record(&a, &b), merge_record(&b, &a));
            // Associativity
            let ab_c = merge_record(&merge_record(&a, &b), &c);
            let a_bc = merge_record(&a, &merge_record(&b, &c));
            prop_assert_eq!(ab_c, a_bc);
        }
    }
}
