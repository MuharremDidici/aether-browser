//! Pure-Rust AES-256-GCM Encrypted Password Vault for Aether Browser v2.
//!
//! Cryptographic design:
//! - Key derivation: `scrypt` (log_n = 14 / N = 16384, r = 8, p = 1, 32-byte key) with 32-byte OS CSPRNG salt.
//! - Authenticated encryption: AES-256-GCM with a freshly generated 12-byte random nonce per entry and per write.
//! - Integrity: 16-byte GCM auth tag verified on every unlock/decrypt; any tampering fails immediately.
//! - Memory safety: Derived key bytes are zeroized on `lock()` and `Drop` via `zeroize`.
//! - Persistence: Atomic write via temp file + rename to `vault.enc.json`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use rand::rngs::OsRng;
use rand::RngCore;
use scrypt::{scrypt, Params as ScryptParams};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroize;

use aether_core::models::{now_millis, VaultEntry, VaultEntrySummary, VaultStatus};

const VAULT_VERSION: u32 = 1;
const SCRYPT_LOG_N: u8 = 14; // N = 16384
const SCRYPT_R: u32 = 8;
const SCRYPT_P: u32 = 1;
const KEY_LEN: usize = 32;
const SALT_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const VERIFIER_PLAINTEXT: &[u8] = b"aether-vault-v2-verified";
const DEFAULT_AUTO_LOCK_MINUTES: u32 = 15;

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
}

pub struct PasswordVault {
    vault_file_path: PathBuf,
    auto_lock_minutes: u32,
    initialized: bool,
    persisted: Option<PersistedVaultFile>,
    derived_key: Option<[u8; KEY_LEN]>,
    entries: HashMap<String, VaultEntry>,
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
        };
        vault.load_persisted_header();
        vault
    }

    pub fn is_unlocked(&self) -> bool {
        self.derived_key.is_some()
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
        }
    }

    /// Initializes a brand-new encrypted vault with a master password (min 4 chars).
    pub fn setup(&mut self, master_password: &str) -> Result<bool, String> {
        if master_password.chars().count() < 4 {
            return Ok(false);
        }

        let mut salt = [0u8; SALT_LEN];
        OsRng.fill_bytes(&mut salt);

        let key = derive_key(master_password, &salt, SCRYPT_LOG_N, SCRYPT_R, SCRYPT_P)?;
        let verifier = encrypt_bytes(VERIFIER_PLAINTEXT, &key)?;

        self.zero_key();
        self.derived_key = Some(key);
        self.entries.clear();
        self.initialized = true;

        self.persisted = Some(PersistedVaultFile {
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
        });

        self.persist_atomic()?;
        Ok(true)
    }

    /// Unlocks an existing vault using the master password.
    /// Returns `Ok(false)` on wrong password or tampered vault without leaking partial plaintext.
    pub fn unlock(&mut self, master_password: &str) -> Result<bool, String> {
        if master_password.is_empty() {
            return Ok(false);
        }

        if self.persisted.is_none() {
            self.load_persisted_header();
        }
        let persisted = match self.persisted.as_ref() {
            Some(p) => p,
            None => return Ok(false),
        };

        let salt = B64
            .decode(&persisted.kdf.salt)
            .map_err(|e| format!("Invalid vault salt: {e}"))?;

        let mut candidate_key = derive_key(
            master_password,
            &salt,
            persisted.kdf.log_n,
            persisted.kdf.r,
            persisted.kdf.p,
        )?;

        let verified = match decrypt_bytes(&persisted.verifier, &candidate_key) {
            Ok(pt) => pt == VERIFIER_PLAINTEXT,
            Err(_) => false,
        };

        if !verified {
            candidate_key.zeroize();
            return Ok(false);
        }

        let mut decrypted_entries = HashMap::with_capacity(persisted.entries.len());
        for item in &persisted.entries {
            let plaintext = match decrypt_bytes(&item.encrypted, &candidate_key) {
                Ok(pt) => pt,
                Err(_) => {
                    candidate_key.zeroize();
                    return Ok(false);
                }
            };
            let entry: VaultEntry = match serde_json::from_slice(&plaintext) {
                Ok(e) => e,
                Err(_) => {
                    candidate_key.zeroize();
                    return Ok(false);
                }
            };
            decrypted_entries.insert(entry.id.clone(), entry);
        }

        self.zero_key();
        self.derived_key = Some(candidate_key);
        self.entries = decrypted_entries;
        self.initialized = true;
        Ok(true)
    }

    /// Locks the vault immediately and zeroizes the derived key in memory.
    pub fn lock(&mut self) {
        self.zero_key();
        self.entries.clear();
    }

    /// Lists entry metadata (without passwords), optionally filtered by origin/domain.
    pub fn list(&self, origin: Option<&str>) -> Vec<VaultEntrySummary> {
        if !self.is_unlocked() {
            return Vec::new();
        }

        let target = origin.map(normalize_origin_key).filter(|s| !s.is_empty());
        let mut results: Vec<VaultEntrySummary> = self
            .entries
            .values()
            .filter(|entry| match &target {
                None => true,
                Some(t) => origins_match(&normalize_origin_key(&entry.origin), t),
            })
            .map(VaultEntrySummary::from)
            .collect();

        results.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        results
    }

    /// Retrieves a decrypted vault entry by ID when unlocked.
    pub fn get(&self, id: &str) -> Option<VaultEntry> {
        if !self.is_unlocked() {
            return None;
        }
        self.entries.get(id).cloned()
    }

    /// Creates or updates a vault entry, encrypting every entry with a fresh 12-byte GCM nonce.
    pub fn save(&mut self, mut entry: VaultEntry) -> Result<VaultEntrySummary, String> {
        if !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }

        let now = now_millis();
        if entry.id.trim().is_empty() {
            entry.id = Uuid::new_v4().to_string();
            entry.created_at = now;
        } else if let Some(existing) = self.entries.get(&entry.id) {
            entry.created_at = existing.created_at;
        } else if entry.created_at == 0 {
            entry.created_at = now;
        }

        entry.title = entry.title.trim().to_string();
        entry.origin = entry.origin.trim().to_string();
        entry.username = entry.username.trim().to_string();
        entry.updated_at = now;

        let summary = VaultEntrySummary::from(&entry);
        self.entries.insert(entry.id.clone(), entry);
        self.sync_and_persist()?;
        Ok(summary)
    }

    /// Deletes a vault entry by ID and persists the updated encrypted vault.
    pub fn delete(&mut self, id: &str) -> Result<bool, String> {
        if !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }
        let existed = self.entries.remove(id).is_some();
        if !existed {
            return Ok(false);
        }
        self.sync_and_persist()?;
        Ok(true)
    }

    /// Generates a cryptographically strong password using `OsRng` with rejection sampling.
    pub fn generate_password(
        &self,
        length: usize,
        symbols: bool,
        numbers: bool,
        uppercase: bool,
    ) -> String {
        let clamped_len = length.clamp(8, 128);

        const LOWER: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
        const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
        const DIGITS: &[u8] = b"23456789";
        const SYMBOLS: &[u8] = b"!@#$%^&*()-_=+[]{};:,.?";

        let mut pools: Vec<&[u8]> = vec![LOWER];
        if uppercase {
            pools.push(UPPER);
        }
        if numbers {
            pools.push(DIGITS);
        }
        if symbols {
            pools.push(SYMBOLS);
        }

        let mut all_chars: Vec<u8> = Vec::new();
        for pool in &pools {
            all_chars.extend_from_slice(pool);
        }

        let mut chars: Vec<u8> = Vec::with_capacity(clamped_len);
        // Guarantee at least one character from each enabled character class
        for pool in &pools {
            let idx = random_index(pool.len());
            chars.push(pool[idx]);
        }

        while chars.len() < clamped_len {
            let idx = random_index(all_chars.len());
            chars.push(all_chars[idx]);
        }

        // Fisher-Yates shuffle using OsRng
        for i in (1..chars.len()).rev() {
            let j = random_index(i + 1);
            chars.swap(i, j);
        }

        String::from_utf8(chars).unwrap_or_default()
    }

    pub fn vault_file_path(&self) -> &Path {
        &self.vault_file_path
    }

    fn zero_key(&mut self) {
        if let Some(mut key) = self.derived_key.take() {
            key.zeroize();
        }
    }

    fn load_persisted_header(&mut self) {
        if let Ok(raw) = fs::read_to_string(&self.vault_file_path) {
            if let Ok(parsed) = serde_json::from_str::<PersistedVaultFile>(&raw) {
                if parsed.version == VAULT_VERSION && !parsed.kdf.salt.is_empty() {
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
            let json = serde_json::to_vec(entry)
                .map_err(|e| format!("Failed to serialize vault entry: {e}"))?;
            // Fresh random 12-byte GCM nonce per entry on every save
            let encrypted = encrypt_bytes(&json, &key)?;
            encrypted_entries.push(PersistedVaultEntry {
                id: entry.id.clone(),
                encrypted,
            });
        }

        persisted.verifier = encrypt_bytes(VERIFIER_PLAINTEXT, &key)?;
        persisted.entries = encrypted_entries;
        persisted.updated_at = now_millis();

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

        let mut suffix = [0u8; 4];
        OsRng.fill_bytes(&mut suffix);
        let tmp_name = format!(
            "vault.enc.{:02x}{:02x}{:02x}{:02x}.tmp",
            suffix[0], suffix[1], suffix[2], suffix[3]
        );
        let tmp_path = self
            .vault_file_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(tmp_name);

        fs::write(&tmp_path, payload).map_err(|e| format!("Failed to write temp vault: {e}"))?;
        // On Windows, fs::rename fails if target exists in some older environments,
        // though Rust std::fs::rename uses MoveFileExW with MOVEFILE_REPLACE_EXISTING.
        if let Err(rename_err) = fs::rename(&tmp_path, &self.vault_file_path) {
            let _ = fs::remove_file(&self.vault_file_path);
            fs::rename(&tmp_path, &self.vault_file_path)
                .map_err(|e| format!("Failed to atomically persist vault ({rename_err}): {e}"))?;
        }

        Ok(())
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

fn encrypt_bytes(plaintext: &[u8], key: &[u8; KEY_LEN]) -> Result<EncryptedBlob, String> {
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|e| format!("Failed to initialize AES-256-GCM cipher: {e}"))?;
    let mut nonce_bytes = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plaintext)
        .map_err(|e| format!("AES-256-GCM encryption failed: {e}"))?;

    Ok(EncryptedBlob {
        iv: B64.encode(nonce_bytes),
        ciphertext: B64.encode(ciphertext),
    })
}

fn decrypt_bytes(blob: &EncryptedBlob, key: &[u8; KEY_LEN]) -> Result<Vec<u8>, String> {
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
        .decrypt(Nonce::from_slice(&nonce_bytes), ciphertext.as_ref())
        .map_err(|_| "AES-256-GCM authentication failed".to_string())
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

fn normalize_origin_key(input: &str) -> String {
    let trimmed = input.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return String::new();
    }
    let candidate = if trimmed.contains("://") {
        trimmed.clone()
    } else {
        format!("https://{trimmed}")
    };
    if let Ok(parsed) = url::Url::parse(&candidate) {
        if let Some(host) = parsed.host_str() {
            return host.trim_end_matches('.').to_ascii_lowercase();
        }
    }
    trimmed
}

fn origins_match(entry_host: &str, target_host: &str) -> bool {
    entry_host == target_host
        || entry_host.ends_with(&format!(".{target_host}"))
        || target_host.ends_with(&format!(".{entry_host}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("aether-vault-test-{}-{}", name, Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn setup_encrypt_lock_unlock_and_zero_plaintext_on_disk() {
        let dir = temp_dir("roundtrip");
        let mut vault = PasswordVault::new(dir.clone());
        assert!(!vault.status().initialized);
        assert!(!vault.status().unlocked);

        // Short password rejected
        assert!(!vault.setup("123").unwrap());
        assert!(vault.setup("SuperSecretMaster#2026").unwrap());
        assert!(vault.status().initialized);
        assert!(vault.status().unlocked);

        let saved = vault
            .save(VaultEntry {
                id: String::new(),
                title: "GitHub".into(),
                origin: "https://github.com".into(),
                username: "octocat".into(),
                password: "UltraSecretPassword!987".into(),
                notes: Some("2FA enabled".into()),
                created_at: 0,
                updated_at: 0,
                last_used_at: None,
            })
            .unwrap();

        assert!(!saved.id.is_empty());
        assert_eq!(vault.status().entry_count, 1);

        // Verify zero plaintext leakage on disk
        let disk_raw = fs::read_to_string(vault.vault_file_path()).unwrap();
        assert!(!disk_raw.contains("UltraSecretPassword!987"));
        assert!(!disk_raw.contains("octocat"));
        assert!(!disk_raw.contains("github.com"));

        // Lock clears memory
        vault.lock();
        assert!(!vault.is_unlocked());
        assert!(vault.get(&saved.id).is_none());
        assert!(vault.list(None).is_empty());
        assert!(vault.save(VaultEntry {
            id: String::new(),
            title: "Locked".into(),
            origin: "https://example.com".into(),
            username: "u".into(),
            password: "p".into(),
            notes: None,
            created_at: 0,
            updated_at: 0,
            last_used_at: None,
        }).is_err());

        // Reload fresh instance from disk
        let mut vault2 = PasswordVault::new(dir.clone());
        assert!(vault2.status().initialized);
        assert!(!vault2.status().unlocked);
        assert_eq!(vault2.status().entry_count, 1);

        // Wrong master password rejected
        assert!(!vault2.unlock("WrongPassword!").unwrap());
        assert!(!vault2.is_unlocked());

        // Correct master password unlocks
        assert!(vault2.unlock("SuperSecretMaster#2026").unwrap());
        assert!(vault2.is_unlocked());

        let loaded = vault2.get(&saved.id).unwrap();
        assert_eq!(loaded.username, "octocat");
        assert_eq!(loaded.password, "UltraSecretPassword!987");

        // Origin / subdomain matching
        assert_eq!(vault2.list(Some("https://gist.github.com")).len(), 1);
        assert_eq!(vault2.list(Some("https://example.com")).len(), 0);

        // Update & delete
        let mut updated = loaded.clone();
        updated.password = "RotatedPassword!555".into();
        vault2.save(updated).unwrap();
        assert_eq!(vault2.get(&saved.id).unwrap().password, "RotatedPassword!555");
        assert!(vault2.delete(&saved.id).unwrap());
        assert_eq!(vault2.list(None).len(), 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_ciphertext_and_tag_tampering() {
        let dir = temp_dir("tamper");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("MasterKey#9999").unwrap();
        vault
            .save(VaultEntry {
                id: String::new(),
                title: "Bank".into(),
                origin: "https://bank.example".into(),
                username: "alice".into(),
                password: "BankSecret#42".into(),
                notes: None,
                created_at: 0,
                updated_at: 0,
                last_used_at: None,
            })
            .unwrap();
        vault.lock();

        // Tamper with a single byte inside the entry ciphertext/auth tag
        let raw = fs::read_to_string(vault.vault_file_path()).unwrap();
        let mut parsed: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
        let mut ct_bytes = B64.decode(&parsed.entries[0].encrypted.ciphertext).unwrap();
        let last = ct_bytes.len() - 1;
        ct_bytes[last] ^= 0x01;
        parsed.entries[0].encrypted.ciphertext = B64.encode(ct_bytes);
        fs::write(vault.vault_file_path(), serde_json::to_string_pretty(&parsed).unwrap()).unwrap();

        let mut tampered_vault = PasswordVault::new(dir.clone());
        assert!(!tampered_vault.unlock("MasterKey#9999").unwrap());
        assert!(!tampered_vault.is_unlocked());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn generates_strong_random_passwords() {
        let dir = temp_dir("gen");
        let vault = PasswordVault::new(dir.clone());

        let p1 = vault.generate_password(24, true, true, true);
        let p2 = vault.generate_password(24, true, true, true);
        assert_eq!(p1.len(), 24);
        assert_ne!(p1, p2);
        assert!(p1.chars().any(|c| c.is_ascii_lowercase()));
        assert!(p1.chars().any(|c| c.is_ascii_uppercase()));
        assert!(p1.chars().any(|c| c.is_ascii_digit()));
        assert!(p1.chars().any(|c| !c.is_ascii_alphanumeric()));

        let p_alpha = vault.generate_password(16, false, false, false);
        assert_eq!(p_alpha.len(), 16);
        assert!(p_alpha.chars().all(|c| c.is_ascii_lowercase()));

        let _ = fs::remove_dir_all(&dir);
    }
}
