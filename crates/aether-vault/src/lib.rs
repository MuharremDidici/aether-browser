//! Hardened Pure-Rust AES-256-GCM Encrypted Password Vault for Aether Browser v2.
//!
//! Cryptographic & security architecture:
//! - Master password policy: minimum 10 characters.
//! - Key derivation: `scrypt` (`log_n = 17` / N = 131,072, r = 8, p = 1 in production;
//!   `log_n = 12` under `#[cfg(test)]`) with 32-byte OS CSPRNG salt and strict parameter bounds.
//! - Authenticated encryption: AES-256-GCM with fresh 12-byte `OsRng` nonce per entry/write
//!   and explicit AAD binding each entry's ID & vault version.
//! - Whole-vault integrity: HMAC-SHA256 over version, KDF header, verifier, and all sorted
//!   entries (detects entry deletion, truncation, or swapping on disk).
//! - Memory hygiene: derived keys, MAC subkeys, plaintext buffers, and every `VaultEntry`
//!   secret (`password`, `totp_secret`, `notes`, etc.) are explicitly zeroized on `lock()` and `Drop`.
//! - Brute-force resistance: exponential backoff lockout after 5 consecutive failed unlocks.
//! - Idle auto-lock: `touch(now_ms)` / `check_auto_lock(now_ms)` enforces `auto_lock_minutes`.
//! - Vault Pro: RFC 6238 TOTP generator, OS CSPRNG password generator, and Vault Health Analyzer.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use rand::rngs::OsRng;
use rand::RngCore;
use scrypt::{scrypt, Params as ScryptParams};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use zeroize::Zeroize;

use aether_core::models::{
    now_millis, TotpCode, VaultEntry, VaultEntrySummary, VaultHealthReport, VaultStatus,
};

const VAULT_VERSION: u32 = 2;
const MIN_MASTER_PASSWORD_LEN: usize = 10;

#[cfg(not(test))]
const SCRYPT_LOG_N: u8 = 17; // N = 131,072 (~128 MiB)
#[cfg(test)]
const SCRYPT_LOG_N: u8 = 12; // Fast tests (<50ms)

const SCRYPT_R: u32 = 8;
const SCRYPT_P: u32 = 1;
const MIN_SCRYPT_LOG_N: u8 = 12;
const MAX_SCRYPT_LOG_N: u8 = 20;
const MIN_SCRYPT_R: u32 = 1;
const MAX_SCRYPT_R: u32 = 16;
const MIN_SCRYPT_P: u32 = 1;
const MAX_SCRYPT_P: u32 = 4;

const KEY_LEN: usize = 32;
const SALT_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const VERIFIER_PLAINTEXT: &[u8] = b"aether-vault-v2-verified";
const VERIFIER_AAD: &[u8] = b"aether-vault:v2:verifier";
const DEFAULT_AUTO_LOCK_MINUTES: u32 = 15;
const LOCKOUT_THRESHOLD: u32 = 5;
const BASE_LOCKOUT_MS: u64 = 30_000;
const MAX_LOCKOUT_MS: u64 = 3_600_000;
const OLD_PASSWORD_DAYS_MS: u64 = 180 * 24 * 60 * 60 * 1000;

/// Multi-tenant & multi-level public suffixes where subdomains belong to separate entities.
const PUBLIC_SUFFIXES: &[&str] = &[
    "github.io",
    "gitlab.io",
    "pages.dev",
    "vercel.app",
    "netlify.app",
    "herokuapp.com",
    "appspot.com",
    "azurewebsites.net",
    "cloudfront.net",
    "amazonaws.com",
    "s3.amazonaws.com",
    "firebaseapp.com",
    "web.app",
    "blogspot.com",
    "wordpress.com",
    "co.uk",
    "org.uk",
    "ac.uk",
    "gov.uk",
    "com.tr",
    "org.tr",
    "net.tr",
    "gov.tr",
    "edu.tr",
    "gen.tr",
    "com.au",
    "co.jp",
    "ne.jp",
    "or.jp",
    "com.br",
    "com.cn",
    "co.in",
    "co.kr",
    "com.mx",
    "co.nz",
    "co.za",
    "com.sg",
    "com.hk",
    "com.tw",
    "eu.org",
];

const COMMON_WEAK_PASSWORDS: &[&str] = &[
    "password",
    "password1",
    "password123",
    "123456",
    "12345678",
    "123456789",
    "1234567890",
    "qwerty",
    "qwerty123",
    "abc123",
    "letmein",
    "welcome",
    "admin",
    "admin123",
    "iloveyou",
    "monkey",
    "dragon",
    "football",
    "master",
    "aether",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EncryptedBlob {
    iv: String,
    ciphertext: String, // includes 16-byte GCM authentication tag appended by aes-gcm
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedVaultEntry {
    id: String,
    encrypted: EncryptedBlob,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KdfMeta {
    algorithm: String,
    salt: String,
    log_n: u8,
    r: u32,
    p: u32,
    key_len: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedVaultFile {
    version: u32,
    kdf: KdfMeta,
    verifier: EncryptedBlob,
    entries: Vec<PersistedVaultEntry>,
    updated_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    integrity_mac: Option<String>,
}

pub struct PasswordVault {
    vault_file_path: PathBuf,
    auto_lock_minutes: u32,
    initialized: bool,
    persisted: Option<PersistedVaultFile>,
    derived_key: Option<[u8; KEY_LEN]>,
    entries: HashMap<String, VaultEntry>,
    last_activity_ms: u64,
    failed_attempts: u32,
    locked_until_ms: Option<u64>,
}

impl Drop for PasswordVault {
    fn drop(&mut self) {
        self.lock();
    }
}

impl PasswordVault {
    /// Creates a new `PasswordVault` backed by `vault.enc.json` inside `path`
    /// (or directly at `path` if `path` ends with `.json`).
    pub fn new(path: PathBuf) -> Self {
        let vault_file_path = if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("json"))
            .unwrap_or(false)
        {
            path
        } else {
            path.join("vault.enc.json")
        };

        let mut vault = Self {
            vault_file_path,
            auto_lock_minutes: DEFAULT_AUTO_LOCK_MINUTES,
            initialized: false,
            persisted: None,
            derived_key: None,
            entries: HashMap::new(),
            last_activity_ms: 0,
            failed_attempts: 0,
            locked_until_ms: None,
        };
        vault.load_persisted_header();
        vault
    }

    pub fn is_unlocked(&self) -> bool {
        self.derived_key.is_some()
    }

    pub fn set_auto_lock_minutes(&mut self, minutes: u32) {
        self.auto_lock_minutes = minutes;
    }

    /// Updates last activity timestamp when the user interacts with the unlocked vault.
    pub fn touch(&mut self, now_ms: u64) {
        if self.is_unlocked() {
            self.last_activity_ms = now_ms;
        }
    }

    /// Checks whether the idle auto-lock timeout has elapsed; if so, locks & zeroizes memory.
    /// Returns `true` if the vault was automatically locked by this call.
    pub fn check_auto_lock(&mut self, now_ms: u64) -> bool {
        if !self.is_unlocked() || self.auto_lock_minutes == 0 {
            return false;
        }
        let timeout_ms = (self.auto_lock_minutes as u64).saturating_mul(60_000);
        if now_ms.saturating_sub(self.last_activity_ms) >= timeout_ms {
            self.lock();
            true
        } else {
            false
        }
    }

    pub fn status(&self) -> VaultStatus {
        let entry_count = if self.is_unlocked() {
            self.entries.len()
        } else {
            self.persisted.as_ref().map(|p| p.entries.len()).unwrap_or(0)
        };

        VaultStatus {
            initialized: self.initialized,
            unlocked: self.is_unlocked(),
            entry_count,
            uses_safe_storage: false,
            auto_lock_minutes: self.auto_lock_minutes,
            failed_attempts: self.failed_attempts,
            locked_until: self.locked_until_ms,
        }
    }

    /// Initializes a brand-new encrypted vault with a master password (min 10 chars).
    /// Refuses to overwrite an already-initialized vault (use `reset_vault()` explicitly).
    pub fn setup(&mut self, master_password: &str) -> Result<bool, String> {
        if self.initialized || self.vault_file_path.exists() {
            return Err(
                "Vault is already initialized. Unlock it or call reset_vault() explicitly."
                    .to_string(),
            );
        }
        self.initialize_fresh_vault(master_password)
    }

    /// Explicitly wipes and re-initializes the vault with a new master password (min 10 chars).
    pub fn reset_vault(&mut self, new_master_password: &str) -> Result<bool, String> {
        self.lock();
        self.failed_attempts = 0;
        self.locked_until_ms = None;
        self.initialize_fresh_vault(new_master_password)
    }

    fn initialize_fresh_vault(&mut self, master_password: &str) -> Result<bool, String> {
        if master_password.chars().count() < MIN_MASTER_PASSWORD_LEN {
            return Ok(false);
        }

        let mut salt = [0u8; SALT_LEN];
        OsRng.fill_bytes(&mut salt);

        let key = derive_key(master_password, &salt, SCRYPT_LOG_N, SCRYPT_R, SCRYPT_P)?;
        let verifier = encrypt_bytes_with_aad(VERIFIER_PLAINTEXT, &key, VERIFIER_AAD)?;

        self.lock();
        self.derived_key = Some(key);
        self.initialized = true;
        self.failed_attempts = 0;
        self.locked_until_ms = None;
        self.last_activity_ms = now_millis();

        let mut persisted = PersistedVaultFile {
            version: VAULT_VERSION,
            kdf: KdfMeta {
                algorithm: "scrypt".to_string(),
                salt: B64.encode(salt),
                log_n: SCRYPT_LOG_N,
                r: SCRYPT_R,
                p: SCRYPT_P,
                key_len: KEY_LEN,
            },
            verifier,
            entries: Vec::new(),
            updated_at: now_millis(),
            integrity_mac: None,
        };
        persisted.integrity_mac = Some(compute_vault_mac(&persisted, &key));
        self.persisted = Some(persisted);

        self.persist_atomic()?;
        Ok(true)
    }

    /// Unlocks an existing vault using the current wall-clock timestamp.
    pub fn unlock(&mut self, master_password: &str) -> Result<bool, String> {
        self.unlock_at(master_password, now_millis())
    }

    /// Unlocks an existing vault at explicit timestamp `now_ms` (enforces brute-force lockout,
    /// KDF parameter validation, GCM AAD, and whole-vault HMAC-SHA256 integrity verification).
    pub fn unlock_at(&mut self, master_password: &str, now_ms: u64) -> Result<bool, String> {
        if let Some(until) = self.locked_until_ms {
            if now_ms < until {
                let remaining_secs = (until - now_ms).div_ceil(1000);
                return Err(format!(
                    "Vault temporarily locked after repeated failed attempts. Try again in {remaining_secs}s."
                ));
            }
        }

        if master_password.is_empty() {
            self.record_failed_attempt(now_ms);
            return Ok(false);
        }

        if self.persisted.is_none() {
            self.load_persisted_header();
        }
        let persisted = match self.persisted.as_ref() {
            Some(p) => p.clone(),
            None => return Ok(false),
        };

        validate_kdf_meta(&persisted.kdf)?;

        let salt = B64
            .decode(&persisted.kdf.salt)
            .map_err(|e| format!("Invalid vault salt: {e}"))?;
        if salt.len() < 16 {
            return Err("Vault salt is too short".to_string());
        }

        let mut candidate_key = derive_key(
            master_password,
            &salt,
            persisted.kdf.log_n,
            persisted.kdf.r,
            persisted.kdf.p,
        )?;

        let is_v2 = persisted.version >= 2;
        let verifier_aad: &[u8] = if is_v2 { VERIFIER_AAD } else { b"" };

        let verified = match decrypt_bytes_with_aad(&persisted.verifier, &candidate_key, verifier_aad)
        {
            Ok(mut pt) => {
                let eq = constant_time_eq(&pt, VERIFIER_PLAINTEXT);
                pt.zeroize();
                eq
            }
            Err(_) => false,
        };

        if !verified {
            candidate_key.zeroize();
            self.record_failed_attempt(now_ms);
            return Ok(false);
        }

        // Verify whole-vault HMAC-SHA256 integrity MAC (strictly required on v2+)
        if is_v2 {
            let Some(ref stored_mac) = persisted.integrity_mac else {
                candidate_key.zeroize();
                return Ok(false);
            };
            let expected_mac = compute_vault_mac(&persisted, &candidate_key);
            if !constant_time_eq(stored_mac.as_bytes(), expected_mac.as_bytes()) {
                candidate_key.zeroize();
                return Ok(false);
            }
        }

        let mut decrypted_entries = HashMap::with_capacity(persisted.entries.len());
        for item in &persisted.entries {
            let entry_aad = if is_v2 {
                entry_aad_bytes(&item.id)
            } else {
                Vec::new()
            };
            let mut plaintext =
                match decrypt_bytes_with_aad(&item.encrypted, &candidate_key, &entry_aad) {
                    Ok(pt) => pt,
                    Err(_) => {
                        candidate_key.zeroize();
                        zeroize_entries_map(&mut decrypted_entries);
                        return Ok(false);
                    }
                };
            let entry_res = serde_json::from_slice::<VaultEntry>(&plaintext);
            plaintext.zeroize();
            let entry = match entry_res {
                Ok(e) if !is_v2 || e.id == item.id => e,
                _ => {
                    candidate_key.zeroize();
                    zeroize_entries_map(&mut decrypted_entries);
                    return Ok(false);
                }
            };
            decrypted_entries.insert(entry.id.clone(), entry);
        }

        self.lock();
        self.derived_key = Some(candidate_key);
        self.entries = decrypted_entries;
        self.initialized = true;
        self.failed_attempts = 0;
        self.locked_until_ms = None;
        self.last_activity_ms = now_ms;
        Ok(true)
    }

    /// Locks the vault immediately and zeroizes derived key AND all plaintext entry secrets in RAM.
    pub fn lock(&mut self) {
        self.zero_key();
        zeroize_entries_map(&mut self.entries);
        self.last_activity_ms = 0;
    }

    /// Lists entry metadata (without passwords/TOTP secrets), optionally filtered by strict origin match.
    pub fn list(&self, origin: Option<&str>) -> Vec<VaultEntrySummary> {
        if !self.is_unlocked() {
            return Vec::new();
        }

        let target = origin.map(str::trim).filter(|s| !s.is_empty());
        let mut results: Vec<VaultEntrySummary> = self
            .entries
            .values()
            .filter(|entry| match target {
                None => true,
                Some(t) => origins_match(&entry.origin, t),
            })
            .map(VaultEntrySummary::from)
            .collect();

        results.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
        results
    }

    /// Retrieves a decrypted vault entry by ID when unlocked.
    pub fn get(&self, id: &str) -> Option<VaultEntry> {
        if !self.is_unlocked() {
            return None;
        }
        self.entries.get(id).cloned()
    }

    /// Creates or updates a vault entry, encrypting every entry with a fresh 12-byte GCM nonce,
    /// AAD binding its ID, and re-computing the whole-vault HMAC-SHA256 integrity MAC.
    pub fn save(&mut self, mut entry: VaultEntry) -> Result<VaultEntrySummary, String> {
        if !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }

        let now = now_millis();
        self.last_activity_ms = now;

        if entry.id.trim().is_empty() {
            entry.id = Uuid::new_v4().to_string();
            entry.created_at = now;
            if entry.password_updated_at == 0 {
                entry.password_updated_at = now;
            }
        } else if let Some(existing) = self.entries.get(&entry.id) {
            entry.created_at = existing.created_at;
            if existing.password != entry.password || entry.password_updated_at == 0 {
                entry.password_updated_at = now;
            }
        } else {
            if entry.created_at == 0 {
                entry.created_at = now;
            }
            if entry.password_updated_at == 0 {
                entry.password_updated_at = now;
            }
        }

        entry.title = entry.title.trim().to_string();
        entry.origin = entry.origin.trim().to_string();
        entry.username = entry.username.trim().to_string();
        entry.updated_at = now;

        let summary = VaultEntrySummary::from(&entry);
        if let Some(mut old) = self.entries.insert(entry.id.clone(), entry) {
            zeroize_entry(&mut old);
        }
        self.sync_and_persist()?;
        Ok(summary)
    }

    /// Deletes a vault entry by ID, zeroizing its removed copy, and persists the updated vault.
    pub fn delete(&mut self, id: &str) -> Result<bool, String> {
        if !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }
        self.last_activity_ms = now_millis();
        let Some(mut removed) = self.entries.remove(id) else {
            return Ok(false);
        };
        zeroize_entry(&mut removed);
        self.sync_and_persist()?;
        Ok(true)
    }

    /// Generates an RFC 6238 6-digit TOTP code for a stored vault entry by ID.
    pub fn entry_totp(&self, id: &str, now_secs: u64) -> Result<TotpCode, String> {
        if !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }
        let entry = self
            .entries
            .get(id)
            .ok_or_else(|| "Vault entry not found".to_string())?;
        let secret = entry
            .totp_secret
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| "Entry does not have a TOTP secret configured".to_string())?;
        Self::generate_totp(secret, now_secs)
    }

    /// Generates an RFC 6238 SHA-1 6-digit TOTP code (30s period) from a Base32 secret.
    pub fn generate_totp(secret_base32: &str, now_secs: u64) -> Result<TotpCode, String> {
        const PERIOD: u64 = 30;
        let mut key = decode_base32(secret_base32)?;
        if key.is_empty() {
            return Err("Empty TOTP secret".to_string());
        }

        let counter = now_secs / PERIOD;
        let counter_bytes = counter.to_be_bytes();
        let mut mac = hmac_sha1(&key, &counter_bytes);
        key.zeroize();

        let offset = (mac[19] & 0x0f) as usize;
        let binary = ((u32::from(mac[offset] & 0x7f)) << 24)
            | ((u32::from(mac[offset + 1])) << 16)
            | ((u32::from(mac[offset + 2])) << 8)
            | u32::from(mac[offset + 3]);
        mac.zeroize();

        let code = format!("{:06}", binary % 1_000_000);
        let remaining_secs = PERIOD - (now_secs % PERIOD);
        Ok(TotpCode {
            code,
            remaining_secs,
            period: PERIOD,
        })
    }

    /// Generates a cryptographically strong password using `OsRng` with rejection sampling
    /// and Fisher-Yates shuffling.
    pub fn generate_password(
        &self,
        length: usize,
        upper: bool,
        lower: bool,
        digits: bool,
        symbols: bool,
    ) -> String {
        let clamped_len = length.clamp(8, 128);

        const LOWER: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
        const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
        const DIGITS: &[u8] = b"23456789";
        const SYMBOLS: &[u8] = b"!@#$%^&*()-_=+[]{};:,.?";

        let mut pools: Vec<&[u8]> = Vec::with_capacity(4);
        if lower {
            pools.push(LOWER);
        }
        if upper {
            pools.push(UPPER);
        }
        if digits {
            pools.push(DIGITS);
        }
        if symbols {
            pools.push(SYMBOLS);
        }
        if pools.is_empty() {
            pools.push(LOWER);
        }

        let mut all_chars: Vec<u8> = Vec::new();
        for pool in &pools {
            all_chars.extend_from_slice(pool);
        }

        let mut chars: Vec<u8> = Vec::with_capacity(clamped_len);
        for pool in &pools {
            let idx = random_index(pool.len());
            chars.push(pool[idx]);
        }

        while chars.len() < clamped_len {
            let idx = random_index(all_chars.len());
            chars.push(all_chars[idx]);
        }

        for i in (1..chars.len()).rev() {
            let j = random_index(i + 1);
            chars.swap(i, j);
        }

        String::from_utf8(chars).unwrap_or_default()
    }

    /// Analyzes password strength, reuse, age (>180d), and 2FA coverage across the unlocked vault.
    pub fn analyze_health(&self) -> VaultHealthReport {
        self.analyze_health_at(now_millis())
    }

    /// Deterministic version of `analyze_health` using explicit timestamp `now_ms`.
    pub fn analyze_health_at(&self, now_ms: u64) -> VaultHealthReport {
        if !self.is_unlocked() || self.entries.is_empty() {
            return VaultHealthReport {
                score: if self.is_unlocked() { 100 } else { 0 },
                ..VaultHealthReport::default()
            };
        }

        let total = self.entries.len();
        let mut pw_groups: HashMap<&str, Vec<&str>> = HashMap::new();
        for entry in self.entries.values() {
            pw_groups
                .entry(entry.password.as_str())
                .or_default()
                .push(entry.id.as_str());
        }

        let mut weak_ids = Vec::new();
        let mut reused_ids = Vec::new();
        let mut old_ids = Vec::new();
        let mut short_count = 0usize;
        let mut missing_totp_count = 0usize;

        for entry in self.entries.values() {
            let len = entry.password.chars().count();
            if len < 12 {
                short_count += 1;
            }
            if is_weak_password(&entry.password, &entry.username, &entry.origin) {
                weak_ids.push(entry.id.clone());
            }
            if pw_groups
                .get(entry.password.as_str())
                .map(|ids| ids.len() > 1)
                .unwrap_or(false)
            {
                reused_ids.push(entry.id.clone());
            }
            let pw_ts = if entry.password_updated_at > 0 {
                entry.password_updated_at
            } else {
                entry.updated_at
            };
            if pw_ts > 0 && now_ms.saturating_sub(pw_ts) > OLD_PASSWORD_DAYS_MS {
                old_ids.push(entry.id.clone());
            }
            let has_totp = entry
                .totp_secret
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            if !has_totp {
                missing_totp_count += 1;
            }
        }

        weak_ids.sort();
        reused_ids.sort();
        old_ids.sort();

        let weak_count = weak_ids.len();
        let reused_count = reused_ids.len();
        let old_count = old_ids.len();

        let total_f = total as f64;
        let penalty = (weak_count as f64 / total_f) * 40.0
            + (reused_count as f64 / total_f) * 30.0
            + (short_count as f64 / total_f) * 10.0
            + (old_count as f64 / total_f) * 10.0
            + (missing_totp_count as f64 / total_f) * 10.0;
        let score = (100.0 - penalty).round().clamp(0.0, 100.0) as u8;

        VaultHealthReport {
            score,
            total_entries: total,
            weak_count,
            short_count,
            reused_count,
            old_count,
            missing_totp_count,
            weak_ids,
            reused_ids,
            old_ids,
        }
    }

    pub fn vault_file_path(&self) -> &Path {
        &self.vault_file_path
    }

    fn record_failed_attempt(&mut self, now_ms: u64) {
        self.failed_attempts = self.failed_attempts.saturating_add(1);
        if self.failed_attempts >= LOCKOUT_THRESHOLD {
            let exponent = (self.failed_attempts - LOCKOUT_THRESHOLD).min(10);
            let backoff = BASE_LOCKOUT_MS
                .saturating_mul(1u64 << exponent)
                .min(MAX_LOCKOUT_MS);
            self.locked_until_ms = Some(now_ms.saturating_add(backoff));
        }
    }

    fn zero_key(&mut self) {
        if let Some(mut key) = self.derived_key.take() {
            key.zeroize();
        }
    }

    fn load_persisted_header(&mut self) {
        if let Ok(raw) = fs::read_to_string(&self.vault_file_path) {
            if let Ok(parsed) = serde_json::from_str::<PersistedVaultFile>(&raw) {
                if (parsed.version == 1 || parsed.version == VAULT_VERSION)
                    && !parsed.kdf.salt.is_empty()
                {
                    self.persisted = Some(parsed);
                    self.initialized = true;
                }
            }
        }
    }

    fn sync_and_persist(&mut self) -> Result<(), String> {
        let key = self
            .derived_key
            .ok_or_else(|| "Password vault is locked".to_string())?;
        let persisted = self
            .persisted
            .as_mut()
            .ok_or_else(|| "Vault metadata not initialized".to_string())?;

        let mut encrypted_entries = Vec::with_capacity(self.entries.len());
        for entry in self.entries.values() {
            let mut json = serde_json::to_vec(entry)
                .map_err(|e| format!("Failed to serialize vault entry: {e}"))?;
            let aad = entry_aad_bytes(&entry.id);
            let enc_res = encrypt_bytes_with_aad(&json, &key, &aad);
            json.zeroize();
            let encrypted = enc_res?;
            encrypted_entries.push(PersistedVaultEntry {
                id: entry.id.clone(),
                encrypted,
            });
        }
        encrypted_entries.sort_by(|a, b| a.id.cmp(&b.id));

        persisted.version = VAULT_VERSION;
        persisted.verifier = encrypt_bytes_with_aad(VERIFIER_PLAINTEXT, &key, VERIFIER_AAD)?;
        persisted.entries = encrypted_entries;
        persisted.updated_at = now_millis();
        persisted.integrity_mac = Some(compute_vault_mac(persisted, &key));

        self.persist_atomic()
    }

    fn persist_atomic(&self) -> Result<(), String> {
        let persisted = self
            .persisted
            .as_ref()
            .ok_or_else(|| "No vault state to persist".to_string())?;

        if let Some(parent) = self.vault_file_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create vault directory: {e}"))?;
        }

        let payload = serde_json::to_string_pretty(persisted)
            .map_err(|e| format!("Failed to serialize vault file: {e}"))?;

        let mut suffix = [0u8; 8];
        OsRng.fill_bytes(&mut suffix);
        let tmp_name = format!(
            "vault.enc.{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}.tmp",
            suffix[0], suffix[1], suffix[2], suffix[3], suffix[4], suffix[5], suffix[6], suffix[7]
        );
        let tmp_path = self
            .vault_file_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(tmp_name);

        fs::write(&tmp_path, payload).map_err(|e| format!("Failed to write temp vault: {e}"))?;
        if let Err(rename_err) = fs::rename(&tmp_path, &self.vault_file_path) {
            let _ = fs::remove_file(&self.vault_file_path);
            if let Err(err) = fs::rename(&tmp_path, &self.vault_file_path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(format!(
                    "Failed to atomically persist vault ({rename_err}): {err}"
                ));
            }
        }

        Ok(())
    }
}

fn validate_kdf_meta(kdf: &KdfMeta) -> Result<(), String> {
    if kdf.algorithm != "scrypt" {
        return Err(format!("Unsupported KDF algorithm: {}", kdf.algorithm));
    }
    if !(MIN_SCRYPT_LOG_N..=MAX_SCRYPT_LOG_N).contains(&kdf.log_n) {
        return Err(format!(
            "Vault KDF log_n {} outside allowed range {}..={}",
            kdf.log_n, MIN_SCRYPT_LOG_N, MAX_SCRYPT_LOG_N
        ));
    }
    if !(MIN_SCRYPT_R..=MAX_SCRYPT_R).contains(&kdf.r) {
        return Err(format!(
            "Vault KDF r {} outside allowed range {}..={}",
            kdf.r, MIN_SCRYPT_R, MAX_SCRYPT_R
        ));
    }
    if !(MIN_SCRYPT_P..=MAX_SCRYPT_P).contains(&kdf.p) {
        return Err(format!(
            "Vault KDF p {} outside allowed range {}..={}",
            kdf.p, MIN_SCRYPT_P, MAX_SCRYPT_P
        ));
    }
    if kdf.key_len != KEY_LEN {
        return Err(format!("Invalid vault key_len: {}", kdf.key_len));
    }
    Ok(())
}

fn entry_aad_bytes(entry_id: &str) -> Vec<u8> {
    format!("aether-vault:v2:entry:{entry_id}").into_bytes()
}

fn zeroize_entry(entry: &mut VaultEntry) {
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

fn zeroize_entries_map(map: &mut HashMap<String, VaultEntry>) {
    for (_, mut entry) in map.drain() {
        zeroize_entry(&mut entry);
    }
}

fn derive_key(
    password: &str,
    salt: &[u8],
    log_n: u8,
    r: u32,
    p: u32,
) -> Result<[u8; KEY_LEN], String> {
    let params = ScryptParams::new(log_n, r, p, KEY_LEN)
        .map_err(|e| format!("Invalid scrypt parameters: {e}"))?;
    let mut key = [0u8; KEY_LEN];
    scrypt(password.as_bytes(), salt, &params, &mut key)
        .map_err(|e| format!("scrypt key derivation failed: {e}"))?;
    Ok(key)
}

fn encrypt_bytes_with_aad(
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
        .encrypt(nonce, Payload { msg: plaintext, aad })
        .map_err(|e| format!("AES-256-GCM encryption failed: {e}"))?;

    Ok(EncryptedBlob {
        iv: B64.encode(nonce_bytes),
        ciphertext: B64.encode(ciphertext),
    })
}

fn decrypt_bytes_with_aad(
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
fn compute_vault_mac(persisted: &PersistedVaultFile, master_key: &[u8; KEY_LEN]) -> String {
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

    let tag = hmac_sha256(&mac_key, &msg);
    mac_key.zeroize();
    B64.encode(tag)
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK_LEN: usize = 64;
    let mut key_block = [0u8; BLOCK_LEN];
    if key.len() > BLOCK_LEN {
        let digest = Sha256::digest(key);
        key_block[..32].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_LEN];
    let mut opad = [0x5cu8; BLOCK_LEN];
    for i in 0..BLOCK_LEN {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let out: [u8; 32] = outer.finalize().into();

    key_block.zeroize();
    ipad.zeroize();
    opad.zeroize();
    out
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn random_index(upper_bound: usize) -> usize {
    debug_assert!(upper_bound > 0);
    let bound = upper_bound as u64;
    let zone = u64::MAX - (u64::MAX % bound);
    loop {
        let val = OsRng.next_u64();
        if val < zone {
            return (val % bound) as usize;
        }
    }
}

// ============================================================================
// Strict Scheme + Registrable-Domain Origin Matching (PSL-aware)
// ============================================================================

struct ParsedOrigin {
    scheme: String,
    host: String,
    port: Option<u16>,
}

fn parse_origin_strict(input: &str) -> Option<ParsedOrigin> {
    let trimmed = input.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = if trimmed.contains("://") {
        trimmed
    } else {
        format!("https://{trimmed}")
    };
    let parsed = url::Url::parse(&candidate).ok()?;
    let host = parsed.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some(ParsedOrigin {
        scheme: parsed.scheme().to_ascii_lowercase(),
        host,
        port: parsed.port(),
    })
}

fn registrable_domain(host: &str) -> Option<String> {
    if host.is_empty() || host.parse::<std::net::IpAddr>().is_ok() || !host.contains('.') {
        return Some(host.to_string());
    }
    // Check known multi-tenant / multi-level public suffixes
    for &ps in PUBLIC_SUFFIXES {
        if host == ps {
            return None; // Bare public suffix cannot match subdomains
        }
        if let Some(prefix) = host.strip_suffix(&format!(".{ps}")) {
            let label = prefix.rsplit('.').next()?;
            if !label.is_empty() {
                return Some(format!("{label}.{ps}"));
            }
        }
    }
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() >= 2 {
        Some(format!(
            "{}.{}",
            parts[parts.len() - 2],
            parts[parts.len() - 1]
        ))
    } else {
        Some(host.to_string())
    }
}

/// Strictly matches two origins:
/// - Requires matching scheme (an `https://` entry NEVER matches an insecure `http://` page!)
/// - Requires matching explicit port if set
/// - Allows exact host match OR same registrable domain (eTLD+1), blocking public-suffix
///   cross-tenant matches like `alice.github.io` vs `bob.github.io` or `a.co.uk` vs `b.co.uk`.
pub fn origins_match(entry_origin: &str, target_origin: &str) -> bool {
    let (Some(entry), Some(target)) = (
        parse_origin_strict(entry_origin),
        parse_origin_strict(target_origin),
    ) else {
        return false;
    };

    // Never leak an HTTPS credential to an HTTP page (or mismatched scheme)
    if entry.scheme != target.scheme {
        return false;
    }
    if entry.port != target.port {
        return false;
    }
    if entry.host == target.host {
        return true;
    }

    let (Some(entry_reg), Some(target_reg)) = (
        registrable_domain(&entry.host),
        registrable_domain(&target.host),
    ) else {
        return false;
    };

    entry_reg == target_reg
        && (entry.host == entry_reg
            || target.host == target_reg
            || (entry.host.ends_with(&format!(".{entry_reg}"))
                && target.host.ends_with(&format!(".{target_reg}"))))
}

fn is_weak_password(password: &str, username: &str, origin: &str) -> bool {
    let len = password.chars().count();
    if len < 10 {
        return true;
    }
    let lower = password.to_ascii_lowercase();
    if COMMON_WEAK_PASSWORDS.contains(&lower.as_str()) {
        return true;
    }
    let user_l = username.trim().to_ascii_lowercase();
    if user_l.len() >= 4 && lower.contains(&user_l) {
        return true;
    }
    if let Some(parsed) = parse_origin_strict(origin) {
        let base = parsed.host.split('.').next().unwrap_or("");
        if base.len() >= 4 && lower.contains(base) {
            return true;
        }
    }

    let has_lower = password.chars().any(|c| c.is_ascii_lowercase());
    let has_upper = password.chars().any(|c| c.is_ascii_uppercase());
    let has_digit = password.chars().any(|c| c.is_ascii_digit());
    let has_symbol = password.chars().any(|c| !c.is_ascii_alphanumeric());
    let classes = usize::from(has_lower)
        + usize::from(has_upper)
        + usize::from(has_digit)
        + usize::from(has_symbol);

    len < 14 && classes < 3
}

// ============================================================================
// Pure-Rust RFC 4648 Base32 + RFC 3174 SHA-1 + RFC 2104 HMAC-SHA1 (for TOTP)
// ============================================================================

fn decode_base32(input: &str) -> Result<Vec<u8>, String> {
    let cleaned: String = input
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != '-' && *c != '=')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if cleaned.is_empty() {
        return Err("Invalid empty Base32 secret".to_string());
    }

    let mut out = Vec::with_capacity((cleaned.len() * 5) / 8);
    let mut buffer: u32 = 0;
    let mut bits_left: u32 = 0;

    for ch in cleaned.bytes() {
        let val = match ch {
            b'A'..=b'Z' => (ch - b'A') as u32,
            b'2'..=b'7' => (ch - b'2') as u32 + 26,
            _ => return Err(format!("Invalid Base32 character: '{}'", ch as char)),
        };
        buffer = (buffer << 5) | val;
        bits_left += 5;
        if bits_left >= 8 {
            bits_left -= 8;
            out.push(((buffer >> bits_left) & 0xff) as u8);
        }
    }
    Ok(out)
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let (chunks, _) = padded.as_chunks::<64>();
    for chunk in chunks {
        let mut w = [0u32; 80];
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
            let temp = a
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
        }

        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

fn hmac_sha1(key: &[u8], data: &[u8]) -> [u8; 20] {
    const BLOCK_LEN: usize = 64;
    let mut key_block = [0u8; BLOCK_LEN];
    if key.len() > BLOCK_LEN {
        let digest = sha1(key);
        key_block[..20].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_LEN];
    let mut opad = [0x5cu8; BLOCK_LEN];
    for i in 0..BLOCK_LEN {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner_buf = Vec::with_capacity(BLOCK_LEN + data.len());
    inner_buf.extend_from_slice(&ipad);
    inner_buf.extend_from_slice(data);
    let inner_hash = sha1(&inner_buf);

    let mut outer_buf = Vec::with_capacity(BLOCK_LEN + 20);
    outer_buf.extend_from_slice(&opad);
    outer_buf.extend_from_slice(&inner_hash);
    let out = sha1(&outer_buf);

    key_block.zeroize();
    ipad.zeroize();
    opad.zeroize();
    inner_buf.zeroize();
    outer_buf.zeroize();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("aether-vault-test-{}-{}", name, Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_entry(title: &str, origin: &str, username: &str, password: &str) -> VaultEntry {
        VaultEntry {
            id: String::new(),
            title: title.into(),
            origin: origin.into(),
            username: username.into(),
            password: password.into(),
            notes: None,
            created_at: 0,
            updated_at: 0,
            last_used_at: None,
            totp_secret: None,
            password_updated_at: 0,
        }
    }

    #[test]
    fn enforces_10_char_password_prevents_overwrite_and_roundtrips() {
        let dir = temp_dir("roundtrip");
        let mut vault = PasswordVault::new(dir.clone());
        assert!(!vault.status().initialized);

        // Passwords shorter than 10 chars rejected
        assert!(!vault.setup("short9999").unwrap());
        assert!(vault.setup("SuperSecretMaster#2026").unwrap());

        // Second setup() refuses to overwrite existing initialized vault
        assert!(vault.setup("AnotherPassword#2026").is_err());

        let mut gh = sample_entry("GitHub", "https://github.com", "octocat", "UltraSecret!9876");
        gh.totp_secret = Some("JBSWY3DPEHPK3PXP".into());
        let saved = vault.save(gh).unwrap();
        assert!(saved.has_totp);

        // Zero plaintext leakage on disk
        let disk_raw = fs::read_to_string(vault.vault_file_path()).unwrap();
        assert!(!disk_raw.contains("UltraSecret!9876"));
        assert!(!disk_raw.contains("octocat"));
        assert!(!disk_raw.contains("JBSWY3DPEHPK3PXP"));
        assert!(disk_raw.contains("integrityMac"));

        // Lock & reload
        vault.lock();
        assert!(!vault.is_unlocked());
        let mut vault2 = PasswordVault::new(dir.clone());
        assert!(vault2.unlock("SuperSecretMaster#2026").unwrap());
        let loaded = vault2.get(&saved.id).unwrap();
        assert_eq!(loaded.password, "UltraSecret!9876");
        assert_eq!(loaded.totp_secret.as_deref(), Some("JBSWY3DPEHPK3PXP"));

        // Explicit reset_vault works intentionally
        assert!(vault2.reset_vault("BrandNewMaster#2027").unwrap());
        assert_eq!(vault2.list(None).len(), 0);

        let _ = fs::remove_dir_all(&dir);
    }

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

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn enforces_brute_force_lockout_and_idle_auto_lock() {
        let dir = temp_dir("lockout");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("MasterPass#2026").unwrap();
        vault.set_auto_lock_minutes(5);
        vault.touch(1_000_000);

        // Idle auto-lock triggers after 5 minutes
        assert!(!vault.check_auto_lock(1_000_000 + 299_000));
        assert!(vault.is_unlocked());
        assert!(vault.check_auto_lock(1_000_000 + 300_000));
        assert!(!vault.is_unlocked());

        // 5 consecutive failed unlocks trigger exponential lockout
        let mut t = 2_000_000;
        for _ in 0..5 {
            assert!(!vault.unlock_at("WrongMasterPass!", t).unwrap());
            t += 1000;
        }
        assert_eq!(vault.status().failed_attempts, 5);
        assert!(vault.status().locked_until.is_some());

        // Even correct password is rejected during lockout window
        assert!(vault.unlock_at("MasterPass#2026", t).is_err());

        // After lockout expires (+30s), correct password unlocks and resets counter
        assert!(vault.unlock_at("MasterPass#2026", t + 31_000).unwrap());
        assert_eq!(vault.status().failed_attempts, 0);
        assert!(vault.status().locked_until.is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn strict_origin_matching_blocks_http_downgrade_and_public_suffix_leaks() {
        assert!(origins_match("https://github.com", "https://gist.github.com"));
        assert!(origins_match("https://github.com", "https://github.com/login"));

        // Scheme downgrade blocked!
        assert!(!origins_match("https://bank.example.com", "http://bank.example.com"));
        assert!(!origins_match("https://bank.example.com", "http://sub.bank.example.com"));

        // Multi-tenant public suffix cross-subdomain blocked!
        assert!(!origins_match("https://alice.github.io", "https://bob.github.io"));
        assert!(!origins_match("https://alice.github.io", "https://github.io"));
        assert!(!origins_match("https://site1.co.uk", "https://site2.co.uk"));
        assert!(!origins_match("https://app1.vercel.app", "https://app2.vercel.app"));
        assert!(!origins_match("https://a.com.tr", "https://b.com.tr"));
        assert!(origins_match("https://shop.example.com.tr", "https://login.example.com.tr"));
    }

    #[test]
    fn totp_matches_rfc6238_vector_and_health_analyzer_scores_accurately() {
        // RFC 6238 test secret "12345678901234567890" -> Base32: GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ
        // At T = 59s, RFC 6238 8-digit value is 94287082 -> 6-digit value is 287082.
        let totp =
            PasswordVault::generate_totp("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", 59).unwrap();
        assert_eq!(totp.code, "287082");
        assert_eq!(totp.remaining_secs, 1);
        assert_eq!(totp.period, 30);

        // Health analyzer checks weak, short, reused, old, and missing 2FA
        let dir = temp_dir("health");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("StrongMaster#2026").unwrap();

        let now = now_millis();
        let mut e1 = sample_entry("Weak1", "https://a.example", "alice", "password123");
        e1.password_updated_at = now.saturating_sub(OLD_PASSWORD_DAYS_MS + 10_000);
        vault.save(e1).unwrap();

        let e2 = sample_entry("Reused", "https://b.example", "alice", "password123");
        vault.save(e2).unwrap();

        let mut e3 = sample_entry("Strong", "https://c.example", "alice", "X9!kL2#mQ8$vP4&wR7");
        e3.totp_secret = Some("JBSWY3DPEHPK3PXP".into());
        e3.password_updated_at = now;
        vault.save(e3).unwrap();

        let report = vault.analyze_health_at(now);
        assert_eq!(report.total_entries, 3);
        assert_eq!(report.weak_count, 2);
        assert_eq!(report.reused_count, 2);
        assert_eq!(report.short_count, 2);
        assert_eq!(report.old_count, 1);
        assert_eq!(report.missing_totp_count, 2);
        assert!(report.score < 60);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn generates_strong_random_passwords() {
        let dir = temp_dir("gen");
        let vault = PasswordVault::new(dir.clone());

        let p1 = vault.generate_password(24, true, true, true, true);
        let p2 = vault.generate_password(24, true, true, true, true);
        assert_eq!(p1.len(), 24);
        assert_ne!(p1, p2);
        assert!(p1.chars().any(|c| c.is_ascii_lowercase()));
        assert!(p1.chars().any(|c| c.is_ascii_uppercase()));
        assert!(p1.chars().any(|c| c.is_ascii_digit()));
        assert!(p1.chars().any(|c| !c.is_ascii_alphanumeric()));

        let p_lower = vault.generate_password(16, false, true, false, false);
        assert_eq!(p_lower.len(), 16);
        assert!(p_lower.chars().all(|c| c.is_ascii_lowercase()));

        let _ = fs::remove_dir_all(&dir);
    }
}
