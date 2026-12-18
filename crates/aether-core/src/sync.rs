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
use subtle::ConstantTimeEq;
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

use crate::models::{
    now_millis, Bookmark, BrowserSettings, HistoryEntry, ReadingListItem, SavedTab, Workspace,
};
use crate::net::is_ssrf_blocked_ip;
use crate::secrets::{
    decrypt_secret, decrypt_secret_bytes_with_entropy, encrypt_secret,
    encrypt_secret_bytes_with_entropy,
};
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
const BYOS_412_BACKOFF_MIN_MS: u64 = 150;
const BYOS_412_BACKOFF_MAX_MS: u64 = 1200;
const SYNC_STATE_MAGIC_PREFIX: &str = "AETHERSYNCSTATE1:";
const SYNC_STATE_DPAPI_ENTROPY: &[u8] = b"aether-sync:state-v1";

fn default_true() -> bool {
    true
}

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

    /// Builds `SyncKdfMeta` using the deterministic pairing salt derived from `secret`.
    pub fn new_deterministic_scrypt(secret: &str) -> Self {
        let salt = derive_deterministic_sync_salt(secret);
        Self::new_scrypt(&salt)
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
    #[serde(default)]
    pub history: bool,
    #[serde(default)]
    pub open_tabs: bool,
    #[serde(default)]
    pub vault: bool,
}

/// Alias for entity-selection flags controlling which sync collections are included.
pub type SyncEntitySelection = SyncCollectionsConfig;

impl Default for SyncCollectionsConfig {
    fn default() -> Self {
        Self {
            bookmarks: true,
            settings: true,
            workspaces: true,
            reading_list: true,
            history: false,
            open_tabs: false,
            vault: false,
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncSnapshot {
    pub bookmarks: BTreeMap<String, SyncRecord<SyncedBookmark>>,
    pub settings: BTreeMap<String, SyncRecord<serde_json::Value>>,
    pub workspaces: BTreeMap<String, SyncRecord<SyncedWorkspace>>,
    pub reading_list: BTreeMap<String, SyncRecord<SyncedReadingListItem>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<Vec<HistoryEntry>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_tabs: Option<Vec<SavedTab>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault_envelope_json: Option<String>,
}

/// Alias for the decrypted sync payload carried inside `SyncEnvelope`.
pub type SyncPayload = SyncSnapshot;

fn history_entry_eq(a: &HistoryEntry, b: &HistoryEntry) -> bool {
    a.id == b.id
        && a.url == b.url
        && a.title == b.title
        && a.favicon == b.favicon
        && a.visit_count == b.visit_count
        && a.last_visited_at == b.last_visited_at
        && a.workspace_id == b.workspace_id
}

fn saved_tab_eq(a: &SavedTab, b: &SavedTab) -> bool {
    a.id == b.id
        && a.url == b.url
        && a.title == b.title
        && a.favicon == b.favicon
        && a.is_pinned == b.is_pinned
        && a.is_muted == b.is_muted
        && a.group_id == b.group_id
        && a.workspace_id == b.workspace_id
        && a.zoom_factor.to_bits() == b.zoom_factor.to_bits()
        && a.scroll_y == b.scroll_y
        && a.island_id == b.island_id
}

impl PartialEq for SyncSnapshot {
    fn eq(&self, other: &Self) -> bool {
        let hist_eq = match (&self.history, &other.history) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| history_entry_eq(x, y))
            }
            _ => false,
        };
        let tabs_eq = match (&self.open_tabs, &other.open_tabs) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| saved_tab_eq(x, y))
            }
            _ => false,
        };
        self.bookmarks == other.bookmarks
            && self.settings == other.settings
            && self.workspaces == other.workspaces
            && self.reading_list == other.reading_list
            && hist_eq
            && tabs_eq
            && self.vault_envelope_json == other.vault_envelope_json
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncCounts {
    pub bookmarks: usize,
    pub settings: usize,
    pub workspaces: usize,
    pub reading_list: usize,
    #[serde(default)]
    pub history: usize,
    #[serde(default)]
    pub open_tabs: usize,
    #[serde(default)]
    pub vault: usize,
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
    #[serde(default)]
    pub last_remote_revision: u64,
    #[serde(default = "default_true")]
    pub auto_sync_enabled: bool,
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
            last_remote_revision: 0,
            auto_sync_enabled: true,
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
    #[serde(default)]
    pub unauthenticated_endpoint: bool,
    #[serde(default)]
    pub auto_sync_enabled: bool,
    pub last_sync_at: Option<u64>,
    pub last_error: Option<String>,
    pub syncing: bool,
}

impl SyncLocalState {
    pub fn has_key_configured(&self) -> bool {
        self.encrypted_root_key.is_some() && self.kdf.is_some() && self.namespace_id.is_some()
    }

    pub fn has_endpoint_configured(&self) -> bool {
        self.endpoint_url
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
    }

    /// Returns `true` when automatic background BYOS sync is enabled and both key + endpoint are configured.
    pub fn is_auto_sync_ready(&self) -> bool {
        self.auto_sync_enabled && self.has_key_configured() && self.has_endpoint_configured()
    }

    pub fn to_status(&self, syncing: bool) -> SyncStatus {
        let configured = self.has_key_configured();
        let has_endpoint = self.has_endpoint_configured();
        let has_bearer_token = self
            .encrypted_bearer_token
            .as_deref()
            .is_some_and(|s| !s.is_empty());
        SyncStatus {
            configured,
            device_id: self.device_id.clone(),
            namespace_id: self.namespace_id.clone(),
            revision: self.revision,
            collections: self.collections.clone(),
            endpoint_url: self.endpoint_url.clone(),
            has_bearer_token,
            unauthenticated_endpoint: has_endpoint && !has_bearer_token,
            auto_sync_enabled: self.is_auto_sync_ready(),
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

/// Derives a deterministic 32-byte pairing salt from `secret` (`SHA-256("aether-sync:v1:deterministic-salt:" || normalized_secret)`)
/// so independent devices entering the same passphrase or recovery key derive the exact same `namespace_id` and `root_key`.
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

/// Derives deterministic multi-device pairing material `(kdf, root_key, namespace_id)` from a
/// passphrase or 256-bit recovery secret.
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

/// Seals a `SyncSnapshot` directly from a passphrase or 256-bit recovery secret
/// using deterministic multi-device salt derivation (fresh random AES-GCM nonce per push).
pub fn seal_snapshot_with_passphrase(
    snapshot: &SyncSnapshot,
    passphrase_or_secret: &str,
    is_recovery_secret: bool,
    device_id: &str,
    revision: u64,
    created_at_ms: u64,
) -> Result<SyncEnvelope, String> {
    let normalized = normalize_sync_secret(passphrase_or_secret, is_recovery_secret)?;
    let salt = derive_deterministic_sync_salt(&normalized);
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

    out.history = snapshot.history.as_ref().map(|items| {
        items
            .iter()
            .filter(|h| !h.id.is_empty() && is_safe_synced_url(&h.url, false))
            .map(|h| {
                let mut clean = h.clone();
                clean.favicon = sanitize_synced_favicon(&h.favicon);
                clean
            })
            .take(5000)
            .collect()
    });

    out.open_tabs = snapshot.open_tabs.as_ref().map(|tabs| {
        tabs.iter()
            .filter(|t| {
                !t.id.is_empty()
                    && !t.workspace_id.trim().starts_with("private:")
                    && is_safe_synced_url(&t.url, true)
            })
            .take(500)
            .cloned()
            .collect()
    });

    out.vault_envelope_json = snapshot
        .vault_envelope_json
        .as_deref()
        .filter(|raw| is_valid_encrypted_vault_envelope_json(raw))
        .map(str::to_string);

    out
}

fn is_valid_encrypted_vault_envelope_json(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 16 * 1024 * 1024 {
        return false;
    }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
        return false;
    };
    let Some(obj) = val.as_object() else {
        return false;
    };
    let has_version = obj
        .get("version")
        .and_then(|v| v.as_u64())
        .is_some_and(|v| v >= 1);
    let has_kdf = obj
        .get("kdf")
        .and_then(|v| v.as_object())
        .is_some_and(|k| k.get("salt").and_then(|s| s.as_str()).is_some());
    let has_verifier = obj
        .get("verifier")
        .and_then(|v| v.as_object())
        .is_some_and(|ver| {
            ver.get("iv").and_then(|s| s.as_str()).is_some()
                && ver.get("ciphertext").and_then(|s| s.as_str()).is_some()
        });
    let Some(entries) = obj.get("entries").and_then(|v| v.as_array()) else {
        return false;
    };
    let entries_ok = entries.iter().all(|entry| {
        let Some(eobj) = entry.as_object() else {
            return false;
        };
        if eobj.contains_key("password")
            || eobj.contains_key("totpSecret")
            || eobj.contains_key("notes")
        {
            return false;
        }
        eobj.get("id").and_then(|v| v.as_str()).is_some()
            && eobj
                .get("encrypted")
                .and_then(|v| v.as_object())
                .is_some_and(|enc| {
                    enc.get("iv").and_then(|s| s.as_str()).is_some()
                        && enc.get("ciphertext").and_then(|s| s.as_str()).is_some()
                })
    });
    has_version && has_kdf && has_verifier && entries_ok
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

fn merge_history_lists(
    local: &Option<Vec<HistoryEntry>>,
    remote: &Option<Vec<HistoryEntry>>,
) -> Option<Vec<HistoryEntry>> {
    match (local, remote) {
        (None, None) => None,
        (Some(l), None) => Some(l.clone()),
        (None, Some(r)) => Some(r.clone()),
        (Some(l), Some(r)) => {
            let mut by_key: HashMap<(String, String), HistoryEntry> =
                HashMap::with_capacity(l.len() + r.len());
            for item in l.iter().chain(r.iter()) {
                let ws = item
                    .workspace_id
                    .as_deref()
                    .unwrap_or("ws-default")
                    .to_string();
                let key = (ws, item.url.clone());
                match by_key.get_mut(&key) {
                    Some(existing) => {
                        existing.visit_count = existing.visit_count.max(item.visit_count);
                        if item.last_visited_at > existing.last_visited_at {
                            existing.last_visited_at = item.last_visited_at;
                            if !item.title.is_empty() {
                                existing.title = item.title.clone();
                            }
                            if item.favicon.is_some() {
                                existing.favicon = item.favicon.clone();
                            }
                        }
                    }
                    None => {
                        by_key.insert(key, item.clone());
                    }
                }
            }
            let mut merged: Vec<HistoryEntry> = by_key.into_values().collect();
            merged.sort_by(|a, b| {
                b.last_visited_at
                    .cmp(&a.last_visited_at)
                    .then_with(|| a.id.cmp(&b.id))
            });
            merged.truncate(5000);
            Some(merged)
        }
    }
}

fn merge_open_tabs(
    local: &Option<Vec<SavedTab>>,
    remote: &Option<Vec<SavedTab>>,
) -> Option<Vec<SavedTab>> {
    match (local, remote) {
        (None, None) => None,
        (Some(l), None) => Some(l.clone()),
        (None, Some(r)) => Some(r.clone()),
        (Some(l), Some(r)) => {
            let mut out = r.clone();
            for tab in l {
                if !out.iter().any(|t| t.id == tab.id) {
                    out.push(tab.clone());
                }
            }
            out.truncate(500);
            Some(out)
        }
    }
}

fn vault_envelope_updated_at(raw: &str) -> u64 {
    serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .and_then(|v| v.get("updatedAt").and_then(|u| u.as_u64()))
        .unwrap_or(0)
}

fn merge_vault_envelopes(local: &Option<String>, remote: &Option<String>) -> Option<String> {
    match (local, remote) {
        (None, None) => None,
        (Some(l), None) => Some(l.clone()),
        (None, Some(r)) => Some(r.clone()),
        (Some(l), Some(r)) => {
            if vault_envelope_updated_at(r) >= vault_envelope_updated_at(l) {
                Some(r.clone())
            } else {
                Some(l.clone())
            }
        }
    }
}

/// Deterministically merges two `SyncSnapshot`s across all collections.
pub fn merge_snapshots(local: &SyncSnapshot, remote: &SyncSnapshot) -> SyncSnapshot {
    SyncSnapshot {
        bookmarks: merge_record_map(&local.bookmarks, &remote.bookmarks),
        settings: merge_record_map(&local.settings, &remote.settings),
        workspaces: merge_record_map(&local.workspaces, &remote.workspaces),
        reading_list: merge_record_map(&local.reading_list, &remote.reading_list),
        history: merge_history_lists(&local.history, &remote.history),
        open_tabs: merge_open_tabs(&local.open_tabs, &remote.open_tabs),
        vault_envelope_json: merge_vault_envelopes(
            &local.vault_envelope_json,
            &remote.vault_envelope_json,
        ),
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
        history: if collections.history {
            snapshot.history.clone()
        } else {
            None
        },
        open_tabs: if collections.open_tabs {
            snapshot.open_tabs.clone()
        } else {
            None
        },
        vault_envelope_json: if collections.vault {
            snapshot.vault_envelope_json.clone()
        } else {
            None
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

    // 5. Optional History, Open Tabs, and Encrypted Vault Envelope
    if state.collections.history {
        let safe_hist: Vec<HistoryEntry> = storage
            .all_history()
            .iter()
            .filter(|h| !h.id.is_empty() && is_safe_synced_url(&h.url, false))
            .take(5000)
            .cloned()
            .collect();
        state.records.history = Some(safe_hist);
    }
    if state.collections.open_tabs {
        if let Some(sess) = storage.session() {
            let safe_tabs: Vec<SavedTab> = sess
                .tabs
                .into_iter()
                .filter(|t| {
                    !t.id.is_empty()
                        && !t.workspace_id.trim().starts_with("private:")
                        && is_safe_synced_url(&t.url, true)
                })
                .take(500)
                .collect();
            state.records.open_tabs = Some(safe_tabs);
        }
    }
    if state.collections.vault {
        let vault_path = storage.data_dir().join("vault.enc.json");
        if let Ok(raw_vault) = fs::read_to_string(&vault_path) {
            if is_valid_encrypted_vault_envelope_json(&raw_vault) {
                state.records.vault_envelope_json = Some(raw_vault);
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
                    route_mode: "direct".into(),
                    locked_by_biometric: false,
                    biometric_auto_lock_minutes: 0,
                    biometric_lock_on_blur: false,
                    external_agent_policy: "read-only".into(),
                    routing_rules: Vec::new(),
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

        if collections.history {
            if let Some(ref hist) = snapshot.history {
                let imported = self.import_history_batch(hist.clone());
                counts.history = imported.max(hist.len());
            }
        }

        if collections.open_tabs {
            if let Some(ref tabs) = snapshot.open_tabs {
                counts.open_tabs = tabs
                    .iter()
                    .filter(|t| {
                        !t.workspace_id.trim().starts_with("private:")
                            && is_safe_synced_url(&t.url, true)
                    })
                    .count();
            }
        }

        if collections.vault {
            if let Some(ref vault_json) = snapshot.vault_envelope_json {
                if is_valid_encrypted_vault_envelope_json(vault_json) {
                    let vault_path = self.data_dir.join("vault.enc.json");
                    let should_write = match fs::read_to_string(&vault_path) {
                        Ok(existing) => {
                            vault_envelope_updated_at(vault_json)
                                > vault_envelope_updated_at(&existing)
                        }
                        Err(_) => true,
                    };
                    if should_write
                        && write_bytes_atomic(&vault_path, vault_json.as_bytes()).is_ok()
                    {
                        counts.vault = 1;
                    }
                }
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
    no_lan_header: bool,
) -> Result<Option<(SyncEnvelope, Option<String>)>, String> {
    let mut req = agent.get(url);
    if no_lan_header {
        req = req.set("X-Aether-No-Lan", "1");
    }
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
    no_lan_header: bool,
) -> Result<ByosPutOutcome, String> {
    let payload =
        serde_json::to_vec(env).map_err(|e| format!("Failed to serialize sync envelope: {e}"))?;
    let mut req = agent.put(url).set("Content-Type", "application/json");
    if no_lan_header {
        req = req.set("X-Aether-No-Lan", "1");
    }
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

/// Validates that a remote envelope revision has not rolled back below `last_remote_revision`.
pub fn validate_remote_revision(
    remote_revision: u64,
    last_remote_revision: u64,
) -> Result<(), String> {
    if remote_revision < last_remote_revision {
        return Err(format!(
            "Sync anti-rollback error: remote revision {remote_revision} is older than last seen remote revision {last_remote_revision}"
        ));
    }
    Ok(())
}

/// Computes bounded jittered backoff within `150ms..=1200ms` for `412 Precondition Failed` retries.
pub(crate) fn compute_byos_412_backoff(attempt: usize, jitter_unit: u64) -> Duration {
    let shift = (attempt as u32).min(3);
    let low =
        (BYOS_412_BACKOFF_MIN_MS.saturating_mul(1u64 << shift)).min(BYOS_412_BACKOFF_MAX_MS / 2);
    let high = low.saturating_mul(2).min(BYOS_412_BACKOFF_MAX_MS);
    let span = high.saturating_sub(low);
    let ms = if span == 0 {
        low
    } else {
        low + (jitter_unit % (span + 1))
    };
    Duration::from_millis(ms.clamp(BYOS_412_BACKOFF_MIN_MS, BYOS_412_BACKOFF_MAX_MS))
}

/// Executes a full zero-knowledge BYOS sync cycle (`GET -> merge -> PUT` with `ETag` / `If-Match`,
/// monotonic revision anti-rollback, and up to 3 attempts with jittered backoff on `412 Precondition Failed`).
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

    let active_proxy = proxy_url.map(str::trim).filter(|s| !s.is_empty());
    let _ = proxy_is_tor;
    // Skip OS clearnet DNS resolution whenever ANY proxy is active so hostnames resolve
    // strictly inside the tunnel, while still rejecting literal private/loopback IPs locally.
    let validated = if active_proxy.is_some() {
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
    let agent = build_byos_ureq_agent(&validated, active_proxy)?;
    let url = format!("{}/v1/sync/{namespace_id}", validated.base_url);

    sync_with_byos_with_agent_opts(
        state,
        sync_root_key,
        &kdf,
        &agent,
        &url,
        bearer_token,
        active_proxy.is_some(),
        now_ms,
    )
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn sync_with_byos_with_agent(
    state: &mut SyncLocalState,
    sync_root_key: &[u8; SYNC_KEY_LEN],
    kdf: &SyncKdfMeta,
    agent: &ureq::Agent,
    url: &str,
    bearer_token: Option<&str>,
    now_ms: u64,
) -> Result<(), String> {
    sync_with_byos_with_agent_opts(
        state,
        sync_root_key,
        kdf,
        agent,
        url,
        bearer_token,
        false,
        now_ms,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_with_byos_with_agent_opts(
    state: &mut SyncLocalState,
    sync_root_key: &[u8; SYNC_KEY_LEN],
    kdf: &SyncKdfMeta,
    agent: &ureq::Agent,
    url: &str,
    bearer_token: Option<&str>,
    no_lan_header: bool,
    now_ms: u64,
) -> Result<(), String> {
    let mut effective_kdf = kdf.clone();
    for attempt in 0..BYOS_PUT_MAX_ATTEMPTS {
        let remote_res = byos_get_envelope(agent, url, bearer_token, no_lan_header)?;
        let (remote_rev, etag) = match remote_res {
            Some((remote_env, remote_etag)) => {
                validate_remote_revision(remote_env.revision, state.last_remote_revision)?;
                let remote_snap = open_envelope_with_root_key(&remote_env, sync_root_key)?;
                // Adopt remote KDF metadata when pulling a legacy random-salt or re-tuned bundle.
                if remote_env.kdf != effective_kdf {
                    effective_kdf = remote_env.kdf.clone();
                    state.kdf = Some(effective_kdf.clone());
                }
                state.last_remote_revision = state.last_remote_revision.max(remote_env.revision);
                state.records = merge_snapshots(&state.records, &remote_snap);
                prune_expired_tombstones(&mut state.records, now_ms);
                let effective_etag = remote_etag.or_else(|| state.remote_etag.clone());
                (remote_env.revision, effective_etag)
            }
            None => (0, None),
        };

        let next_rev = state.revision.max(remote_rev) + 1;
        let filtered = filter_snapshot_by_collections(&state.records, &state.collections);
        let env = seal_snapshot_with_root_key(
            &filtered,
            sync_root_key,
            effective_kdf.clone(),
            &state.device_id,
            next_rev,
            now_ms,
        )?;

        match byos_put_envelope(
            agent,
            url,
            &env,
            bearer_token,
            etag.as_deref(),
            no_lan_header,
        )? {
            ByosPutOutcome::Success(new_etag) => {
                state.revision = next_rev;
                state.last_remote_revision = state.last_remote_revision.max(next_rev);
                state.remote_etag = new_etag.or(etag);
                state.last_sync_at = Some(now_ms);
                state.last_error = None;
                return Ok(());
            }
            ByosPutOutcome::PreconditionFailed if attempt + 1 < BYOS_PUT_MAX_ATTEMPTS => {
                let backoff = compute_byos_412_backoff(attempt, OsRng.next_u64());
                std::thread::sleep(backoff);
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
        history: snapshot.history.as_ref().map_or(0, Vec::len),
        open_tabs: snapshot.open_tabs.as_ref().map_or(0, Vec::len),
        vault: usize::from(snapshot.vault_envelope_json.is_some()),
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

// ============================================================================
// Aether Sync v2: HLC, Kleppmann MovableTree CRDT, Per-Entry Vault/Passkeys,
// Notes/Tasks/SpaceRules/Extensions/SendTab, BYOC Delta v2 (zstd+AEAD), Pairing
// ============================================================================

pub const SYNC_DELTA_V2_VERSION: u32 = 2;
pub const SYNC_DELTA_V2_MAGIC: &[u8; 4] = b"AED2";
pub const CROCKFORD_BASE32_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const MAX_DECOMPRESSED_DELTA_BYTES: usize = MAX_SYNC_BUNDLE_BYTES;

/// Hybrid Logical Clock (HLC) timestamp with deterministic total order `(physical_ms, logical, node_id)`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HlcTimestamp {
    pub physical_ms: u64,
    pub logical: u32,
    pub node_id: String,
}

impl HlcTimestamp {
    pub fn new(physical_ms: u64, logical: u32, node_id: impl Into<String>) -> Self {
        Self {
            physical_ms,
            logical,
            node_id: node_id.into(),
        }
    }

    /// Advances the local HLC on a local event at wall-clock `now_ms`.
    pub fn tick(&mut self, now_ms: u64) -> Self {
        if now_ms > self.physical_ms {
            self.physical_ms = now_ms;
            self.logical = 0;
        } else {
            self.logical = self.logical.saturating_add(1);
        }
        self.clone()
    }

    /// Updates the local HLC upon receiving a `remote` timestamp at wall-clock `now_ms`.
    pub fn receive(&mut self, remote: &Self, now_ms: u64) -> Self {
        let max_phys = self.physical_ms.max(remote.physical_ms).max(now_ms);
        if max_phys == self.physical_ms && max_phys == remote.physical_ms {
            self.logical = self.logical.max(remote.logical).saturating_add(1);
        } else if max_phys == self.physical_ms {
            self.logical = self.logical.saturating_add(1);
        } else if max_phys == remote.physical_ms {
            self.physical_ms = remote.physical_ms;
            self.logical = remote.logical.saturating_add(1);
        } else {
            self.physical_ms = now_ms;
            self.logical = 0;
        }
        self.clone()
    }
}

/// Kind of node in the Sync v2 hierarchical bookmark tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BookmarkNodeKind {
    Folder,
    #[default]
    Bookmark,
}

/// Kleppmann MovableTree bookmark/folder CRDT node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkNode {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub kind: BookmarkNodeKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    #[serde(default)]
    pub fractional_index: String,
    #[serde(default)]
    pub created_at: u64,
    pub updated_at: HlcTimestamp,
    pub move_ts: HlcTimestamp,
    #[serde(default)]
    pub deleted: bool,
}

/// Checks whether setting `node_id`'s parent to `new_parent_id` would introduce a cycle.
pub fn would_bookmark_move_create_cycle(
    nodes: &BTreeMap<String, BookmarkNode>,
    node_id: &str,
    new_parent_id: Option<&str>,
) -> bool {
    let mut cursor = new_parent_id;
    let mut steps = 0usize;
    let max_steps = nodes.len().saturating_add(2);
    while let Some(pid) = cursor {
        if pid == node_id {
            return true;
        }
        steps += 1;
        if steps > max_steps {
            return true;
        }
        cursor = nodes.get(pid).and_then(|n| n.parent_id.as_deref());
    }
    false
}

/// Returns `true` if any node in `nodes` participates in a parent cycle.
pub fn bookmark_tree_has_cycle(nodes: &BTreeMap<String, BookmarkNode>) -> bool {
    for id in nodes.keys() {
        let mut slow = nodes.get(id).and_then(|n| n.parent_id.as_deref());
        let mut fast = slow
            .and_then(|p| nodes.get(p))
            .and_then(|n| n.parent_id.as_deref());
        let mut steps = 0usize;
        while let (Some(s), Some(f)) = (slow, fast) {
            if s == f || s == id || f == id || steps > nodes.len() {
                return true;
            }
            slow = nodes.get(s).and_then(|n| n.parent_id.as_deref());
            fast = nodes
                .get(f)
                .and_then(|n| n.parent_id.as_deref())
                .and_then(|p| nodes.get(p))
                .and_then(|n| n.parent_id.as_deref());
            steps += 1;
        }
    }
    false
}

fn sanitize_bookmark_node(mut node: BookmarkNode) -> Option<BookmarkNode> {
    if node.id.trim().is_empty() {
        return None;
    }
    if node.parent_id.as_deref() == Some(node.id.as_str()) {
        node.parent_id = None;
    }
    if node.kind == BookmarkNodeKind::Bookmark {
        let url = node.url.as_deref()?.trim();
        if !is_safe_synced_url(url, true) {
            return None;
        }
        node.url = Some(url.to_string());
    } else {
        node.url = None;
    }
    node.favicon = sanitize_synced_favicon(&node.favicon);
    Some(node)
}

/// Merges two `BookmarkNode` MovableTree maps deterministically.
///
/// Metadata fields follow LWW on `updated_at`, while tree structure (`parent_id`, `fractional_index`)
/// replays `move_ts` in strict ascending HLC total order, ignoring any move that would create a cycle
/// (Kleppmann's cycle-free MovableTree invariant). Guaranteed commutative, associative, and idempotent.
pub fn merge_bookmark_trees(
    local: &BTreeMap<String, BookmarkNode>,
    remote: &BTreeMap<String, BookmarkNode>,
) -> BTreeMap<String, BookmarkNode> {
    let mut merged: BTreeMap<String, BookmarkNode> = BTreeMap::new();
    let all_ids: std::collections::BTreeSet<&String> = local.keys().chain(remote.keys()).collect();

    struct MoveCandidate<'a> {
        move_ts: &'a HlcTimestamp,
        id: &'a str,
        parent_id: Option<String>,
        fractional_index: String,
    }
    let mut moves: Vec<MoveCandidate<'_>> = Vec::new();

    for id in all_ids {
        let l = local.get(id).cloned().and_then(sanitize_bookmark_node);
        let r = remote.get(id).cloned().and_then(sanitize_bookmark_node);
        let winner = match (l, r) {
            (Some(ln), Some(rn)) => {
                // Collect both move candidates so causal order replay resolves concurrent cycles identically.
                moves.push(MoveCandidate {
                    move_ts: &local[id].move_ts,
                    id: id.as_str(),
                    parent_id: ln.parent_id.clone(),
                    fractional_index: ln.fractional_index.clone(),
                });
                moves.push(MoveCandidate {
                    move_ts: &remote[id].move_ts,
                    id: id.as_str(),
                    parent_id: rn.parent_id.clone(),
                    fractional_index: rn.fractional_index.clone(),
                });
                if ln.updated_at >= rn.updated_at {
                    ln
                } else {
                    rn
                }
            }
            (Some(n), None) => {
                moves.push(MoveCandidate {
                    move_ts: &local[id].move_ts,
                    id: id.as_str(),
                    parent_id: n.parent_id.clone(),
                    fractional_index: n.fractional_index.clone(),
                });
                n
            }
            (None, Some(n)) => {
                moves.push(MoveCandidate {
                    move_ts: &remote[id].move_ts,
                    id: id.as_str(),
                    parent_id: n.parent_id.clone(),
                    fractional_index: n.fractional_index.clone(),
                });
                n
            }
            (None, None) => continue,
        };
        let mut base = winner;
        base.parent_id = None;
        merged.insert(id.clone(), base);
    }

    moves.sort_by(|a, b| {
        a.move_ts
            .cmp(b.move_ts)
            .then_with(|| a.id.cmp(b.id))
            .then_with(|| a.parent_id.cmp(&b.parent_id))
            .then_with(|| a.fractional_index.cmp(&b.fractional_index))
    });

    for mv in moves {
        let valid_parent = mv
            .parent_id
            .as_deref()
            .filter(|pid| merged.contains_key(*pid));
        if !would_bookmark_move_create_cycle(&merged, mv.id, valid_parent) {
            if let Some(node) = merged.get_mut(mv.id) {
                node.parent_id = valid_parent.map(str::to_string);
                node.fractional_index = mv.fractional_index;
                node.move_ts = mv.move_ts.clone();
            }
        }
    }

    merged
}

/// Migrates flat v1 `Bookmark` items (using `Bookmark.folder`) into a cycle-free Sync v2
/// [`BookmarkNode`] tree with deterministic folder IDs and fractional sibling ordering.
pub fn migrate_flat_bookmarks_to_tree(
    bookmarks: &[Bookmark],
    device_id: &str,
    now_ms: u64,
) -> BTreeMap<String, BookmarkNode> {
    let mut tree = BTreeMap::new();
    let mut folder_ids: BTreeMap<String, String> = BTreeMap::new();
    let mut folder_child_counts: HashMap<Option<String>, usize> = HashMap::new();

    for bm in bookmarks {
        if bm.id.trim().is_empty() || !is_safe_synced_url(&bm.url, true) {
            continue;
        }
        let folder_name = bm.folder.trim();
        let parent_id = if folder_name.is_empty() {
            None
        } else {
            let fid = folder_ids
                .entry(folder_name.to_string())
                .or_insert_with(|| {
                    let digest = Sha256::digest(folder_name.as_bytes());
                    let id = format!("bmf-{}", hex_encode_bytes(&digest[..8]));
                    let idx_num = folder_child_counts.entry(None).or_insert(0);
                    let frac = format!("{:06}", *idx_num);
                    *idx_num += 1;
                    let ts = HlcTimestamp::new(now_ms, 0, device_id);
                    tree.insert(
                        id.clone(),
                        BookmarkNode {
                            id: id.clone(),
                            parent_id: None,
                            kind: BookmarkNodeKind::Folder,
                            title: folder_name.to_string(),
                            url: None,
                            favicon: None,
                            fractional_index: frac,
                            created_at: bm.created_at,
                            updated_at: ts.clone(),
                            move_ts: ts,
                            deleted: false,
                        },
                    );
                    id
                })
                .clone();
            Some(fid)
        };

        let child_counter = folder_child_counts.entry(parent_id.clone()).or_insert(0);
        let frac = format!("{:06}", *child_counter);
        *child_counter += 1;
        let ts = HlcTimestamp::new(bm.created_at.max(now_ms), 0, device_id);
        tree.insert(
            bm.id.clone(),
            BookmarkNode {
                id: bm.id.clone(),
                parent_id,
                kind: BookmarkNodeKind::Bookmark,
                title: bm.title.clone(),
                url: Some(bm.url.trim().to_string()),
                favicon: sanitize_synced_favicon(&bm.favicon),
                fractional_index: frac,
                created_at: bm.created_at,
                updated_at: ts.clone(),
                move_ts: ts,
                deleted: false,
            },
        );
    }

    tree
}

/// Per-entry encrypted vault record for Sync v2 (replaces monolithic vault blob).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedVaultEntry {
    pub id: String,
    pub encrypted_blob_b64: String,
    pub nonce_b64: String,
    pub updated_at: HlcTimestamp,
    #[serde(default)]
    pub deleted: bool,
}

/// Per-entry WebAuthn Passkey record with monotonic `sign_count` anti-clone merge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedPasskeyEntry {
    pub credential_id: String,
    pub rp_id: String,
    pub user_id_b64: String,
    pub user_name: String,
    pub encrypted_private_key_b64: String,
    pub nonce_b64: String,
    #[serde(default)]
    pub sign_count: u32,
    #[serde(default)]
    pub transports: Vec<String>,
    pub updated_at: HlcTimestamp,
    #[serde(default)]
    pub deleted: bool,
}

impl SyncedPasskeyEntry {
    /// Deterministic CRDT merge preserving the monotonic maximum `sign_count` counter.
    pub fn merge(&self, other: &Self) -> Self {
        let mut winner = if self.updated_at >= other.updated_at {
            self.clone()
        } else {
            other.clone()
        };
        winner.sign_count = self.sign_count.max(other.sign_count);
        winner
    }
}

/// Synced workspace note (Sync v2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedNote {
    pub id: String,
    pub title: String,
    pub body_markdown: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub created_at: u64,
    pub updated_at: HlcTimestamp,
    #[serde(default)]
    pub deleted: bool,
}

/// Synced task item (Sync v2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedTask {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub completed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default)]
    pub priority: u8,
    #[serde(default)]
    pub created_at: u64,
    pub updated_at: HlcTimestamp,
    #[serde(default)]
    pub deleted: bool,
}

/// Synced Space Router rule (Sync v2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedSpaceRule {
    pub rule: crate::models::SpaceRoutingRule,
    pub updated_at: HlcTimestamp,
    #[serde(default)]
    pub deleted: bool,
}

/// Synced browser extension manifest metadata (Sync v2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedExtensionManifest {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chromium_id: Option<String>,
    pub name: String,
    pub version: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub pinned_to_toolbar: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_url: Option<String>,
    pub updated_at: HlcTimestamp,
    #[serde(default)]
    pub deleted: bool,
}

/// Cross-device Send-Tab payload (Sync v2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendTabPayload {
    pub id: String,
    pub url: String,
    pub title: String,
    pub sender_device_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_workspace_id: Option<String>,
    pub sent_at_ms: u64,
}

/// Append-only Tier-2 BYOC delta bundle for Sync v2.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncDeltaV2 {
    pub version: u32,
    pub namespace_id: String,
    pub device_id: String,
    pub seq: u64,
    pub hlc: HlcTimestamp,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bookmark_nodes: Vec<BookmarkNode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vault_entries: Vec<SyncedVaultEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passkeys: Vec<SyncedPasskeyEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<SyncedNote>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<SyncedTask>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub space_rules: Vec<SyncedSpaceRule>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extensions: Vec<SyncedExtensionManifest>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub send_tabs: Vec<SendTabPayload>,
}

fn validate_safe_path_segment(seg: &str, label: &str) -> Result<(), String> {
    let trimmed = seg.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains(['/', '\\', '\0'])
        || trimmed.chars().any(char::is_control)
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!("Invalid {label} for BYOC delta path"));
    }
    Ok(())
}

/// Builds the canonical append-only relative object path for a Tier-2 BYOC Sync v2 delta:
/// `namespaces/<namespace_id>/deltas/<device_id>/<seq:012>-<physical_ms:013>-<logical:06>.aetherdelta`.
pub fn byoc_delta_rel_path(
    namespace_id: &str,
    device_id: &str,
    seq: u64,
    hlc: &HlcTimestamp,
) -> Result<String, String> {
    validate_safe_path_segment(namespace_id, "namespace_id")?;
    validate_safe_path_segment(device_id, "device_id")?;
    Ok(format!(
        "namespaces/{}/deltas/{}/{:012}-{:013}-{:06}.aetherdelta",
        namespace_id.trim(),
        device_id.trim(),
        seq,
        hlc.physical_ms,
        hlc.logical
    ))
}

fn build_delta_v2_aad(delta: &SyncDeltaV2) -> Vec<u8> {
    format!(
        "aether-sync:delta-v2:{}:{}:{}:{}:{}",
        delta.namespace_id, delta.device_id, delta.seq, delta.hlc.physical_ms, delta.hlc.logical
    )
    .into_bytes()
}

/// Compresses (`zstd`) and AEAD-seals (`AES-256-GCM`) a [`SyncDeltaV2`] into an `AED2` binary frame.
pub fn seal_delta_v2(delta: &SyncDeltaV2, enc_key: &[u8; SYNC_KEY_LEN]) -> Result<Vec<u8>, String> {
    let mut normalized = delta.clone();
    normalized.version = SYNC_DELTA_V2_VERSION;
    normalized
        .send_tabs
        .retain(|st| !st.id.is_empty() && is_safe_synced_url(&st.url, true));
    normalized
        .bookmark_nodes
        .retain(|bn| sanitize_bookmark_node(bn.clone()).is_some());

    let json = Zeroizing::new(
        serde_json::to_vec(&normalized)
            .map_err(|e| format!("Failed to serialize SyncDeltaV2: {e}"))?,
    );
    let compressed = Zeroizing::new(
        zstd::encode_all(json.as_slice(), 3)
            .map_err(|e| format!("Failed to zstd-compress SyncDeltaV2: {e}"))?,
    );

    let aad = build_delta_v2_aad(&normalized);
    let cipher = Aes256Gcm::new_from_slice(enc_key)
        .map_err(|e| format!("Failed to init AES-256-GCM for delta v2: {e}"))?;
    let mut nonce_bytes = [0u8; SYNC_NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: &compressed,
                aad: &aad,
            },
        )
        .map_err(|e| format!("SyncDeltaV2 AEAD encryption failed: {e}"))?;

    let aad_len = u32::try_from(aad.len()).map_err(|_| "SyncDeltaV2 AAD overflow".to_string())?;
    let mut out = Vec::with_capacity(4 + SYNC_NONCE_LEN + 4 + aad.len() + ciphertext.len());
    out.extend_from_slice(SYNC_DELTA_V2_MAGIC);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&aad_len.to_le_bytes());
    out.extend_from_slice(&aad);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Verifies AEAD + AAD, decompresses (`zstd`, bounded), and deserializes an `AED2` [`SyncDeltaV2`] frame.
pub fn unseal_delta_v2(sealed: &[u8], enc_key: &[u8; SYNC_KEY_LEN]) -> Result<SyncDeltaV2, String> {
    let min_header = 4 + SYNC_NONCE_LEN + 4;
    if sealed.len() < min_header || &sealed[..4] != SYNC_DELTA_V2_MAGIC {
        return Err("Invalid SyncDeltaV2 magic or truncated header".to_string());
    }
    let nonce_bytes = &sealed[4..4 + SYNC_NONCE_LEN];
    let aad_len = u32::from_le_bytes([
        sealed[4 + SYNC_NONCE_LEN],
        sealed[4 + SYNC_NONCE_LEN + 1],
        sealed[4 + SYNC_NONCE_LEN + 2],
        sealed[4 + SYNC_NONCE_LEN + 3],
    ]) as usize;
    if aad_len > 4096 || sealed.len() < min_header + aad_len {
        return Err("Invalid SyncDeltaV2 AAD length".to_string());
    }
    let aad = &sealed[min_header..min_header + aad_len];
    let ciphertext = &sealed[min_header + aad_len..];

    let cipher = Aes256Gcm::new_from_slice(enc_key)
        .map_err(|e| format!("Failed to init AES-256-GCM for delta v2: {e}"))?;
    let compressed = Zeroizing::new(
        cipher
            .decrypt(
                Nonce::from_slice(nonce_bytes),
                Payload {
                    msg: ciphertext,
                    aad,
                },
            )
            .map_err(|_| "SyncDeltaV2 AEAD authentication failed".to_string())?,
    );

    let decoder = zstd::stream::Decoder::new(compressed.as_slice())
        .map_err(|e| format!("Failed to initialize zstd decoder for delta v2: {e}"))?;
    let mut decompressed = Zeroizing::new(Vec::new());
    decoder
        .take((MAX_DECOMPRESSED_DELTA_BYTES + 1) as u64)
        .read_to_end(&mut decompressed)
        .map_err(|e| format!("Failed to zstd-decompress SyncDeltaV2: {e}"))?;
    if decompressed.len() > MAX_DECOMPRESSED_DELTA_BYTES {
        return Err("SyncDeltaV2 decompressed payload exceeds maximum size".to_string());
    }

    let delta: SyncDeltaV2 = serde_json::from_slice(&decompressed)
        .map_err(|e| format!("Failed to deserialize SyncDeltaV2: {e}"))?;
    if delta.version != SYNC_DELTA_V2_VERSION {
        return Err(format!(
            "Unsupported SyncDeltaV2 version: {}",
            delta.version
        ));
    }
    let expected_aad = build_delta_v2_aad(&delta);
    if !constant_time_eq(aad, &expected_aad) {
        return Err("SyncDeltaV2 AAD metadata mismatch".to_string());
    }
    Ok(delta)
}

/// Generates a 6-character Crockford Base32 pairing code (`0-9A-HJKMNP-TV-Z`) using `OsRng`.
pub fn generate_pairing_code() -> String {
    let mut rnd = [0u8; 6];
    OsRng.fill_bytes(&mut rnd);
    let mut out = String::with_capacity(6);
    for b in rnd {
        let idx = (b & 0x1F) as usize;
        out.push(CROCKFORD_BASE32_ALPHABET[idx] as char);
    }
    out
}

/// Validates and canonicalizes a 6-character Crockford Base32 pairing code (ignoring whitespace/`-`).
pub fn validate_pairing_code(raw: &str) -> Result<String, String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if cleaned.len() != 6 {
        return Err("Pairing code must be exactly 6 Crockford Base32 characters".to_string());
    }
    for b in cleaned.as_bytes() {
        if !CROCKFORD_BASE32_ALPHABET.contains(b) {
            return Err(format!(
                "Invalid Crockford Base32 character '{}' in pairing code",
                *b as char
            ));
        }
    }
    Ok(cleaned)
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
            route_mode: "direct".into(),
            locked_by_biometric: false,
            biometric_auto_lock_minutes: 0,
            biometric_lock_on_blur: false,
            external_agent_policy: "blocked".into(),
            routing_rules: Vec::new(),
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
            route_mode: "direct".into(),
            locked_by_biometric: false,
            biometric_auto_lock_minutes: 0,
            biometric_lock_on_blur: false,
            external_agent_policy: "read-only".into(),
            routing_rules: Vec::new(),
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

    fn read_http_request(
        stream: &mut std::net::TcpStream,
    ) -> (String, HashMap<String, String>, Vec<u8>) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut request_line = String::new();
        reader.read_line(&mut request_line).unwrap();
        let mut headers = HashMap::new();
        let mut content_length = 0usize;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                break;
            }
            if let Some((k, v)) = trimmed.split_once(':') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim().to_string();
                if key == "content-length" {
                    content_length = val.parse::<usize>().unwrap_or(0);
                }
                headers.insert(key, val);
            }
        }
        let mut body = vec![0u8; content_length];
        if content_length > 0 {
            reader.read_exact(&mut body).unwrap();
        }
        (request_line, headers, body)
    }

    fn write_http_response(
        stream: &mut std::net::TcpStream,
        status: &str,
        etag: Option<&str>,
        body: &[u8],
    ) {
        let mut resp = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n", body.len());
        if let Some(tag) = etag {
            resp.push_str(&format!("ETag: {tag}\r\n"));
        }
        resp.push_str("Connection: close\r\n\r\n");
        stream.write_all(resp.as_bytes()).unwrap();
        if !body.is_empty() {
            stream.write_all(body).unwrap();
        }
        let _ = stream.flush();
    }

    fn make_test_sync_state(
        passphrase: &str,
    ) -> (SyncLocalState, Zeroizing<[u8; SYNC_KEY_LEN]>, SyncKdfMeta) {
        let salt = [0x42u8; SYNC_SALT_LEN];
        let kdf = SyncKdfMeta::new_scrypt(&salt);
        let root_key = derive_sync_root_key(passphrase, &salt, kdf.log_n, kdf.r, kdf.p).unwrap();
        let subkeys = derive_sync_subkeys(&root_key, &salt).unwrap();
        let state = SyncLocalState {
            device_id: "dev-local".into(),
            kdf: Some(kdf.clone()),
            namespace_id: Some(subkeys.namespace_id),
            encrypted_root_key: Some(seal_root_key_dpapi(&root_key).unwrap()),
            endpoint_url: Some("https://sync.example.com".into()),
            ..Default::default()
        };
        (state, root_key, kdf)
    }

    #[test]
    fn anti_rollback_rejects_stale_remote_revision_and_tracks_monotonic_progress() {
        assert!(validate_remote_revision(5, 5).is_ok());
        assert!(validate_remote_revision(6, 5).is_ok());
        let err = validate_remote_revision(4, 5).unwrap_err();
        assert!(err.contains("anti-rollback"));

        let (mut state, root_key, kdf) = make_test_sync_state("anti-rollback-passphrase-1");
        let mut remote_snap = SyncSnapshot::default();
        remote_snap.bookmarks.insert(
            "bm-fresh".into(),
            SyncRecord {
                id: "bm-fresh".into(),
                updated_at: 5000,
                deleted: false,
                deleted_at: None,
                device_id: "dev-remote".into(),
                payload: Some(SyncedBookmark {
                    id: "bm-fresh".into(),
                    title: "Fresh".into(),
                    url: "https://fresh.example".into(),
                    favicon: None,
                    folder: "Bar".into(),
                    created_at: 5000,
                }),
            },
        );
        let fresh_env = seal_snapshot_with_root_key(
            &remote_snap,
            &root_key,
            kdf.clone(),
            "dev-remote",
            5,
            5000,
        )
        .unwrap();
        let fresh_bytes = serde_json::to_vec(&fresh_env).unwrap();

        let stale_snap = SyncSnapshot::default();
        let stale_env =
            seal_snapshot_with_root_key(&stale_snap, &root_key, kdf.clone(), "dev-remote", 4, 4000)
                .unwrap();
        let stale_bytes = serde_json::to_vec(&stale_env).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            // Cycle 1: GET -> rev 5, PUT -> 200 OK
            let (mut s1, _) = listener.accept().unwrap();
            let (req1, _, _) = read_http_request(&mut s1);
            assert!(req1.starts_with("GET "));
            write_http_response(&mut s1, "200 OK", Some("\"etag-5\""), &fresh_bytes);

            let (mut s2, _) = listener.accept().unwrap();
            let (req2, hdrs2, _) = read_http_request(&mut s2);
            assert!(req2.starts_with("PUT "));
            assert_eq!(
                hdrs2.get("if-match").map(String::as_str),
                Some("\"etag-5\"")
            );
            write_http_response(&mut s2, "200 OK", Some("\"etag-6\""), b"");

            // Cycle 2: malicious server replays rev 4 (< last_remote_revision 6)
            let (mut s3, _) = listener.accept().unwrap();
            let (req3, _, _) = read_http_request(&mut s3);
            assert!(req3.starts_with("GET "));
            write_http_response(&mut s3, "200 OK", Some("\"etag-4\""), &stale_bytes);
        });

        let agent = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout(Duration::from_secs(5))
            .build();
        let url = format!("http://{addr}/v1/sync/ns");

        sync_with_byos_with_agent(&mut state, &root_key, &kdf, &agent, &url, None, 6000).unwrap();
        assert_eq!(state.revision, 6);
        assert_eq!(state.last_remote_revision, 6);
        assert!(state.records.bookmarks.contains_key("bm-fresh"));

        let rollback_err =
            sync_with_byos_with_agent(&mut state, &root_key, &kdf, &agent, &url, None, 7000)
                .unwrap_err();
        assert!(rollback_err.contains("anti-rollback"));
        assert_eq!(state.last_remote_revision, 6);
        assert!(state.records.bookmarks.contains_key("bm-fresh"));

        server.join().unwrap();
    }

    #[test]
    fn byos_put_412_sends_if_match_backs_off_merges_and_retries() {
        for attempt in 0..5 {
            for sample in [0u64, 1, 17, 999, u64::MAX] {
                let d = compute_byos_412_backoff(attempt, sample);
                assert!(d >= Duration::from_millis(BYOS_412_BACKOFF_MIN_MS));
                assert!(d <= Duration::from_millis(BYOS_412_BACKOFF_MAX_MS));
            }
        }

        let (mut state, root_key, kdf) = make_test_sync_state("412-retry-passphrase-1");
        state.records.bookmarks.insert(
            "bm-local".into(),
            SyncRecord {
                id: "bm-local".into(),
                updated_at: 2000,
                deleted: false,
                deleted_at: None,
                device_id: "dev-local".into(),
                payload: Some(SyncedBookmark {
                    id: "bm-local".into(),
                    title: "Local".into(),
                    url: "https://local.example".into(),
                    favicon: None,
                    folder: "Bar".into(),
                    created_at: 2000,
                }),
            },
        );

        let env_rev1 = seal_snapshot_with_root_key(
            &SyncSnapshot::default(),
            &root_key,
            kdf.clone(),
            "dev-remote",
            1,
            1000,
        )
        .unwrap();
        let bytes_rev1 = serde_json::to_vec(&env_rev1).unwrap();

        let mut snap_rev2 = SyncSnapshot::default();
        snap_rev2.bookmarks.insert(
            "bm-remote-2".into(),
            SyncRecord {
                id: "bm-remote-2".into(),
                updated_at: 3000,
                deleted: false,
                deleted_at: None,
                device_id: "dev-remote".into(),
                payload: Some(SyncedBookmark {
                    id: "bm-remote-2".into(),
                    title: "Remote2".into(),
                    url: "https://remote2.example".into(),
                    favicon: None,
                    folder: "Bar".into(),
                    created_at: 3000,
                }),
            },
        );
        let env_rev2 =
            seal_snapshot_with_root_key(&snap_rev2, &root_key, kdf.clone(), "dev-remote", 2, 3000)
                .unwrap();
        let bytes_rev2 = serde_json::to_vec(&env_rev2).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            // Attempt 0: GET rev 1 ("etag-1"), PUT with If-Match: "etag-1" -> 412
            let (mut s1, _) = listener.accept().unwrap();
            let _ = read_http_request(&mut s1);
            write_http_response(&mut s1, "200 OK", Some("\"etag-1\""), &bytes_rev1);

            let (mut s2, _) = listener.accept().unwrap();
            let (_, hdrs2, _) = read_http_request(&mut s2);
            assert_eq!(
                hdrs2.get("if-match").map(String::as_str),
                Some("\"etag-1\"")
            );
            assert_eq!(
                hdrs2.get("authorization").map(String::as_str),
                Some("Bearer secret-tok")
            );
            write_http_response(&mut s2, "412 Precondition Failed", None, b"");

            // Attempt 1: re-fetch rev 2 ("etag-2"), PUT with If-Match: "etag-2" -> 200 OK ("etag-3")
            let (mut s3, _) = listener.accept().unwrap();
            let _ = read_http_request(&mut s3);
            write_http_response(&mut s3, "200 OK", Some("\"etag-2\""), &bytes_rev2);

            let (mut s4, _) = listener.accept().unwrap();
            let (_, hdrs4, body4) = read_http_request(&mut s4);
            assert_eq!(
                hdrs4.get("if-match").map(String::as_str),
                Some("\"etag-2\"")
            );
            let uploaded: SyncEnvelope = serde_json::from_slice(&body4).unwrap();
            assert_eq!(uploaded.revision, 3);
            write_http_response(&mut s4, "200 OK", Some("\"etag-3\""), b"");
        });

        let agent = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout(Duration::from_secs(5))
            .build();
        let url = format!("http://{addr}/v1/sync/ns");
        let started = std::time::Instant::now();
        sync_with_byos_with_agent(
            &mut state,
            &root_key,
            &kdf,
            &agent,
            &url,
            Some("secret-tok"),
            4000,
        )
        .unwrap();
        assert!(started.elapsed() >= Duration::from_millis(BYOS_412_BACKOFF_MIN_MS));
        assert_eq!(state.revision, 3);
        assert_eq!(state.last_remote_revision, 3);
        assert_eq!(state.remote_etag.as_deref(), Some("\"etag-3\""));
        assert!(state.records.bookmarks.contains_key("bm-local"));
        assert!(state.records.bookmarks.contains_key("bm-remote-2"));

        server.join().unwrap();

        // Exhausting all 3 attempts with 412 must return a clear conflict error
        let env_rev3 =
            seal_snapshot_with_root_key(&snap_rev2, &root_key, kdf.clone(), "dev-remote", 3, 5000)
                .unwrap();
        let bytes_rev3 = serde_json::to_vec(&env_rev3).unwrap();
        let listener2 = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr2 = listener2.local_addr().unwrap();
        let server2 = std::thread::spawn(move || {
            for _ in 0..BYOS_PUT_MAX_ATTEMPTS {
                let (mut sg, _) = listener2.accept().unwrap();
                let _ = read_http_request(&mut sg);
                write_http_response(&mut sg, "200 OK", Some("\"etag-3\""), &bytes_rev3);
                let (mut sp, _) = listener2.accept().unwrap();
                let _ = read_http_request(&mut sp);
                write_http_response(&mut sp, "412 Precondition Failed", None, b"");
            }
        });
        let url2 = format!("http://{addr2}/v1/sync/ns");
        let err = sync_with_byos_with_agent(&mut state, &root_key, &kdf, &agent, &url2, None, 5000)
            .unwrap_err();
        assert!(err.contains("3 optimistic-lock retries"));
        server2.join().unwrap();
    }

    #[test]
    fn sync_state_dpapi_roundtrip_and_legacy_plaintext_migration() {
        let dir = std::env::temp_dir().join(format!("aether-sync-dpapi-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();

        let (mut state, _, _) = make_test_sync_state("dpapi-roundtrip-passphrase");
        state.revision = 7;
        state.last_remote_revision = 7;
        state.endpoint_url = Some("https://vault-sync.private-domain.example/sync".into());
        state.remote_etag = Some("\"etag-7\"".into());
        state.records.bookmarks.insert(
            "bm-secret".into(),
            SyncRecord {
                id: "bm-secret".into(),
                updated_at: 9000,
                deleted: false,
                deleted_at: None,
                device_id: state.device_id.clone(),
                payload: Some(SyncedBookmark {
                    id: "bm-secret".into(),
                    title: "SecretBookmarkTitle".into(),
                    url: "https://secret-bookmark.example".into(),
                    favicon: None,
                    folder: "Bar".into(),
                    created_at: 9000,
                }),
            },
        );

        save_sync_state(&dir, &state).unwrap();
        let state_path = dir.join("sync.state.json");
        let disk_raw = fs::read_to_string(&state_path).unwrap();
        assert!(disk_raw.starts_with(SYNC_STATE_MAGIC_PREFIX));
        assert!(!disk_raw.contains("vault-sync.private-domain.example"));
        assert!(!disk_raw.contains("SecretBookmarkTitle"));
        assert!(!disk_raw.contains("secret-bookmark.example"));

        let loaded = load_sync_state(&dir);
        assert_eq!(loaded.device_id, state.device_id);
        assert_eq!(loaded.revision, 7);
        assert_eq!(loaded.last_remote_revision, 7);
        assert_eq!(loaded.endpoint_url, state.endpoint_url);
        assert_eq!(loaded.remote_etag, state.remote_etag);
        assert!(loaded.records.bookmarks.contains_key("bm-secret"));

        // Write legacy plaintext JSON and verify load_sync_state migrates it to encrypted on disk
        let legacy_json = serde_json::to_string_pretty(&state).unwrap();
        assert!(legacy_json.starts_with('{'));
        fs::write(&state_path, &legacy_json).unwrap();

        let migrated = load_sync_state(&dir);
        assert_eq!(migrated.revision, 7);
        assert!(migrated.records.bookmarks.contains_key("bm-secret"));
        let after_migration = fs::read_to_string(&state_path).unwrap();
        assert!(after_migration.starts_with(SYNC_STATE_MAGIC_PREFIX));
        assert!(!after_migration.contains("SecretBookmarkTitle"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn strict_update_signature_excluded_and_unauthenticated_endpoint_exposed() {
        assert!(!SYNCED_SETTINGS_KEYS.contains(&"strictUpdateSignature"));

        let dir = std::env::temp_dir().join(format!("aether-sync-sig-{}", Uuid::new_v4()));
        let mut storage = StorageManager::new(dir.clone());
        let mut settings = storage.settings();
        settings.strict_update_signature = false;
        settings.theme = "nord".into();
        storage.update_settings(settings);

        let mut state = SyncLocalState::default();
        reconcile_local_storage(&mut state, &storage, 1000);
        assert!(!state.records.settings.contains_key("strictUpdateSignature"));
        assert!(state.records.settings.contains_key("theme"));

        // Reset local strict_update_signature = true and import malicious remote snapshot trying to disable it
        let mut reset_settings = storage.settings();
        reset_settings.strict_update_signature = true;
        storage.update_settings(reset_settings);

        let mut remote_snap = SyncSnapshot::default();
        remote_snap.settings.insert(
            "strictUpdateSignature".into(),
            SyncRecord {
                id: "strictUpdateSignature".into(),
                updated_at: 99_999,
                deleted: false,
                deleted_at: None,
                device_id: "evil-device".into(),
                payload: Some(serde_json::json!(false)),
            },
        );
        let sanitized = sanitize_snapshot_on_import(&remote_snap);
        assert!(!sanitized.settings.contains_key("strictUpdateSignature"));
        storage.apply_synced_snapshot(&remote_snap, &SyncCollectionsConfig::default());
        assert!(storage.settings_ref().strict_update_signature);

        // SyncStatus unauthenticated_endpoint & auto_sync_enabled checks
        let mut s = SyncLocalState::default();
        assert!(!s.to_status(false).unauthenticated_endpoint);
        assert!(!s.to_status(false).auto_sync_enabled);

        s.endpoint_url = Some("https://sync.example.com".into());
        assert!(s.to_status(false).unauthenticated_endpoint);
        assert!(!s.to_status(false).auto_sync_enabled);

        s.kdf = Some(SyncKdfMeta::new_scrypt(&[1u8; SYNC_SALT_LEN]));
        s.namespace_id = Some("0123456789abcdef0123456789abcdef".into());
        s.encrypted_root_key = Some("dpapi:v1:dummy".into());
        assert!(s.to_status(false).auto_sync_enabled);
        assert!(s.to_status(false).unauthenticated_endpoint);

        s.encrypted_bearer_token = Some("dpapi:v1:token".into());
        assert!(!s.to_status(false).unauthenticated_endpoint);
        assert!(s.to_status(false).auto_sync_enabled);

        drop(storage);
        let _ = fs::remove_dir_all(&dir);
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

    #[test]
    fn multi_device_deterministic_pairing_push_pull_and_legacy_random_salt_compat() {
        let passphrase = "multi-device-sync-passphrase-2026";
        let (kdf_a, root_a, ns_a) = derive_sync_pairing_keys(passphrase, false).unwrap();
        let (kdf_b, root_b, ns_b) = derive_sync_pairing_keys(passphrase, false).unwrap();

        assert_eq!(kdf_a.salt, kdf_b.salt);
        assert_eq!(ns_a, ns_b);
        assert_eq!(*root_a, *root_b);
        assert!(constant_time_eq(&*root_a, &*root_b));
        assert!(!constant_time_eq(&*root_a, &[0u8; SYNC_KEY_LEN]));

        // Recovery secrets also normalize deterministically across devices (with/without dashes or lowercase)
        let rec = generate_recovery_secret();
        let rec_no_dashes = rec.replace('-', "").to_ascii_lowercase();
        let (_, rkey_1, rns_1) = derive_sync_pairing_keys(&rec, true).unwrap();
        let (_, rkey_2, rns_2) = derive_sync_pairing_keys(&rec_no_dashes, true).unwrap();
        assert_eq!(rns_1, rns_2);
        assert_eq!(*rkey_1, *rkey_2);

        // Device A sets up, adds bookmark, and pushes to BYOS server
        let mut state_a = SyncLocalState {
            device_id: "device-a".into(),
            kdf: Some(kdf_a.clone()),
            namespace_id: Some(ns_a.clone()),
            ..Default::default()
        };
        state_a.records.bookmarks.insert(
            "bm-shared".into(),
            SyncRecord {
                id: "bm-shared".into(),
                updated_at: 12_000,
                deleted: false,
                deleted_at: None,
                device_id: "device-a".into(),
                payload: Some(SyncedBookmark {
                    id: "bm-shared".into(),
                    title: "Shared Bookmark".into(),
                    url: "https://shared.example.org".into(),
                    favicon: None,
                    folder: "Bar".into(),
                    created_at: 12_000,
                }),
            },
        );

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            // 1. Device A GET -> 404
            let (mut s1, _) = listener.accept().unwrap();
            let (req1, hdr1, _) = read_http_request(&mut s1);
            assert!(req1.starts_with("GET "));
            assert_eq!(hdr1.get("x-aether-no-lan").map(String::as_str), Some("1"));
            write_http_response(&mut s1, "404 Not Found", None, b"");

            // 2. Device A PUT -> 200 OK and store uploaded bundle
            let (mut s2, _) = listener.accept().unwrap();
            let (req2, hdr2, body_a) = read_http_request(&mut s2);
            assert!(req2.starts_with("PUT "));
            assert_eq!(hdr2.get("x-aether-no-lan").map(String::as_str), Some("1"));
            write_http_response(&mut s2, "200 OK", Some("\"etag-a1\""), b"");

            // 3. Device B GET -> returns Device A's encrypted bundle
            let (mut s3, _) = listener.accept().unwrap();
            let (req3, _, _) = read_http_request(&mut s3);
            assert!(req3.starts_with("GET "));
            write_http_response(&mut s3, "200 OK", Some("\"etag-a1\""), &body_a);

            // 4. Device B PUT -> 200 OK
            let (mut s4, _) = listener.accept().unwrap();
            let (req4, _, body_b) = read_http_request(&mut s4);
            assert!(req4.starts_with("PUT "));
            write_http_response(&mut s4, "200 OK", Some("\"etag-b2\""), b"");
            (body_a, body_b)
        });

        let agent = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout(Duration::from_secs(5))
            .build();
        let url = format!("http://{addr}/v1/sync/{ns_a}");

        sync_with_byos_with_agent_opts(
            &mut state_a,
            &root_a,
            &kdf_a,
            &agent,
            &url,
            None,
            true,
            15_000,
        )
        .unwrap();

        // Device B starts completely fresh with only the same passphrase
        let mut state_b = SyncLocalState {
            device_id: "device-b".into(),
            kdf: Some(kdf_b.clone()),
            namespace_id: Some(ns_b.clone()),
            ..Default::default()
        };
        let url_b = format!("http://{addr}/v1/sync/{ns_b}");
        sync_with_byos_with_agent_opts(
            &mut state_b,
            &root_b,
            &kdf_b,
            &agent,
            &url_b,
            None,
            true,
            16_000,
        )
        .unwrap();

        let (body_a, body_b) = server.join().unwrap();
        assert_eq!(state_b.revision, 2);
        assert!(state_b.records.bookmarks.contains_key("bm-shared"));
        // Fresh random AES-GCM nonces per push even with identical passphrase/root_key
        let env_a: SyncEnvelope = serde_json::from_slice(&body_a).unwrap();
        let env_b: SyncEnvelope = serde_json::from_slice(&body_b).unwrap();
        assert_ne!(env_a.nonce, env_b.nonce);
        assert_eq!(env_a.namespace_id, env_b.namespace_id);

        // Legacy random-salt bundle still decrypts cleanly via open_envelope_with_passphrase
        let legacy_salt = random_sync_salt();
        let legacy_kdf = SyncKdfMeta::new_scrypt(&legacy_salt);
        let legacy_root = derive_sync_root_key(
            passphrase,
            &legacy_salt,
            legacy_kdf.log_n,
            legacy_kdf.r,
            legacy_kdf.p,
        )
        .unwrap();
        let legacy_env = seal_snapshot_with_root_key(
            &state_a.records,
            &legacy_root,
            legacy_kdf,
            "legacy-dev",
            9,
            20_000,
        )
        .unwrap();
        let opened_legacy = open_envelope_with_passphrase(&legacy_env, passphrase, false).unwrap();
        assert!(opened_legacy.bookmarks.contains_key("bm-shared"));
    }

    #[test]
    fn sync_with_byos_skips_os_dns_for_any_proxy_and_blocks_literal_lan_ips() {
        let (mut state, root_key, _) = make_test_sync_state("proxy-no-dns-leak-pass");

        // Even when proxy_is_tor == false, literal private/loopback endpoints are rejected locally
        let err_local = sync_with_byos(
            &mut state,
            &root_key,
            "https://127.0.0.1/sync",
            None,
            Some("http://127.0.0.1:1"),
            false,
            1000,
        )
        .unwrap_err();
        assert!(err_local.contains("SSRF"));

        // Non-Tor proxy (proxy_is_tor = false) MUST NOT perform OS ToSocketAddrs on clearnet hostname:
        // connecting to dead local proxy port fails with transport error, NOT "Failed to resolve sync endpoint DNS"
        let err_proxy = sync_with_byos(
            &mut state,
            &root_key,
            "https://unresolvable-hostname.invalid/sync",
            None,
            Some("http://127.0.0.1:1"),
            false,
            1000,
        )
        .unwrap_err();
        assert!(
            !err_proxy.contains("Failed to resolve sync endpoint DNS"),
            "unexpected OS DNS leak when proxy active: {err_proxy}"
        );
    }

    #[test]
    fn sync_payload_and_entity_selection_backward_compat_and_sanitization() {
        // Legacy JSON missing history/openTabs/vault deserializes cleanly with defaults
        let sel: SyncEntitySelection = serde_json::from_str(
            r#"{"bookmarks":true,"settings":false,"workspaces":true,"readingList":true}"#,
        )
        .unwrap();
        assert!(!sel.history);
        assert!(!sel.open_tabs);
        assert!(!sel.vault);

        let mut payload = SyncPayload {
            history: Some(vec![
                HistoryEntry {
                    id: "h1".into(),
                    url: "https://rust-lang.org".into(),
                    title: "Rust".into(),
                    favicon: None,
                    visit_count: 3,
                    last_visited_at: 5000,
                    workspace_id: None,
                },
                HistoryEntry {
                    id: "h-xss".into(),
                    url: "javascript:alert(1)".into(),
                    title: "Bad".into(),
                    favicon: None,
                    visit_count: 1,
                    last_visited_at: 5000,
                    workspace_id: None,
                },
            ]),
            open_tabs: Some(vec![
                SavedTab {
                    id: "t1".into(),
                    url: "https://docs.rs".into(),
                    title: "Docs".into(),
                    favicon: String::new(),
                    is_pinned: false,
                    is_muted: false,
                    group_id: None,
                    workspace_id: "ws-default".into(),
                    zoom_factor: 1.0,
                    scroll_y: None,
                    island_id: None,
                },
                SavedTab {
                    id: "t-priv".into(),
                    url: "https://secret.example".into(),
                    title: "Private".into(),
                    favicon: String::new(),
                    is_pinned: false,
                    is_muted: false,
                    group_id: None,
                    workspace_id: "private:ephemeral".into(),
                    zoom_factor: 1.0,
                    scroll_y: None,
                    island_id: None,
                },
            ]),
            // Plaintext password inside vault_envelope_json must be stripped!
            vault_envelope_json: Some(
                r#"{"version":2,"kdf":{"salt":"abc"},"verifier":{"iv":"iv","ciphertext":"ct"},"entries":[{"id":"1","password":"LEAK"}]}"#
                    .into(),
            ),
            ..Default::default()
        };
        let sanitized_bad = sanitize_snapshot_on_import(&payload);
        assert_eq!(sanitized_bad.history.as_ref().unwrap().len(), 1);
        assert_eq!(sanitized_bad.open_tabs.as_ref().unwrap().len(), 1);
        assert!(sanitized_bad.vault_envelope_json.is_none());

        // Valid encrypted vault envelope is preserved
        payload.vault_envelope_json = Some(
            r#"{"version":2,"kdf":{"salt":"abc"},"verifier":{"iv":"iv","ciphertext":"ct"},"entries":[{"id":"1","encrypted":{"iv":"eiv","ciphertext":"ect"}}]}"#
                .into(),
        );
        let sanitized_ok = sanitize_snapshot_on_import(&payload);
        assert!(sanitized_ok.vault_envelope_json.is_some());
    }

    #[test]
    fn sync_v2_hlc_movable_tree_cycle_free_and_migration() {
        let mut hlc = HlcTimestamp::new(1000, 0, "dev-a");
        assert_eq!(hlc.tick(1000).logical, 1);
        assert_eq!(hlc.tick(1005), HlcTimestamp::new(1005, 0, "dev-a"));
        let remote = HlcTimestamp::new(1005, 4, "dev-b");
        assert_eq!(
            hlc.receive(&remote, 1002),
            HlcTimestamp::new(1005, 5, "dev-a")
        );

        // Flat bookmark migration preserves folders and rejects unsafe URLs
        let flat = vec![
            Bookmark {
                id: "b1".into(),
                title: "Rust".into(),
                url: "https://rust-lang.org".into(),
                favicon: None,
                folder: "Engineering".into(),
                created_at: 100,
            },
            Bookmark {
                id: "b2".into(),
                title: "XSS".into(),
                url: "javascript:alert(1)".into(),
                favicon: None,
                folder: "Engineering".into(),
                created_at: 101,
            },
            Bookmark {
                id: "b3".into(),
                title: "Root".into(),
                url: "https://example.org".into(),
                favicon: None,
                folder: "".into(),
                created_at: 102,
            },
        ];
        let tree = migrate_flat_bookmarks_to_tree(&flat, "dev-a", 200);
        assert!(tree.contains_key("b1"));
        assert!(!tree.contains_key("b2"));
        assert!(tree.contains_key("b3"));
        assert!(!bookmark_tree_has_cycle(&tree));
        let eng_id = tree["b1"].parent_id.as_ref().expect("folder parent");
        assert_eq!(tree[eng_id].kind, BookmarkNodeKind::Folder);
        assert_eq!(tree[eng_id].title, "Engineering");

        // Concurrent opposing moves: Device A moves Folder A under Folder B; Device B moves Folder B under Folder A
        let mut tree_a = BTreeMap::new();
        tree_a.insert(
            "f-a".into(),
            BookmarkNode {
                id: "f-a".into(),
                parent_id: Some("f-b".into()),
                kind: BookmarkNodeKind::Folder,
                title: "A".into(),
                url: None,
                favicon: None,
                fractional_index: "00".into(),
                created_at: 10,
                updated_at: HlcTimestamp::new(100, 0, "dev-a"),
                move_ts: HlcTimestamp::new(200, 0, "dev-a"),
                deleted: false,
            },
        );
        tree_a.insert(
            "f-b".into(),
            BookmarkNode {
                id: "f-b".into(),
                parent_id: None,
                kind: BookmarkNodeKind::Folder,
                title: "B".into(),
                url: None,
                favicon: None,
                fractional_index: "01".into(),
                created_at: 10,
                updated_at: HlcTimestamp::new(100, 0, "dev-a"),
                move_ts: HlcTimestamp::new(100, 0, "dev-a"),
                deleted: false,
            },
        );

        let mut tree_b = tree_a.clone();
        tree_b.get_mut("f-a").unwrap().parent_id = None;
        tree_b.get_mut("f-a").unwrap().move_ts = HlcTimestamp::new(100, 0, "dev-b");
        tree_b.get_mut("f-b").unwrap().parent_id = Some("f-a".into());
        tree_b.get_mut("f-b").unwrap().move_ts = HlcTimestamp::new(300, 0, "dev-b");

        let ab = merge_bookmark_trees(&tree_a, &tree_b);
        let ba = merge_bookmark_trees(&tree_b, &tree_a);
        assert_eq!(ab, ba);
        assert!(!bookmark_tree_has_cycle(&ab));
    }

    #[test]
    fn sync_v2_passkey_monotonic_counter_delta_seal_byoc_path_and_pairing_code() {
        let p_old = SyncedPasskeyEntry {
            credential_id: "cred-1".into(),
            rp_id: "github.com".into(),
            user_id_b64: "dXNlcjE=".into(),
            user_name: "alice".into(),
            encrypted_private_key_b64: "cGsx".into(),
            nonce_b64: "bm9uY2Ux".into(),
            sign_count: 42,
            transports: vec!["internal".into()],
            updated_at: HlcTimestamp::new(1000, 0, "dev-a"),
            deleted: false,
        };
        let p_new_stale_counter = SyncedPasskeyEntry {
            sign_count: 17,
            user_name: "alice@work".into(),
            updated_at: HlcTimestamp::new(2000, 0, "dev-b"),
            ..p_old.clone()
        };
        let merged = p_old.merge(&p_new_stale_counter);
        assert_eq!(merged.sign_count, 42);
        assert_eq!(merged.user_name, "alice@work");
        assert_eq!(p_new_stale_counter.merge(&p_old), merged);

        // BYOC delta path + zstd/AEAD seal/unseal
        let hlc = HlcTimestamp::new(1_700_000_000_123, 7, "dev-1");
        let rel = byoc_delta_rel_path("ns_abcdef01", "dev-1", 42, &hlc).unwrap();
        assert_eq!(
            rel,
            "namespaces/ns_abcdef01/deltas/dev-1/000000000042-1700000000123-000007.aetherdelta"
        );
        assert!(byoc_delta_rel_path("../etc", "dev-1", 1, &hlc).is_err());

        let delta = SyncDeltaV2 {
            version: SYNC_DELTA_V2_VERSION,
            namespace_id: "ns_abcdef01".into(),
            device_id: "dev-1".into(),
            seq: 42,
            hlc: hlc.clone(),
            notes: vec![SyncedNote {
                id: "n1".into(),
                title: "Plan".into(),
                body_markdown: "# Roadmap".into(),
                workspace_id: Some("ws-research".into()),
                pinned: true,
                tags: vec!["v4".into()],
                created_at: 100,
                updated_at: hlc.clone(),
                deleted: false,
            }],
            tasks: vec![SyncedTask {
                id: "task-1".into(),
                title: "Ship Sync v2".into(),
                completed: false,
                due_at: None,
                workspace_id: Some("ws-work".into()),
                url: None,
                priority: 1,
                created_at: 100,
                updated_at: hlc.clone(),
                deleted: false,
            }],
            send_tabs: vec![
                SendTabPayload {
                    id: "st-1".into(),
                    url: "https://example.org/doc".into(),
                    title: "Doc".into(),
                    sender_device_id: "dev-1".into(),
                    target_device_id: Some("dev-2".into()),
                    target_workspace_id: None,
                    sent_at_ms: 999,
                },
                SendTabPayload {
                    id: "st-xss".into(),
                    url: "javascript:alert(1)".into(),
                    title: "Bad".into(),
                    sender_device_id: "dev-1".into(),
                    target_device_id: None,
                    target_workspace_id: None,
                    sent_at_ms: 999,
                },
            ],
            ..Default::default()
        };

        let key = [0xABu8; SYNC_KEY_LEN];
        let mut sealed = seal_delta_v2(&delta, &key).unwrap();
        assert_eq!(&sealed[..4], SYNC_DELTA_V2_MAGIC);
        let unsealed = unseal_delta_v2(&sealed, &key).unwrap();
        assert_eq!(unsealed.notes, delta.notes);
        assert_eq!(unsealed.tasks, delta.tasks);
        assert_eq!(unsealed.send_tabs.len(), 1);
        assert_eq!(unsealed.send_tabs[0].id, "st-1");

        // Wrong key & tampered byte rejected
        assert!(unseal_delta_v2(&sealed, &[0xCDu8; SYNC_KEY_LEN]).is_err());
        let last = sealed.len() - 1;
        sealed[last] ^= 0xFF;
        assert!(unseal_delta_v2(&sealed, &key).is_err());

        // Pairing code generator & validator
        let code = generate_pairing_code();
        assert_eq!(code.len(), 6);
        assert_eq!(validate_pairing_code(&code).unwrap(), code);
        let formatted = format!("{}-{}", &code[..3], &code[3..]);
        assert_eq!(
            validate_pairing_code(&formatted.to_ascii_lowercase()).unwrap(),
            code
        );
        assert!(validate_pairing_code("AB3D9U").is_err()); // 'U' excluded in Crockford
        assert!(validate_pairing_code("AB3D9O").is_err()); // 'O' excluded
        assert!(validate_pairing_code("AB3D9").is_err()); // too short
    }
}
