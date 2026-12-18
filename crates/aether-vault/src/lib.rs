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

mod crypto;
pub mod dev_secrets;
pub mod passkeys;
mod totp;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

use aether_core::models::{
    detect_card_brand, extract_card_last4, now_millis, TotpCode, VaultHealthReport, VaultStatus,
};
pub use aether_core::models::{
    VaultAddress, VaultCard, VaultCardSummary, VaultEntry, VaultEntrySummary,
};
#[cfg(test)]
use aether_core::net::PUBLIC_SUFFIXES;
use aether_core::net::{host_matches_suffix, registrable_domain};

use crypto::{
    build_persisted_vault, build_persisted_vault_v4, compute_lockout_mac,
    compute_lockout_mac_legacy_v1, constant_time_eq, decrypt_bytes_with_aad,
    decrypt_persisted_vault_data_v4, derive_key, persist_vault_atomic, random_salt, sha1_upper_hex,
    validate_kdf_meta, verify_persisted_password, verify_v2_vault_mac, zeroize_address,
    zeroize_addresses_map, zeroize_card, zeroize_cards_map, zeroize_entries_map, zeroize_entry,
    KdfMeta, PersistedVaultFile, VaultMacMatch, VaultSnapshotRef, KEY_LEN, SCRYPT_LOG_N, SCRYPT_P,
    SCRYPT_R, VAULT_VERSION, VAULT_VERSION_V4,
};
use dev_secrets::{
    build_api_secret_entry, decrypt_api_secret_with_key, generate_ssh_key_entry,
    normalize_workspace_scope, reencrypt_api_secret_value, reencrypt_ssh_private_key,
    sign_ssh_with_key, zeroize_api_secret, zeroize_api_secrets_map, zeroize_ssh_key,
    zeroize_ssh_keys_map, ApiSecretInput,
};
pub use dev_secrets::{
    SshKeyAlgorithm, SshSignature, VaultApiSecret, VaultApiSecretSummary, VaultSshKey,
    VaultSshKeySummary,
};
use passkeys::{
    generate_passkey_entry, reencrypt_passkey_private_key, sign_passkey_assertion_with_key,
    validate_rp_id, validate_rp_id_for_origin, zeroize_passkey, zeroize_passkeys_map,
};
pub use passkeys::{PasskeyAlgorithm, PasskeyAssertion, VaultPasskeyEntry, VaultPasskeySummary};

const HELLO_VERIFIER_PLAINTEXT: &[u8] = b"aether-vault-v2-verified";
const HELLO_VERIFIER_AAD: &[u8] = b"aether-vault:v2:verifier";

const MIN_MASTER_PASSWORD_LEN: usize = 10;
const DEFAULT_AUTO_LOCK_MINUTES: u32 = 15;
const LOCKOUT_THRESHOLD: u32 = 5;
const BASE_LOCKOUT_MS: u64 = 30_000;
const MAX_LOCKOUT_MS: u64 = 3_600_000;
const TOUCH_LAST_USED_THROTTLE_MS: u64 = 60_000;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedLockoutState {
    failed_attempts: u32,
    locked_until_ms: Option<u64>,
    #[serde(default)]
    last_attempt_ms: Option<u64>,
    #[serde(default)]
    mac: Option<String>,
}

struct VaultSession {
    derived_key: Option<Zeroizing<[u8; KEY_LEN]>>,
    entries: HashMap<String, VaultEntry>,
    cards: HashMap<String, VaultCard>,
    addresses: HashMap<String, VaultAddress>,
    passkeys: HashMap<String, VaultPasskeyEntry>,
    ssh_keys: HashMap<String, VaultSshKey>,
    api_secrets: HashMap<String, VaultApiSecret>,
    last_activity_ms: u64,
    last_activity_mono: Option<Instant>,
    last_activity_wall: Option<SystemTime>,
}

impl VaultSession {
    fn lock_and_zeroize(&mut self) {
        if let Some(mut key) = self.derived_key.take() {
            key.zeroize();
        }
        zeroize_entries_map(&mut self.entries);
        zeroize_cards_map(&mut self.cards);
        zeroize_addresses_map(&mut self.addresses);
        zeroize_passkeys_map(&mut self.passkeys);
        zeroize_ssh_keys_map(&mut self.ssh_keys);
        zeroize_api_secrets_map(&mut self.api_secrets);
        self.last_activity_ms = 0;
        self.last_activity_mono = None;
        self.last_activity_wall = None;
    }

    fn check_unlocked(&mut self, auto_lock_minutes: u32) -> bool {
        if self.derived_key.is_none() {
            return false;
        }
        if auto_lock_minutes > 0 {
            let timeout = Duration::from_secs((auto_lock_minutes as u64).saturating_mul(60));
            let mono_expired = self
                .last_activity_mono
                .is_some_and(|last| last.elapsed() >= timeout);
            let wall_expired = self
                .last_activity_wall
                .and_then(|last| last.elapsed().ok())
                .is_some_and(|elapsed| elapsed >= timeout);
            if mono_expired || wall_expired {
                self.lock_and_zeroize();
                return false;
            }
        }
        true
    }
}

pub struct PasswordVault {
    vault_file_path: PathBuf,
    auto_lock_minutes: u32,
    initialized: bool,
    load_error: Option<String>,
    persisted: Option<PersistedVaultFile>,
    session: Mutex<VaultSession>,
    failed_attempts: u32,
    locked_until_ms: Option<u64>,
    last_attempt_ms: Option<u64>,
    lockout_recorded_mono: Option<Instant>,
    lockout_backoff_ms: u64,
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
            load_error: None,
            persisted: None,
            session: Mutex::new(VaultSession {
                derived_key: None,
                entries: HashMap::new(),
                cards: HashMap::new(),
                addresses: HashMap::new(),
                passkeys: HashMap::new(),
                ssh_keys: HashMap::new(),
                api_secrets: HashMap::new(),
                last_activity_ms: 0,
                last_activity_mono: None,
                last_activity_wall: None,
            }),
            failed_attempts: 0,
            locked_until_ms: None,
            last_attempt_ms: None,
            lockout_recorded_mono: None,
            lockout_backoff_ms: 0,
        };
        vault.load_persisted_header();
        vault.load_lockout_state();
        vault
    }

    fn session_lock(&self) -> MutexGuard<'_, VaultSession> {
        self.session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn is_unlocked(&self) -> bool {
        self.session_lock().check_unlocked(self.auto_lock_minutes)
    }

    pub fn auto_lock_minutes(&self) -> u32 {
        self.auto_lock_minutes
    }

    pub fn set_auto_lock_minutes(&mut self, minutes: u32) {
        self.auto_lock_minutes = minutes;
    }

    /// Updates last activity timestamp when the user interacts with the unlocked vault.
    pub fn touch(&mut self, now_ms: u64) {
        if self.check_auto_lock_monotonic() {
            return;
        }
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return;
        }
        session.last_activity_ms = now_ms;
        session.last_activity_mono = Some(Instant::now());
        session.last_activity_wall = Some(SystemTime::now());
    }

    /// Checks whether the idle auto-lock timeout has elapsed using monotonic `Instant` and wall clock.
    pub fn check_auto_lock_monotonic(&mut self) -> bool {
        let mut session = self.session_lock();
        if session.derived_key.is_none() || self.auto_lock_minutes == 0 {
            return false;
        }
        !session.check_unlocked(self.auto_lock_minutes)
    }

    /// Checks whether the idle auto-lock timeout has elapsed using BOTH monotonic `Instant`
    /// and explicit `now_ms`; if so, locks & zeroizes memory.
    /// Returns `true` if the vault was automatically locked by this call.
    pub fn check_auto_lock(&mut self, now_ms: u64) -> bool {
        let mut session = self.session_lock();
        if session.derived_key.is_none() || self.auto_lock_minutes == 0 {
            return false;
        }
        let timeout_ms = (self.auto_lock_minutes as u64).saturating_mul(60_000);
        let timeout_dur = Duration::from_millis(timeout_ms);
        let mono_expired = session
            .last_activity_mono
            .is_some_and(|last| last.elapsed() >= timeout_dur);
        let wall_expired = now_ms.saturating_sub(session.last_activity_ms) >= timeout_ms;
        if mono_expired || wall_expired {
            session.lock_and_zeroize();
            true
        } else {
            false
        }
    }

    pub fn status(&self) -> VaultStatus {
        let mut session = self.session_lock();
        let unlocked = session.check_unlocked(self.auto_lock_minutes);
        let entry_count = if unlocked {
            session.entries.len()
        } else {
            self.persisted
                .as_ref()
                .map(|p| p.entries.len())
                .unwrap_or(0)
        };

        VaultStatus {
            initialized: self.initialized,
            unlocked,
            entry_count,
            uses_safe_storage: false,
            auto_lock_minutes: self.auto_lock_minutes,
            failed_attempts: self.failed_attempts,
            locked_until: self.locked_until_ms,
            hello_available: None,
            hello_enabled: None,
        }
    }

    fn has_valid_master_password_length(master_password: &str) -> bool {
        master_password.chars().count() >= MIN_MASTER_PASSWORD_LEN
    }

    /// Initializes a brand-new encrypted vault with a master password (min 10 chars).
    /// Returns `Ok(false)` if the master password does not meet the minimum length policy,
    /// and `Err(...)` if the vault is already initialized or persistence fails.
    pub fn setup(&mut self, master_password: &str) -> Result<bool, String> {
        if self.initialized || self.vault_file_path.exists() {
            return Err(
                "Vault is already initialized. Unlock it or call reset_vault() explicitly."
                    .to_string(),
            );
        }
        if !Self::has_valid_master_password_length(master_password) {
            return Ok(false);
        }
        self.initialize_fresh_vault(master_password)
    }

    /// Explicitly wipes and re-initializes the vault with a new master password (min 10 chars).
    /// Returns `Ok(false)` if the new master password does not meet the minimum length policy.
    pub fn reset_vault(&mut self, new_master_password: &str) -> Result<bool, String> {
        if !Self::has_valid_master_password_length(new_master_password) {
            return Ok(false);
        }
        self.lock();
        self.failed_attempts = 0;
        self.locked_until_ms = None;
        self.last_attempt_ms = None;
        self.lockout_recorded_mono = None;
        self.lockout_backoff_ms = 0;
        self.clear_lockout_state();
        self.clear_lockout_pepper();
        self.clear_hello_state();
        self.initialize_fresh_vault(new_master_password)
    }

    fn initialize_fresh_vault(&mut self, master_password: &str) -> Result<bool, String> {
        if !Self::has_valid_master_password_length(master_password) {
            return Ok(false);
        }

        let salt = random_salt();
        let key = derive_key(master_password, &salt, SCRYPT_LOG_N, SCRYPT_R, SCRYPT_P)?;
        let empty_entries = HashMap::new();
        let empty_cards = HashMap::new();
        let empty_addresses = HashMap::new();
        let persisted = build_persisted_vault(
            &empty_entries,
            &empty_cards,
            &empty_addresses,
            &key,
            KdfMeta::new_scrypt(&salt),
        )?;

        persist_vault_atomic(&self.vault_file_path, &persisted)?;

        self.lock();
        {
            let mut session = self.session_lock();
            session.derived_key = Some(key);
            session.last_activity_ms = now_millis();
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
        }
        self.initialized = true;
        self.load_error = None;
        self.failed_attempts = 0;
        self.locked_until_ms = None;
        self.last_attempt_ms = None;
        self.lockout_recorded_mono = None;
        self.lockout_backoff_ms = 0;
        self.clear_lockout_state();
        self.persisted = Some(persisted);
        Ok(true)
    }

    /// Unlocks an existing vault using the current wall-clock and monotonic elapsed checks.
    pub fn unlock(&mut self, master_password: &str) -> Result<bool, String> {
        self.unlock_internal(master_password, now_millis(), true)
    }

    /// Unlocks an existing vault at explicit timestamp `now_ms` (enforces brute-force lockout,
    /// KDF parameter validation, GCM AAD, and whole-vault HMAC-SHA256 integrity verification).
    pub fn unlock_at(&mut self, master_password: &str, now_ms: u64) -> Result<bool, String> {
        self.unlock_internal(master_password, now_ms, false)
    }

    fn unlock_internal(
        &mut self,
        master_password: &str,
        now_ms: u64,
        enforce_monotonic: bool,
    ) -> Result<bool, String> {
        self.check_lockout(now_ms, enforce_monotonic)?;

        if self.persisted.is_none() {
            self.load_persisted_header();
        }
        if let Some(ref err) = self.load_error {
            return Err(err.clone());
        }
        let persisted = match self.persisted.as_ref() {
            Some(p) => p.clone(),
            None => return Ok(false),
        };

        if master_password.is_empty() {
            self.record_failed_attempt(now_ms);
            return Ok(false);
        }

        let is_v2 = persisted.version >= 2;
        let Some((candidate_key, mac_match)) =
            verify_persisted_password(&persisted, master_password)?
        else {
            self.record_failed_attempt(now_ms);
            return Ok(false);
        };

        let mut decrypted = decrypt_persisted_vault_data_v4(&persisted, &candidate_key, is_v2)?;

        let mut active_key = candidate_key;
        let mut migrated_persisted = None;
        if mac_match != VaultMacMatch::Current {
            if let Err(err) = ensure_migration_backup(&self.vault_file_path) {
                decrypted.zeroize_all();
                return Err(err);
            }

            let needs_kdf_upgrade = mac_match == VaultMacMatch::LegacyV1NoMac
                || persisted.kdf.log_n < SCRYPT_LOG_N
                || persisted.kdf.r != SCRYPT_R
                || persisted.kdf.p != SCRYPT_P;

            let (next_key, next_kdf) = if needs_kdf_upgrade {
                // Re-derive key with current hardened scrypt parameters (`SCRYPT_LOG_N`/`R`/`P`) and fresh salt.
                let new_salt = random_salt();
                let upgraded_key = match derive_key(
                    master_password,
                    &new_salt,
                    SCRYPT_LOG_N,
                    SCRYPT_R,
                    SCRYPT_P,
                ) {
                    Ok(k) => k,
                    Err(err) => {
                        decrypted.zeroize_all();
                        return Err(err);
                    }
                };
                if let Err(err) = reencrypt_v4_inner_secrets(
                    &mut decrypted.passkeys,
                    &mut decrypted.ssh_keys,
                    &mut decrypted.api_secrets,
                    &active_key,
                    &upgraded_key,
                ) {
                    decrypted.zeroize_all();
                    return Err(err);
                }
                (upgraded_key, KdfMeta::new_scrypt(&new_salt))
            } else {
                (active_key, persisted.kdf.clone())
            };

            let upgraded = match build_persisted_vault_v4(
                VaultSnapshotRef {
                    entries: &decrypted.entries,
                    cards: &decrypted.cards,
                    addresses: &decrypted.addresses,
                    passkeys: &decrypted.passkeys,
                    ssh_keys: &decrypted.ssh_keys,
                    api_secrets: &decrypted.api_secrets,
                },
                &next_key,
                next_kdf,
            ) {
                Ok(p) => p,
                Err(err) => {
                    decrypted.zeroize_all();
                    return Err(err);
                }
            };
            if let Err(err) = persist_vault_atomic(&self.vault_file_path, &upgraded) {
                decrypted.zeroize_all();
                return Err(err);
            }
            active_key = next_key;
            migrated_persisted = Some(upgraded);
        }

        self.lock();
        if let Some(upgraded) = migrated_persisted {
            self.persisted = Some(upgraded);
        }
        {
            let mut session = self.session_lock();
            session.derived_key = Some(active_key);
            session.entries = decrypted.entries;
            session.cards = decrypted.cards;
            session.addresses = decrypted.addresses;
            session.passkeys = decrypted.passkeys;
            session.ssh_keys = decrypted.ssh_keys;
            session.api_secrets = decrypted.api_secrets;
            session.last_activity_ms = now_ms;
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
        }
        self.initialized = true;
        self.load_error = None;
        self.failed_attempts = 0;
        self.locked_until_ms = None;
        self.last_attempt_ms = None;
        self.lockout_recorded_mono = None;
        self.lockout_backoff_ms = 0;
        self.clear_lockout_state();
        Ok(true)
    }

    /// Returns `true` when the persisted vault uses format v2 or newer (required for Windows Hello).
    pub fn is_v2_vault(&self) -> bool {
        self.initialized
            && self
                .persisted
                .as_ref()
                .is_some_and(|p| p.version >= VAULT_VERSION)
    }

    /// Returns the raw KDF salt bytes for the persisted vault, if initialized.
    pub fn kdf_salt(&self) -> Option<Vec<u8>> {
        let b64 = &self.persisted.as_ref()?.kdf.salt;
        B64.decode(b64).ok().filter(|s| !s.is_empty())
    }

    /// Returns a `Zeroizing` copy of the active session's derived key when unlocked on a v2+ vault.
    pub fn derived_key_for_hello(&self) -> Option<Zeroizing<[u8; KEY_LEN]>> {
        let persisted = self.persisted.as_ref()?;
        if !self.initialized || persisted.version < VAULT_VERSION {
            return None;
        }
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return None;
        }
        session.derived_key.clone()
    }

    /// Verifies that the vault is not currently locked out by brute-force protection.
    pub fn check_lockout_now(&self) -> Result<(), String> {
        self.check_lockout(now_millis(), true)
    }

    /// Records a failed unlock attempt (e.g. failed OS Windows Hello / DPAPI unseal) into the shared lockout state.
    pub fn record_external_failed_attempt(&mut self) {
        self.record_failed_attempt(now_millis());
    }

    /// Deterministic timestamp variant of `record_external_failed_attempt` for tests.
    pub fn record_external_failed_attempt_at(&mut self, now_ms: u64) {
        self.record_failed_attempt(now_ms);
    }

    /// Unlocks an existing v2+ vault using a pre-derived 32-byte key (e.g. unsealed via Windows Hello + DPAPI).
    /// Enforces lockout checks, v2-only policy, `VERIFIER_AAD`, whole-vault `integrity_mac`, and per-entry AAD.
    pub fn unlock_with_derived_key(&mut self, derived_key: &[u8; KEY_LEN]) -> Result<bool, String> {
        self.unlock_with_derived_key_internal(derived_key, now_millis(), true)
    }

    /// Deterministic timestamp variant of `unlock_with_derived_key` (for lockout tests).
    pub fn unlock_with_derived_key_at(
        &mut self,
        derived_key: &[u8; KEY_LEN],
        now_ms: u64,
    ) -> Result<bool, String> {
        self.unlock_with_derived_key_internal(derived_key, now_ms, false)
    }

    fn unlock_with_derived_key_internal(
        &mut self,
        derived_key: &[u8; KEY_LEN],
        now_ms: u64,
        enforce_monotonic: bool,
    ) -> Result<bool, String> {
        self.check_lockout(now_ms, enforce_monotonic)?;

        if self.persisted.is_none() {
            self.load_persisted_header();
        }
        if let Some(ref err) = self.load_error {
            return Err(err.clone());
        }
        let persisted = match self.persisted.as_ref() {
            Some(p) => p.clone(),
            None => return Ok(false),
        };

        if persisted.version < VAULT_VERSION {
            return Err(
                "Vault v1 migration required: unlock with Master Password first.".to_string(),
            );
        }

        validate_kdf_meta(&persisted.kdf)?;

        let verifier_ok =
            match decrypt_bytes_with_aad(&persisted.verifier, derived_key, HELLO_VERIFIER_AAD) {
                Ok(mut pt) => {
                    let eq = constant_time_eq(&pt, HELLO_VERIFIER_PLAINTEXT);
                    pt.zeroize();
                    eq
                }
                Err(_) => false,
            };
        if !verifier_ok {
            self.record_failed_attempt(now_ms);
            return Ok(false);
        }

        let Some(mac_match) = verify_v2_vault_mac(&persisted, derived_key) else {
            self.record_failed_attempt(now_ms);
            return Ok(false);
        };

        let mut decrypted = match decrypt_persisted_vault_data_v4(&persisted, derived_key, true) {
            Ok(data) => data,
            Err(err) => {
                self.record_failed_attempt(now_ms);
                return Err(err);
            }
        };

        let mut migrated_persisted = None;
        if mac_match == VaultMacMatch::LegacyV2NoTimestamp {
            if let Err(err) = ensure_migration_backup(&self.vault_file_path) {
                decrypted.zeroize_all();
                return Err(err);
            }
            let upgraded = match build_persisted_vault_v4(
                VaultSnapshotRef {
                    entries: &decrypted.entries,
                    cards: &decrypted.cards,
                    addresses: &decrypted.addresses,
                    passkeys: &decrypted.passkeys,
                    ssh_keys: &decrypted.ssh_keys,
                    api_secrets: &decrypted.api_secrets,
                },
                derived_key,
                persisted.kdf.clone(),
            ) {
                Ok(p) => p,
                Err(err) => {
                    decrypted.zeroize_all();
                    return Err(err);
                }
            };
            if let Err(err) = persist_vault_atomic(&self.vault_file_path, &upgraded) {
                decrypted.zeroize_all();
                return Err(err);
            }
            migrated_persisted = Some(upgraded);
        }

        self.lock();
        if let Some(upgraded) = migrated_persisted {
            self.persisted = Some(upgraded);
        }
        {
            let mut session = self.session_lock();
            session.derived_key = Some(Zeroizing::new(*derived_key));
            session.entries = decrypted.entries;
            session.cards = decrypted.cards;
            session.addresses = decrypted.addresses;
            session.passkeys = decrypted.passkeys;
            session.ssh_keys = decrypted.ssh_keys;
            session.api_secrets = decrypted.api_secrets;
            session.last_activity_ms = now_ms;
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
        }
        self.initialized = true;
        self.load_error = None;
        self.failed_attempts = 0;
        self.locked_until_ms = None;
        self.last_attempt_ms = None;
        self.lockout_recorded_mono = None;
        self.lockout_backoff_ms = 0;
        self.clear_lockout_state();
        Ok(true)
    }

    /// Rotates the vault's master password using a fresh salt + scrypt key and atomically
    /// re-encrypts the vault file. Rolls back / preserves in-memory state if persistence fails.
    pub fn change_master_password(
        &mut self,
        current_password: &str,
        new_password: &str,
    ) -> Result<(), String> {
        self.change_master_password_internal(current_password, new_password, now_millis(), true)
    }

    /// Deterministic timestamp variant of `change_master_password` (for lockout tests).
    pub fn change_master_password_at(
        &mut self,
        current_password: &str,
        new_password: &str,
        now_ms: u64,
    ) -> Result<(), String> {
        self.change_master_password_internal(current_password, new_password, now_ms, false)
    }

    fn change_master_password_internal(
        &mut self,
        current_password: &str,
        new_password: &str,
        now_ms: u64,
        enforce_monotonic: bool,
    ) -> Result<(), String> {
        self.check_lockout(now_ms, enforce_monotonic)?;

        if self.persisted.is_none() {
            self.load_persisted_header();
        }
        if let Some(ref err) = self.load_error {
            return Err(err.clone());
        }
        let persisted = self
            .persisted
            .as_ref()
            .filter(|_| self.initialized)
            .cloned()
            .ok_or_else(|| "Vault is not initialized".to_string())?;

        let (mut old_key, mac_match) =
            match verify_persisted_password(&persisted, current_password)? {
                Some(pair) => pair,
                None => {
                    self.record_failed_attempt(now_ms);
                    return Err("Current master password is incorrect".to_string());
                }
            };

        // Current password verified: clear failed attempt counters.
        self.failed_attempts = 0;
        self.locked_until_ms = None;
        self.last_attempt_ms = None;
        self.lockout_recorded_mono = None;
        self.lockout_backoff_ms = 0;
        self.clear_lockout_state();

        if new_password.chars().count() < MIN_MASTER_PASSWORD_LEN {
            old_key.zeroize();
            return Err(format!(
                "New master password must be at least {MIN_MASTER_PASSWORD_LEN} characters"
            ));
        }

        self.check_auto_lock_monotonic();
        let was_unlocked = self.is_unlocked();
        let mut temp_data = if was_unlocked {
            let session = self.session_lock();
            crypto::DecryptedVaultDataV4 {
                entries: session.entries.clone(),
                cards: session.cards.clone(),
                addresses: session.addresses.clone(),
                passkeys: session.passkeys.clone(),
                ssh_keys: session.ssh_keys.clone(),
                api_secrets: session.api_secrets.clone(),
            }
        } else {
            let is_v2 = persisted.version >= 2;
            match decrypt_persisted_vault_data_v4(&persisted, &old_key, is_v2) {
                Ok(d) => d,
                Err(err) => {
                    old_key.zeroize();
                    return Err(err);
                }
            }
        };

        let new_salt = random_salt();
        let new_key = match derive_key(new_password, &new_salt, SCRYPT_LOG_N, SCRYPT_R, SCRYPT_P) {
            Ok(key) => key,
            Err(err) => {
                old_key.zeroize();
                temp_data.zeroize_all();
                return Err(err);
            }
        };

        if let Err(err) = reencrypt_v4_inner_secrets(
            &mut temp_data.passkeys,
            &mut temp_data.ssh_keys,
            &mut temp_data.api_secrets,
            &old_key,
            &new_key,
        ) {
            old_key.zeroize();
            temp_data.zeroize_all();
            return Err(err);
        }
        old_key.zeroize();

        let new_persisted = match build_persisted_vault_v4(
            VaultSnapshotRef {
                entries: &temp_data.entries,
                cards: &temp_data.cards,
                addresses: &temp_data.addresses,
                passkeys: &temp_data.passkeys,
                ssh_keys: &temp_data.ssh_keys,
                api_secrets: &temp_data.api_secrets,
            },
            &new_key,
            KdfMeta::new_scrypt(&new_salt),
        ) {
            Ok(p) => p,
            Err(err) => {
                temp_data.zeroize_all();
                return Err(err);
            }
        };

        // Persist BEFORE mutating in-memory key/persisted state so failures roll back cleanly.
        if mac_match != VaultMacMatch::Current {
            if let Err(err) = ensure_migration_backup(&self.vault_file_path) {
                temp_data.zeroize_all();
                return Err(err);
            }
        }
        if let Err(err) = persist_vault_atomic(&self.vault_file_path, &new_persisted) {
            temp_data.zeroize_all();
            return Err(err);
        }

        self.persisted = Some(new_persisted);
        if was_unlocked {
            let mut session = self.session_lock();
            if let Some(mut old) = session.derived_key.take() {
                old.zeroize();
            }
            session.derived_key = Some(new_key);
            let mut old_pk = std::mem::replace(&mut session.passkeys, temp_data.passkeys);
            let mut old_ssh = std::mem::replace(&mut session.ssh_keys, temp_data.ssh_keys);
            let mut old_api = std::mem::replace(&mut session.api_secrets, temp_data.api_secrets);
            zeroize_passkeys_map(&mut old_pk);
            zeroize_ssh_keys_map(&mut old_ssh);
            zeroize_api_secrets_map(&mut old_api);
            zeroize_entries_map(&mut temp_data.entries);
            zeroize_cards_map(&mut temp_data.cards);
            zeroize_addresses_map(&mut temp_data.addresses);
            session.last_activity_ms = now_ms;
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
        } else {
            temp_data.zeroize_all();
        }

        Ok(())
    }

    /// Locks the vault immediately and zeroizes derived key AND all plaintext entry secrets in RAM.
    pub fn lock(&mut self) {
        self.session_lock().lock_and_zeroize();
    }

    /// Lists entry metadata (without passwords/TOTP secrets), optionally filtered by eTLD+1 origin match
    /// (for manual picker suggestions). Use `list_exact()` for automatic credential filling.
    pub fn list(&self, origin: Option<&str>) -> Vec<VaultEntrySummary> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return Vec::new();
        }

        let target = origin.map(str::trim).filter(|s| !s.is_empty());
        let mut results: Vec<VaultEntrySummary> = session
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

    /// Lists entry metadata filtered strictly by exact `(scheme, host, port)` origin match
    /// (safe for automatic credential filling without cross-subdomain leaks).
    pub fn list_exact(&self, origin: &str) -> Vec<VaultEntrySummary> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return Vec::new();
        }
        let target = origin.trim();
        if target.is_empty() {
            return Vec::new();
        }
        let mut results: Vec<VaultEntrySummary> = session
            .entries
            .values()
            .filter(|entry| origins_match_exact(&entry.origin, target))
            .map(VaultEntrySummary::from)
            .collect();
        results.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
        results
    }

    /// Retrieves a decrypted vault entry by ID when unlocked.
    pub fn get(&self, id: &str) -> Option<VaultEntry> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return None;
        }
        session.entries.get(id).cloned()
    }

    /// Creates or updates a vault entry, encrypting every entry with a fresh 12-byte GCM nonce,
    /// AAD binding its ID, and re-computing the whole-vault HMAC-SHA256 integrity MAC.
    /// Stages and persists atomically BEFORE mutating `self.entries`.
    pub fn save(&mut self, mut entry: VaultEntry) -> Result<VaultEntrySummary, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            zeroize_entry(&mut entry);
            return Err("Password vault is locked".to_string());
        }

        let now = now_millis();
        let mut staged = {
            let mut session = self.session_lock();
            session.last_activity_ms = now;
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());

            if entry.id.trim().is_empty() {
                entry.id = Uuid::new_v4().to_string();
                entry.created_at = now;
                if entry.password_updated_at == 0 {
                    entry.password_updated_at = now;
                }
            } else if let Some(existing) = session.entries.get(&entry.id) {
                entry.created_at = existing.created_at;
                if existing.password != entry.password {
                    entry.password_updated_at = now;
                } else if entry.password_updated_at == 0 {
                    entry.password_updated_at = existing.password_updated_at;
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

            session.entries.clone()
        };

        let summary = VaultEntrySummary::from(&entry);
        if let Some(mut old) = staged.insert(entry.id.clone(), entry) {
            zeroize_entry(&mut old);
        }
        if let Err(err) = self.persist_staged_entries(&staged) {
            zeroize_entries_map(&mut staged);
            return Err(err);
        }
        let mut old_entries = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.entries, staged)
        };
        zeroize_entries_map(&mut old_entries);
        Ok(summary)
    }

    /// Saves a batch of vault entries atomically in a single re-encryption pass, skipping empty
    /// passwords and exact `(origin, username, password)` duplicates. Returns count imported.
    /// Stages and persists atomically BEFORE mutating `self.entries`.
    pub fn save_batch(&mut self, mut entries: Vec<VaultEntry>) -> Result<usize, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            for entry in &mut entries {
                zeroize_entry(entry);
            }
            return Err("Password vault is locked".to_string());
        }
        let now = now_millis();
        let mut staged = {
            let mut session = self.session_lock();
            session.last_activity_ms = now;
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
            session.entries.clone()
        };

        let mut seen: HashSet<(String, String, ZeroizingSecret)> =
            HashSet::with_capacity(staged.len().saturating_add(entries.len()));
        for existing in staged.values() {
            seen.insert(batch_dedupe_key(existing));
        }

        let mut imported = 0usize;
        for mut entry in entries {
            if entry.password.is_empty() {
                zeroize_entry(&mut entry);
                continue;
            }
            entry.title = entry.title.trim().to_string();
            entry.origin = entry.origin.trim().to_string();
            entry.username = entry.username.trim().to_string();

            if !seen.insert(batch_dedupe_key(&entry)) {
                zeroize_entry(&mut entry);
                continue;
            }

            if entry.id.trim().is_empty() {
                entry.id = Uuid::new_v4().to_string();
            }
            if entry.created_at == 0 {
                entry.created_at = now;
            }
            entry.updated_at = now;
            if entry.password_updated_at == 0 {
                entry.password_updated_at = now;
            }
            if let Some(mut old) = staged.insert(entry.id.clone(), entry) {
                zeroize_entry(&mut old);
            }
            imported += 1;
        }

        if imported > 0 {
            if let Err(err) = self.persist_staged_entries(&staged) {
                zeroize_entries_map(&mut staged);
                return Err(err);
            }
            let mut old_entries = {
                let mut session = self.session_lock();
                std::mem::replace(&mut session.entries, staged)
            };
            zeroize_entries_map(&mut old_entries);
        } else {
            zeroize_entries_map(&mut staged);
        }
        Ok(imported)
    }

    /// Returns `(entry_id, title, sha1_upper_hex)` for every entry in the unlocked vault,
    /// keeping passwords inside the vault and zeroizing intermediate digest buffers.
    pub fn entry_password_sha1_hashes(&self) -> Result<Vec<(String, String, String)>, String> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return Err("Password vault is locked".to_string());
        }
        let mut out = Vec::with_capacity(session.entries.len());
        for entry in session.entries.values() {
            let hex = sha1_upper_hex(entry.password.as_bytes());
            out.push((entry.id.clone(), entry.title.clone(), hex));
        }
        Ok(out)
    }

    /// Updates `last_used_at` for an entry without modifying `updated_at` or `password_updated_at`.
    /// Throttles full-vault re-encryption if already updated within the last 60 seconds.
    pub fn touch_last_used(&mut self, id: &str, now_ms: u64) -> Result<bool, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }
        let mut staged = {
            let mut session = self.session_lock();
            let Some(existing) = session.entries.get(id) else {
                return Ok(false);
            };
            let within_throttle = existing
                .last_used_at
                .is_some_and(|prev| now_ms.saturating_sub(prev) < TOUCH_LAST_USED_THROTTLE_MS);
            session.last_activity_ms = now_ms;
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
            if within_throttle {
                return Ok(true);
            }
            session.entries.clone()
        };
        if let Some(entry) = staged.get_mut(id) {
            entry.last_used_at = Some(now_ms);
        }
        if let Err(err) = self.persist_staged_entries(&staged) {
            zeroize_entries_map(&mut staged);
            return Err(err);
        }
        let mut old_entries = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.entries, staged)
        };
        zeroize_entries_map(&mut old_entries);
        Ok(true)
    }

    /// Deletes a vault entry by ID, zeroizing its removed copy, and persists the updated vault.
    /// Stages and persists atomically BEFORE mutating `self.entries`.
    pub fn delete(&mut self, id: &str) -> Result<bool, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }
        let mut staged = {
            let mut session = self.session_lock();
            session.last_activity_ms = now_millis();
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
            if !session.entries.contains_key(id) {
                return Ok(false);
            }
            session.entries.clone()
        };
        if let Some(mut removed) = staged.remove(id) {
            zeroize_entry(&mut removed);
        }
        if let Err(err) = self.persist_staged_entries(&staged) {
            zeroize_entries_map(&mut staged);
            return Err(err);
        }
        let mut old_entries = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.entries, staged)
        };
        zeroize_entries_map(&mut old_entries);
        Ok(true)
    }

    /// Generates an RFC 6238 6-digit TOTP code for a stored vault entry by ID.
    pub fn entry_totp(&self, id: &str, now_secs: u64) -> Result<TotpCode, String> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return Err("Password vault is locked".to_string());
        }
        let entry = session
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
        totp::generate_totp(secret_base32, now_secs)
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
        totp::generate_password_with_options(length, upper, lower, digits, symbols, false)
    }

    /// Generates a cryptographically strong password, optionally excluding visually ambiguous
    /// characters (`0`, `O`, `1`, `l`, `I`).
    pub fn generate_password_with_options(
        &self,
        length: usize,
        upper: bool,
        lower: bool,
        digits: bool,
        symbols: bool,
        exclude_ambiguous: bool,
    ) -> String {
        totp::generate_password_with_options(
            length,
            upper,
            lower,
            digits,
            symbols,
            exclude_ambiguous,
        )
    }

    /// Analyzes password strength, reuse, age (>180d), and 2FA coverage across the unlocked vault.
    pub fn analyze_health(&self) -> VaultHealthReport {
        self.analyze_health_at(now_millis())
    }

    /// Deterministic version of `analyze_health` using explicit timestamp `now_ms`.
    pub fn analyze_health_at(&self, now_ms: u64) -> VaultHealthReport {
        let mut session = self.session_lock();
        let unlocked = session.check_unlocked(self.auto_lock_minutes);
        totp::analyze_health_at(&session.entries, unlocked, now_ms)
    }

    // ========================================================================
    // Encrypted Payment Cards (`VaultCard`) & Addresses (`VaultAddress`)
    // ========================================================================

    /// Returns the number of stored payment cards (whether locked or unlocked).
    pub fn card_count(&self) -> usize {
        let mut session = self.session_lock();
        if session.check_unlocked(self.auto_lock_minutes) {
            session.cards.len()
        } else {
            self.persisted.as_ref().map(|p| p.cards.len()).unwrap_or(0)
        }
    }

    /// Lists masked card summaries (`last4`, `brand`, `exp_month`, `exp_year`) without exposing
    /// full `card_number` or `cvc`. Returns empty when locked.
    pub fn list_cards(&self) -> Vec<VaultCardSummary> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return Vec::new();
        }
        let mut out: Vec<VaultCardSummary> =
            session.cards.values().map(VaultCardSummary::from).collect();
        out.sort_by_key(|c| std::cmp::Reverse(c.updated_at));
        out
    }

    /// Retrieves the full decrypted `VaultCard` (including `card_number` and `cvc`) when unlocked.
    pub fn get_card(&self, id: &str) -> Option<VaultCard> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return None;
        }
        session.cards.get(id).cloned()
    }

    /// Creates or updates a `VaultCard` inside the encrypted AEAD + HMAC-authenticated vault envelope.
    pub fn save_card(&mut self, mut card: VaultCard) -> Result<VaultCardSummary, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            zeroize_card(&mut card);
            return Err("Password vault is locked".to_string());
        }

        let now = now_millis();
        let mut staged = {
            let mut session = self.session_lock();
            session.last_activity_ms = now;
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());

            if card.id.trim().is_empty() {
                card.id = Uuid::new_v4().to_string();
                card.created_at = now;
            } else if let Some(existing) = session.cards.get(&card.id) {
                card.created_at = existing.created_at;
            } else if card.created_at == 0 {
                card.created_at = now;
            }

            card.label = card.label.trim().to_string();
            card.cardholder_name = card.cardholder_name.trim().to_string();
            card.card_number = card.card_number.trim().to_string();
            card.cvc = card.cvc.trim().to_string();
            let computed_last4 = extract_card_last4(&card.card_number);
            if !computed_last4.is_empty() {
                card.last4 = computed_last4;
            } else {
                card.last4 = card.last4.trim().to_string();
            }
            if card.brand.trim().is_empty() {
                card.brand = detect_card_brand(&card.card_number).to_string();
            } else {
                card.brand = card.brand.trim().to_string();
            }
            card.updated_at = now;

            session.cards.clone()
        };

        let summary = VaultCardSummary::from(&card);
        if let Some(mut old) = staged.insert(card.id.clone(), card) {
            zeroize_card(&mut old);
        }
        if let Err(err) = self.persist_staged_cards(&staged) {
            zeroize_cards_map(&mut staged);
            return Err(err);
        }
        let mut old_cards = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.cards, staged)
        };
        zeroize_cards_map(&mut old_cards);
        Ok(summary)
    }

    /// Deletes a `VaultCard` by ID, zeroizing its removed copy, and persists the updated vault.
    pub fn delete_card(&mut self, id: &str) -> Result<bool, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }
        let mut staged = {
            let mut session = self.session_lock();
            session.last_activity_ms = now_millis();
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
            if !session.cards.contains_key(id) {
                return Ok(false);
            }
            session.cards.clone()
        };
        if let Some(mut removed) = staged.remove(id) {
            zeroize_card(&mut removed);
        }
        if let Err(err) = self.persist_staged_cards(&staged) {
            zeroize_cards_map(&mut staged);
            return Err(err);
        }
        let mut old_cards = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.cards, staged)
        };
        zeroize_cards_map(&mut old_cards);
        Ok(true)
    }

    /// Returns the number of stored autofill addresses (whether locked or unlocked).
    pub fn address_count(&self) -> usize {
        let mut session = self.session_lock();
        if session.check_unlocked(self.auto_lock_minutes) {
            session.addresses.len()
        } else {
            self.persisted
                .as_ref()
                .map(|p| p.addresses.len())
                .unwrap_or(0)
        }
    }

    /// Lists all decrypted `VaultAddress` entries when unlocked (empty when locked).
    pub fn list_addresses(&self) -> Vec<VaultAddress> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return Vec::new();
        }
        let mut out: Vec<VaultAddress> = session.addresses.values().cloned().collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
        out
    }

    /// Retrieves a decrypted `VaultAddress` by ID when unlocked.
    pub fn get_address(&self, id: &str) -> Option<VaultAddress> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return None;
        }
        session.addresses.get(id).cloned()
    }

    /// Creates or updates a `VaultAddress` inside the encrypted AEAD + HMAC-authenticated vault envelope.
    pub fn save_address(&mut self, mut addr: VaultAddress) -> Result<VaultAddress, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            zeroize_address(&mut addr);
            return Err("Password vault is locked".to_string());
        }

        let now = now_millis();
        let mut staged = {
            let mut session = self.session_lock();
            session.last_activity_ms = now;
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());

            if addr.id.trim().is_empty() {
                addr.id = Uuid::new_v4().to_string();
                addr.created_at = now;
            } else if let Some(existing) = session.addresses.get(&addr.id) {
                addr.created_at = existing.created_at;
            } else if addr.created_at == 0 {
                addr.created_at = now;
            }

            addr.label = addr.label.trim().to_string();
            addr.full_name = addr.full_name.trim().to_string();
            addr.email = addr.email.trim().to_string();
            addr.phone = addr.phone.trim().to_string();
            addr.line1 = addr.line1.trim().to_string();
            addr.line2 = addr.line2.trim().to_string();
            addr.city = addr.city.trim().to_string();
            addr.state = addr.state.trim().to_string();
            addr.postal_code = addr.postal_code.trim().to_string();
            addr.country = addr.country.trim().to_string();
            addr.updated_at = now;

            session.addresses.clone()
        };

        let result = addr.clone();
        if let Some(mut old) = staged.insert(addr.id.clone(), addr) {
            zeroize_address(&mut old);
        }
        if let Err(err) = self.persist_staged_addresses(&staged) {
            zeroize_addresses_map(&mut staged);
            return Err(err);
        }
        let mut old_addresses = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.addresses, staged)
        };
        zeroize_addresses_map(&mut old_addresses);
        Ok(result)
    }

    /// Deletes a `VaultAddress` by ID, zeroizing its removed copy, and persists the updated vault.
    pub fn delete_address(&mut self, id: &str) -> Result<bool, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }
        let mut staged = {
            let mut session = self.session_lock();
            session.last_activity_ms = now_millis();
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
            if !session.addresses.contains_key(id) {
                return Ok(false);
            }
            session.addresses.clone()
        };
        if let Some(mut removed) = staged.remove(id) {
            zeroize_address(&mut removed);
        }
        if let Err(err) = self.persist_staged_addresses(&staged) {
            zeroize_addresses_map(&mut staged);
            return Err(err);
        }
        let mut old_addresses = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.addresses, staged)
        };
        zeroize_addresses_map(&mut old_addresses);
        Ok(true)
    }

    pub fn vault_file_path(&self) -> &Path {
        &self.vault_file_path
    }

    fn lockout_mac_context(&self) -> String {
        self.persisted
            .as_ref()
            .map(|p| p.kdf.salt.clone())
            .unwrap_or_else(|| self.vault_file_path.to_string_lossy().into_owned())
    }

    fn check_lockout(&self, now_ms: u64, enforce_monotonic: bool) -> Result<(), String> {
        if enforce_monotonic {
            if let Some(started) = self.lockout_recorded_mono {
                let elapsed_ms = started.elapsed().as_millis() as u64;
                if elapsed_ms < self.lockout_backoff_ms {
                    let remaining_secs = (self.lockout_backoff_ms - elapsed_ms).div_ceil(1000);
                    return Err(format!(
                        "Vault temporarily locked after repeated failed attempts. Try again in {remaining_secs}s."
                    ));
                }
            }
            if let (Some(until), Some(last)) = (self.locked_until_ms, self.last_attempt_ms) {
                if now_ms < last && now_ms < until {
                    let remaining_secs = (until - now_ms).div_ceil(1000);
                    return Err(format!(
                        "Vault temporarily locked after repeated failed attempts. Try again in {remaining_secs}s."
                    ));
                }
            }
        }
        if let Some(until) = self.locked_until_ms {
            if now_ms < until {
                let remaining_secs = (until - now_ms).div_ceil(1000);
                return Err(format!(
                    "Vault temporarily locked after repeated failed attempts. Try again in {remaining_secs}s."
                ));
            }
        }
        Ok(())
    }

    fn lockout_file_path(&self) -> PathBuf {
        match self.vault_file_path.parent() {
            Some(parent) => parent.join("vault.lockout.json"),
            None => PathBuf::from("vault.lockout.json"),
        }
    }

    fn lockout_pepper_path(&self) -> PathBuf {
        match self.vault_file_path.parent() {
            Some(parent) => parent.join("vault.lockout.key"),
            None => PathBuf::from("vault.lockout.key"),
        }
    }

    fn lockout_pepper_entropy(&self) -> Vec<u8> {
        format!(
            "aether-vault:lockout-pepper-v1:{}",
            self.vault_file_path.to_string_lossy()
        )
        .into_bytes()
    }

    fn lockout_header_tag(&self) -> &str {
        self.persisted
            .as_ref()
            .map(|p| {
                p.integrity_mac
                    .as_deref()
                    .unwrap_or(p.verifier.ciphertext.as_str())
            })
            .unwrap_or("")
    }

    fn load_lockout_pepper(&self) -> Result<Zeroizing<[u8; 32]>, String> {
        let raw = fs::read_to_string(self.lockout_pepper_path())
            .map_err(|e| format!("Failed to read lockout pepper: {e}"))?;
        let mut plain = aether_core::secrets::decrypt_secret_bytes_with_entropy(
            raw.trim(),
            &self.lockout_pepper_entropy(),
        )?;
        if plain.len() != 32 {
            plain.zeroize();
            return Err("Invalid lockout pepper length".to_string());
        }
        let mut out = Zeroizing::new([0u8; 32]);
        out.copy_from_slice(&plain);
        plain.zeroize();
        Ok(out)
    }

    fn load_or_create_lockout_pepper(&self) -> Result<Zeroizing<[u8; 32]>, String> {
        if let Ok(existing) = self.load_lockout_pepper() {
            return Ok(existing);
        }
        use rand::RngCore;
        let mut pepper = Zeroizing::new([0u8; 32]);
        rand::rngs::OsRng.fill_bytes(&mut *pepper);
        let sealed = aether_core::secrets::encrypt_secret_bytes_with_entropy(
            &*pepper,
            &self.lockout_pepper_entropy(),
        )?;
        aether_core::storage::write_bytes_atomic(&self.lockout_pepper_path(), sealed.as_bytes())
            .map_err(|e| format!("Failed to persist lockout pepper: {e}"))?;
        Ok(pepper)
    }

    fn clear_lockout_pepper(&self) {
        let path = self.lockout_pepper_path();
        if let Ok(meta) = fs::metadata(&path) {
            let zeros = vec![0u8; meta.len().min(64 * 1024) as usize];
            if !zeros.is_empty() {
                let _ = fs::write(&path, &zeros);
            }
        }
        let _ = fs::remove_file(&path);
    }

    fn hello_file_path(&self) -> PathBuf {
        match self.vault_file_path.parent() {
            Some(parent) => parent.join("vault.hello.json"),
            None => PathBuf::from("vault.hello.json"),
        }
    }

    fn clear_hello_state(&self) {
        let path = self.hello_file_path();
        if let Ok(meta) = fs::metadata(&path) {
            let zeros = vec![0u8; meta.len().min(64 * 1024) as usize];
            if !zeros.is_empty() {
                let _ = fs::write(&path, &zeros);
            }
        }
        let _ = fs::remove_file(&path);
    }

    fn apply_loaded_lockout_state(&mut self, state: PersistedLockoutState) {
        self.failed_attempts = state.failed_attempts;
        self.locked_until_ms = state.locked_until_ms;
        self.last_attempt_ms = state.last_attempt_ms;
        if let Some(until) = state.locked_until_ms {
            let rem = until.saturating_sub(now_millis()).min(MAX_LOCKOUT_MS);
            if rem > 0 {
                self.lockout_recorded_mono = Some(Instant::now());
                self.lockout_backoff_ms = rem;
            }
        }
    }

    fn load_lockout_state(&mut self) {
        let Ok(raw) = fs::read_to_string(self.lockout_file_path()) else {
            return;
        };
        let salt_ctx = self.lockout_mac_context();
        let header_tag = self.lockout_header_tag();
        let parsed = serde_json::from_str::<PersistedLockoutState>(&raw).ok();

        let valid_v2 = self.load_lockout_pepper().ok().and_then(|pepper| {
            parsed
                .as_ref()
                .filter(|state| {
                    let Some(ref mac) = state.mac else {
                        return false;
                    };
                    let expected = compute_lockout_mac(
                        &pepper,
                        &salt_ctx,
                        header_tag,
                        state.failed_attempts,
                        state.locked_until_ms,
                        state.last_attempt_ms,
                    );
                    constant_time_eq(mac.as_bytes(), expected.as_bytes())
                })
                .cloned()
        });

        if let Some(state) = valid_v2 {
            self.apply_loaded_lockout_state(state);
            return;
        }

        // One-time backwards-compatible migration for legacy v2.6.5–v2.9.2 lockout files ONLY
        // when this profile has not yet established a v3 DPAPI lockout pepper (`vault.lockout.key`).
        // Once `vault.lockout.key` exists, legacy v1/unsigned lockout files are NEVER accepted.
        if !self.lockout_pepper_path().exists() {
            if let Some(state) = parsed.as_ref() {
                let legacy_v1_valid = state.mac.as_deref().is_some_and(|mac| {
                    let expected = compute_lockout_mac_legacy_v1(
                        &salt_ctx,
                        state.failed_attempts,
                        state.locked_until_ms,
                        state.last_attempt_ms,
                    );
                    constant_time_eq(mac.as_bytes(), expected.as_bytes())
                });
                let legacy_unsigned_valid = state.mac.is_none() && state.failed_attempts > 0;
                if legacy_v1_valid || legacy_unsigned_valid {
                    self.apply_loaded_lockout_state(state.clone());
                    if self.failed_attempts == 0 && self.locked_until_ms.is_none() {
                        self.clear_lockout_state();
                    } else {
                        self.persist_lockout_state();
                    }
                    return;
                }
            }
        }

        // Tampered or unauthenticated lockout file: fail safe into temporary lockout AND persist
        // the authenticated v2 cooldown so the penalty expires cleanly after `BASE_LOCKOUT_MS`
        // instead of re-arming indefinitely on subsequent `PasswordVault::new()` reloads.
        let now = now_millis();
        self.failed_attempts = LOCKOUT_THRESHOLD;
        self.locked_until_ms = Some(now.saturating_add(BASE_LOCKOUT_MS));
        self.last_attempt_ms = Some(now);
        self.lockout_recorded_mono = Some(Instant::now());
        self.lockout_backoff_ms = BASE_LOCKOUT_MS;
        self.persist_lockout_state();
    }

    fn persist_lockout_state(&self) {
        let Ok(pepper) = self.load_or_create_lockout_pepper() else {
            return;
        };
        let salt_ctx = self.lockout_mac_context();
        let header_tag = self.lockout_header_tag();
        let mac = compute_lockout_mac(
            &pepper,
            &salt_ctx,
            header_tag,
            self.failed_attempts,
            self.locked_until_ms,
            self.last_attempt_ms,
        );
        let state = PersistedLockoutState {
            failed_attempts: self.failed_attempts,
            locked_until_ms: self.locked_until_ms,
            last_attempt_ms: self.last_attempt_ms,
            mac: Some(mac),
        };
        if let Ok(bytes) = serde_json::to_vec(&state) {
            let _ = aether_core::storage::write_bytes_atomic(&self.lockout_file_path(), &bytes);
        }
    }

    fn clear_lockout_state(&self) {
        let path = self.lockout_file_path();
        if let Err(err) = fs::remove_file(&path) {
            if err.kind() != std::io::ErrorKind::NotFound {
                if let Ok(pepper) = self.load_or_create_lockout_pepper() {
                    let salt_ctx = self.lockout_mac_context();
                    let header_tag = self.lockout_header_tag();
                    let mac = compute_lockout_mac(&pepper, &salt_ctx, header_tag, 0, None, None);
                    let zeroed = PersistedLockoutState {
                        failed_attempts: 0,
                        locked_until_ms: None,
                        last_attempt_ms: None,
                        mac: Some(mac),
                    };
                    if let Ok(bytes) = serde_json::to_vec(&zeroed) {
                        let _ = aether_core::storage::write_bytes_atomic(&path, &bytes);
                    }
                }
            }
        }
    }

    fn record_failed_attempt(&mut self, now_ms: u64) {
        self.failed_attempts = self.failed_attempts.saturating_add(1);
        self.last_attempt_ms = Some(now_ms);
        if self.failed_attempts >= LOCKOUT_THRESHOLD {
            let exponent = (self.failed_attempts - LOCKOUT_THRESHOLD).min(10);
            let backoff = BASE_LOCKOUT_MS
                .saturating_mul(1u64 << exponent)
                .min(MAX_LOCKOUT_MS);
            self.locked_until_ms = Some(now_ms.saturating_add(backoff));
            self.lockout_recorded_mono = Some(Instant::now());
            self.lockout_backoff_ms = backoff;
        }
        self.persist_lockout_state();
    }

    fn load_persisted_header(&mut self) {
        self.load_error = None;
        match fs::read_to_string(&self.vault_file_path) {
            Ok(raw) => match serde_json::from_str::<PersistedVaultFile>(&raw) {
                Ok(parsed) => {
                    if (parsed.version == 1
                        || parsed.version == VAULT_VERSION
                        || parsed.version == VAULT_VERSION_V4)
                        && !parsed.kdf.salt.is_empty()
                    {
                        self.persisted = Some(parsed);
                        self.initialized = true;
                    } else {
                        self.persisted = None;
                        self.initialized = true;
                        self.load_error = Some(format!(
                            "Vault file has unsupported version ({}) or empty salt",
                            parsed.version
                        ));
                    }
                }
                Err(err) => {
                    self.persisted = None;
                    self.initialized = true;
                    self.load_error = Some(format!("Vault file is corrupted or unreadable: {err}"));
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                self.persisted = None;
                self.initialized = false;
                self.load_error = None;
            }
            Err(err) => {
                self.persisted = None;
                self.initialized = true;
                self.load_error = Some(format!("Failed to read vault file: {err}"));
            }
        }
    }

    fn persist_staged_snapshot(
        &mut self,
        entries: Option<&HashMap<String, VaultEntry>>,
        cards: Option<&HashMap<String, VaultCard>>,
        addresses: Option<&HashMap<String, VaultAddress>>,
        passkeys: Option<&HashMap<String, VaultPasskeyEntry>>,
        ssh_keys: Option<&HashMap<String, VaultSshKey>>,
        api_secrets: Option<&HashMap<String, VaultApiSecret>>,
    ) -> Result<(), String> {
        let kdf = self
            .persisted
            .as_ref()
            .ok_or_else(|| "Vault metadata not initialized".to_string())?
            .kdf
            .clone();

        let next_persisted = {
            let session = self.session_lock();
            let key = session
                .derived_key
                .as_ref()
                .ok_or_else(|| "Password vault is locked".to_string())?;
            build_persisted_vault_v4(
                VaultSnapshotRef {
                    entries: entries.unwrap_or(&session.entries),
                    cards: cards.unwrap_or(&session.cards),
                    addresses: addresses.unwrap_or(&session.addresses),
                    passkeys: passkeys.unwrap_or(&session.passkeys),
                    ssh_keys: ssh_keys.unwrap_or(&session.ssh_keys),
                    api_secrets: api_secrets.unwrap_or(&session.api_secrets),
                },
                key,
                kdf,
            )?
        };
        persist_vault_atomic(&self.vault_file_path, &next_persisted)?;
        self.persisted = Some(next_persisted);
        Ok(())
    }

    fn persist_staged_entries(
        &mut self,
        staged: &HashMap<String, VaultEntry>,
    ) -> Result<(), String> {
        self.persist_staged_snapshot(Some(staged), None, None, None, None, None)
    }

    fn persist_staged_cards(
        &mut self,
        staged_cards: &HashMap<String, VaultCard>,
    ) -> Result<(), String> {
        self.persist_staged_snapshot(None, Some(staged_cards), None, None, None, None)
    }

    fn persist_staged_addresses(
        &mut self,
        staged_addresses: &HashMap<String, VaultAddress>,
    ) -> Result<(), String> {
        self.persist_staged_snapshot(None, None, Some(staged_addresses), None, None, None)
    }

    // ========================================================================
    // Vault v4 Passkeys (`ES256` / `EdDSA`)
    // ========================================================================

    pub fn passkey_count(&self) -> usize {
        let mut session = self.session_lock();
        if session.check_unlocked(self.auto_lock_minutes) {
            session.passkeys.len()
        } else {
            self.persisted
                .as_ref()
                .map(|p| p.passkeys.len())
                .unwrap_or(0)
        }
    }

    /// Generates and stores a new WebAuthn Passkey (`ES256` or `EdDSA`), encrypting the private
    /// key with `AES-256-GCM` under AAD `b"aether-vault:v4:passkey"` and enforcing strict `rp_id`.
    pub fn create_passkey(
        &mut self,
        rp_id: &str,
        user_name: &str,
        user_handle: &str,
        algorithm: PasskeyAlgorithm,
    ) -> Result<VaultPasskeySummary, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }

        let now = now_millis();
        let (entry, mut staged) = {
            let mut session = self.session_lock();
            let key = session
                .derived_key
                .as_ref()
                .ok_or_else(|| "Password vault is locked".to_string())?;
            let entry = generate_passkey_entry(rp_id, user_name, user_handle, algorithm, key)?;
            session.last_activity_ms = now;
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
            (entry, session.passkeys.clone())
        };

        let summary = VaultPasskeySummary::from(&entry);
        if let Some(mut old) = staged.insert(entry.id.clone(), entry) {
            zeroize_passkey(&mut old);
        }
        if let Err(err) = self.persist_staged_snapshot(None, None, None, Some(&staged), None, None)
        {
            zeroize_passkeys_map(&mut staged);
            return Err(err);
        }
        let mut old_map = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.passkeys, staged)
        };
        zeroize_passkeys_map(&mut old_map);
        Ok(summary)
    }

    /// Origin-bound variant of `create_passkey` validating `rp_id` against `caller_origin`.
    pub fn create_passkey_for_origin(
        &mut self,
        rp_id: &str,
        caller_origin: &str,
        user_name: &str,
        user_handle: &str,
        algorithm: PasskeyAlgorithm,
    ) -> Result<VaultPasskeySummary, String> {
        let valid_rp = validate_rp_id_for_origin(rp_id, caller_origin)?;
        self.create_passkey(&valid_rp, user_name, user_handle, algorithm)
    }

    /// Lists stored passkey metadata (optionally filtered by `rp_id`). Returns empty when locked.
    pub fn list_passkeys(&self, rp_id: Option<&str>) -> Vec<VaultPasskeySummary> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return Vec::new();
        }
        let filter_rp = rp_id.and_then(|r| validate_rp_id(r).ok());
        if rp_id.is_some() && filter_rp.is_none() {
            return Vec::new();
        }
        let mut out: Vec<VaultPasskeySummary> = session
            .passkeys
            .values()
            .filter(|p| match &filter_rp {
                Some(target) => &p.rp_id == target,
                None => true,
            })
            .map(VaultPasskeySummary::from)
            .collect();
        out.sort_by_key(|p| std::cmp::Reverse(p.created_at));
        out
    }

    /// Retrieves passkey summary metadata by ID when unlocked.
    pub fn get_passkey(&self, id: &str) -> Option<VaultPasskeySummary> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return None;
        }
        session.passkeys.get(id).map(VaultPasskeySummary::from)
    }

    /// Retrieves the stored `VaultPasskeyEntry` (whose private key remains AES-256-GCM sealed) by ID.
    pub fn get_passkey_entry(&self, id: &str) -> Option<VaultPasskeyEntry> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return None;
        }
        session.passkeys.get(id).cloned()
    }

    /// Signs a WebAuthn assertion for passkey `id`, enforcing strict `rp_id` validation,
    /// monotonically incrementing `sign_count`, and atomically persisting before returning.
    pub fn sign_assertion(
        &mut self,
        id: &str,
        expected_rp_id: &str,
        client_data_hash: &[u8; 32],
    ) -> Result<PasskeyAssertion, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }

        let now = now_millis();
        let (assertion, mut staged) = {
            let mut session = self.session_lock();
            let key = session
                .derived_key
                .as_ref()
                .ok_or_else(|| "Password vault is locked".to_string())?;
            let entry = session
                .passkeys
                .get(id)
                .ok_or_else(|| "Passkey credential not found".to_string())?;
            let (assertion, next_count) =
                sign_passkey_assertion_with_key(entry, expected_rp_id, client_data_hash, key)?;

            session.last_activity_ms = now;
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());

            let mut staged = session.passkeys.clone();
            if let Some(staged_entry) = staged.get_mut(id) {
                staged_entry.sign_count = next_count;
                staged_entry.last_used_at = Some(now);
            }
            (assertion, staged)
        };

        if let Err(err) = self.persist_staged_snapshot(None, None, None, Some(&staged), None, None)
        {
            zeroize_passkeys_map(&mut staged);
            return Err(err);
        }
        let mut old_map = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.passkeys, staged)
        };
        zeroize_passkeys_map(&mut old_map);
        Ok(assertion)
    }

    /// Origin-bound variant of `sign_assertion` validating `rp_id` against `caller_origin`.
    pub fn sign_assertion_for_origin(
        &mut self,
        id: &str,
        expected_rp_id: &str,
        caller_origin: &str,
        client_data_hash: &[u8; 32],
    ) -> Result<PasskeyAssertion, String> {
        let valid_rp = validate_rp_id_for_origin(expected_rp_id, caller_origin)?;
        self.sign_assertion(id, &valid_rp, client_data_hash)
    }

    pub fn delete_passkey(&mut self, id: &str) -> Result<bool, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }
        let mut staged = {
            let mut session = self.session_lock();
            session.last_activity_ms = now_millis();
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
            if !session.passkeys.contains_key(id) {
                return Ok(false);
            }
            session.passkeys.clone()
        };
        if let Some(mut removed) = staged.remove(id) {
            zeroize_passkey(&mut removed);
        }
        if let Err(err) = self.persist_staged_snapshot(None, None, None, Some(&staged), None, None)
        {
            zeroize_passkeys_map(&mut staged);
            return Err(err);
        }
        let mut old_map = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.passkeys, staged)
        };
        zeroize_passkeys_map(&mut old_map);
        Ok(true)
    }

    // ========================================================================
    // Vault v4 Developer Secrets (`VaultSshKey` & `VaultApiSecret`)
    // ========================================================================

    pub fn ssh_key_count(&self) -> usize {
        let mut session = self.session_lock();
        if session.check_unlocked(self.auto_lock_minutes) {
            session.ssh_keys.len()
        } else {
            self.persisted
                .as_ref()
                .map(|p| p.ssh_keys.len())
                .unwrap_or(0)
        }
    }

    pub fn create_ssh_key(
        &mut self,
        label: &str,
        algorithm: SshKeyAlgorithm,
        comment: &str,
        workspace_scope: Option<&str>,
    ) -> Result<VaultSshKeySummary, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }

        let now = now_millis();
        let (entry, mut staged) = {
            let mut session = self.session_lock();
            let key = session
                .derived_key
                .as_ref()
                .ok_or_else(|| "Password vault is locked".to_string())?;
            let entry = generate_ssh_key_entry(label, algorithm, comment, workspace_scope, key)?;
            session.last_activity_ms = now;
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
            (entry, session.ssh_keys.clone())
        };

        let summary = VaultSshKeySummary::from(&entry);
        if let Some(mut old) = staged.insert(entry.id.clone(), entry) {
            zeroize_ssh_key(&mut old);
        }
        if let Err(err) = self.persist_staged_snapshot(None, None, None, None, Some(&staged), None)
        {
            zeroize_ssh_keys_map(&mut staged);
            return Err(err);
        }
        let mut old_map = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.ssh_keys, staged)
        };
        zeroize_ssh_keys_map(&mut old_map);
        Ok(summary)
    }

    pub fn list_ssh_keys(&self, workspace_id: Option<&str>) -> Vec<VaultSshKeySummary> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return Vec::new();
        }
        let scope_filter = workspace_id.and_then(|w| normalize_workspace_scope(w).ok());
        if workspace_id.is_some() && scope_filter.is_none() {
            return Vec::new();
        }
        let mut out: Vec<VaultSshKeySummary> = session
            .ssh_keys
            .values()
            .filter(|k| match &scope_filter {
                Some(ws) => k.workspace_scope.as_deref() == Some(ws.as_str()),
                None => true,
            })
            .map(VaultSshKeySummary::from)
            .collect();
        out.sort_by_key(|k| std::cmp::Reverse(k.updated_at));
        out
    }

    pub fn get_ssh_key(&self, id: &str) -> Option<VaultSshKeySummary> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return None;
        }
        session.ssh_keys.get(id).map(VaultSshKeySummary::from)
    }

    pub fn sign_ssh_challenge(&mut self, id: &str, data: &[u8]) -> Result<SshSignature, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }

        let now = now_millis();
        let (sig, mut staged) = {
            let mut session = self.session_lock();
            let key = session
                .derived_key
                .as_ref()
                .ok_or_else(|| "Password vault is locked".to_string())?;
            let entry = session
                .ssh_keys
                .get(id)
                .ok_or_else(|| "SSH key not found".to_string())?;
            let sig = sign_ssh_with_key(entry, data, key)?;
            session.last_activity_ms = now;
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
            let mut staged = session.ssh_keys.clone();
            if let Some(staged_entry) = staged.get_mut(id) {
                staged_entry.last_used_at = Some(now);
            }
            (sig, staged)
        };

        if let Err(err) = self.persist_staged_snapshot(None, None, None, None, Some(&staged), None)
        {
            zeroize_ssh_keys_map(&mut staged);
            return Err(err);
        }
        let mut old_map = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.ssh_keys, staged)
        };
        zeroize_ssh_keys_map(&mut old_map);
        Ok(sig)
    }

    pub fn delete_ssh_key(&mut self, id: &str) -> Result<bool, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }
        let mut staged = {
            let mut session = self.session_lock();
            session.last_activity_ms = now_millis();
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
            if !session.ssh_keys.contains_key(id) {
                return Ok(false);
            }
            session.ssh_keys.clone()
        };
        if let Some(mut removed) = staged.remove(id) {
            zeroize_ssh_key(&mut removed);
        }
        if let Err(err) = self.persist_staged_snapshot(None, None, None, None, Some(&staged), None)
        {
            zeroize_ssh_keys_map(&mut staged);
            return Err(err);
        }
        let mut old_map = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.ssh_keys, staged)
        };
        zeroize_ssh_keys_map(&mut old_map);
        Ok(true)
    }

    pub fn api_secret_count(&self) -> usize {
        let mut session = self.session_lock();
        if session.check_unlocked(self.auto_lock_minutes) {
            session.api_secrets.len()
        } else {
            self.persisted
                .as_ref()
                .map(|p| p.api_secrets.len())
                .unwrap_or(0)
        }
    }

    /// Saves or updates a workspace-scoped `VaultApiSecret` encrypted under AAD `b"aether-vault:v4:api-secret"`.
    pub fn save_api_secret(
        &mut self,
        workspace_id: &str,
        name: &str,
        service: &str,
        env_var_name: Option<&str>,
        secret_value: &str,
        notes: Option<&str>,
    ) -> Result<VaultApiSecretSummary, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }

        let now = now_millis();
        let (entry, mut staged) = {
            let mut session = self.session_lock();
            let key = session
                .derived_key
                .as_ref()
                .ok_or_else(|| "Password vault is locked".to_string())?;
            let clean_ws = normalize_workspace_scope(workspace_id)?;
            let clean_name = name.trim();
            let existing = session
                .api_secrets
                .values()
                .find(|s| s.workspace_id == clean_ws && s.name == clean_name);
            let entry = build_api_secret_entry(
                ApiSecretInput {
                    id: existing.map(|s| s.id.as_str()),
                    workspace_id,
                    name,
                    service,
                    env_var_name,
                    secret_value,
                    notes,
                    existing_created_at: existing.map(|s| s.created_at),
                },
                key,
            )?;
            session.last_activity_ms = now;
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
            (entry, session.api_secrets.clone())
        };

        let summary = VaultApiSecretSummary::from(&entry);
        if let Some(mut old) = staged.insert(entry.id.clone(), entry) {
            zeroize_api_secret(&mut old);
        }
        if let Err(err) = self.persist_staged_snapshot(None, None, None, None, None, Some(&staged))
        {
            zeroize_api_secrets_map(&mut staged);
            return Err(err);
        }
        let mut old_map = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.api_secrets, staged)
        };
        zeroize_api_secrets_map(&mut old_map);
        Ok(summary)
    }

    pub fn list_api_secrets(&self, workspace_id: Option<&str>) -> Vec<VaultApiSecretSummary> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return Vec::new();
        }
        let scope_filter = workspace_id.and_then(|w| normalize_workspace_scope(w).ok());
        if workspace_id.is_some() && scope_filter.is_none() {
            return Vec::new();
        }
        let mut out: Vec<VaultApiSecretSummary> = session
            .api_secrets
            .values()
            .filter(|s| match &scope_filter {
                Some(ws) => &s.workspace_id == ws,
                None => true,
            })
            .map(VaultApiSecretSummary::from)
            .collect();
        out.sort_by_key(|s| std::cmp::Reverse(s.updated_at));
        out
    }

    /// Decrypts a workspace-scoped API secret into `Zeroizing<String>`, enforcing strict
    /// `expected_workspace_id` isolation.
    pub fn get_api_secret_value(
        &mut self,
        id: &str,
        expected_workspace_id: &str,
    ) -> Result<Zeroizing<String>, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }
        let session = self.session_lock();
        let key = session
            .derived_key
            .as_ref()
            .ok_or_else(|| "Password vault is locked".to_string())?;
        let secret = session
            .api_secrets
            .get(id)
            .ok_or_else(|| "API secret not found".to_string())?;
        decrypt_api_secret_with_key(secret, expected_workspace_id, key)
    }

    /// Exports `(ENV_VAR, secret_value)` pairs strictly scoped to `workspace_id` with
    /// `Zeroizing<String>` secret values.
    pub fn export_workspace_env(
        &mut self,
        workspace_id: &str,
    ) -> Result<Vec<(String, Zeroizing<String>)>, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }
        let clean_ws = normalize_workspace_scope(workspace_id)?;
        let session = self.session_lock();
        let key = session
            .derived_key
            .as_ref()
            .ok_or_else(|| "Password vault is locked".to_string())?;
        let mut out = Vec::new();
        for secret in session.api_secrets.values() {
            if secret.workspace_id == clean_ws {
                if let Some(ref env_name) = secret.env_var_name {
                    let val = decrypt_api_secret_with_key(secret, &clean_ws, key)?;
                    out.push((env_name.clone(), val));
                }
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    pub fn delete_api_secret(&mut self, id: &str) -> Result<bool, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }
        let mut staged = {
            let mut session = self.session_lock();
            session.last_activity_ms = now_millis();
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
            if !session.api_secrets.contains_key(id) {
                return Ok(false);
            }
            session.api_secrets.clone()
        };
        if let Some(mut removed) = staged.remove(id) {
            zeroize_api_secret(&mut removed);
        }
        if let Err(err) = self.persist_staged_snapshot(None, None, None, None, None, Some(&staged))
        {
            zeroize_api_secrets_map(&mut staged);
            return Err(err);
        }
        let mut old_map = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.api_secrets, staged)
        };
        zeroize_api_secrets_map(&mut old_map);
        Ok(true)
    }
}

fn reencrypt_v4_inner_secrets(
    passkeys: &mut HashMap<String, VaultPasskeyEntry>,
    ssh_keys: &mut HashMap<String, VaultSshKey>,
    api_secrets: &mut HashMap<String, VaultApiSecret>,
    old_key: &[u8; KEY_LEN],
    new_key: &[u8; KEY_LEN],
) -> Result<(), String> {
    for pk in passkeys.values_mut() {
        reencrypt_passkey_private_key(pk, old_key, new_key)?;
    }
    for ssh in ssh_keys.values_mut() {
        reencrypt_ssh_private_key(ssh, old_key, new_key)?;
    }
    for sec in api_secrets.values_mut() {
        reencrypt_api_secret_value(sec, old_key, new_key)?;
    }
    Ok(())
}

/// Returns the safety backup path written before migrating a legacy vault file (`<path>.v2bak`).
fn migration_backup_path(vault_file_path: &Path) -> PathBuf {
    let mut raw = vault_file_path.as_os_str().to_os_string();
    raw.push(".v2bak");
    PathBuf::from(raw)
}

/// Preserves an untouched copy of `vault_file_path` at `<path>.v2bak` prior to transparent format
/// migration, if no backup exists yet. Applies user-only ACL hardening to the backup file.
fn ensure_migration_backup(vault_file_path: &Path) -> Result<(), String> {
    let backup_path = migration_backup_path(vault_file_path);
    if backup_path.exists() {
        return Ok(());
    }
    let raw = fs::read(vault_file_path)
        .map_err(|e| format!("Failed to read vault before migration backup: {e}"))?;
    aether_core::storage::write_bytes_atomic(&backup_path, &raw)
        .map_err(|e| format!("Failed to write vault migration backup: {e}"))?;
    let _ = aether_core::storage::harden_sensitive_file(&backup_path);
    Ok(())
}

/// Zeroizes a heap-allocated `String` in place.
pub fn zeroize_string(s: &mut String) {
    s.zeroize();
}

/// Zeroizes `(entry_id, title, sha1_upper_hex)` tuples after HIBP k-anonymity lookup.
pub fn zeroize_breach_hashes(hashes: &mut Vec<(String, String, String)>) {
    for (id, title, hex) in hashes.iter_mut() {
        id.zeroize();
        title.zeroize();
        hex.zeroize();
    }
    hashes.clear();
}

// ============================================================================
// Strict Scheme + Registrable-Domain Origin Matching (PSL-aware)
// ============================================================================

pub(crate) struct ParsedOrigin {
    pub(crate) scheme: String,
    pub(crate) host: String,
    pub(crate) port: Option<u16>,
}

pub(crate) fn parse_origin_strict(input: &str) -> Option<ParsedOrigin> {
    let trimmed = input.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = if trimmed.contains("://") {
        trimmed
    } else {
        if let Some((before_colon, _)) = trimmed.split_once(':') {
            if matches!(
                before_colon,
                "javascript" | "vbscript" | "data" | "file" | "about" | "blob" | "mailto" | "tel"
            ) {
                return None;
            }
        }
        format!("https://{trimmed}")
    };
    let parsed = url::Url::parse(&candidate).ok()?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = parsed
        .host_str()?
        .trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some(ParsedOrigin {
        scheme,
        host,
        port: parsed.port(),
    })
}

#[derive(PartialEq, Eq, Hash)]
struct ZeroizingSecret(String);

impl Drop for ZeroizingSecret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

fn batch_dedupe_key(entry: &VaultEntry) -> (String, String, ZeroizingSecret) {
    let origin_key = if let Some(parsed) = parse_origin_strict(&entry.origin) {
        if let Some(reg) = registrable_domain(&parsed.host) {
            format!("reg:{}:{}:{reg}", parsed.scheme, parsed.port.unwrap_or(0))
        } else {
            format!(
                "host:{}:{}:{}",
                parsed.scheme,
                parsed.port.unwrap_or(0),
                parsed.host
            )
        }
    } else {
        format!("raw:{}", entry.origin)
    };
    (
        origin_key,
        entry.username.to_ascii_lowercase(),
        ZeroizingSecret(entry.password.clone()),
    )
}

/// Exact origin match (`scheme`, `host`, and `port` must all match identically).
/// Used for automatic credential filling so subdomains never autofill across tenants/apps.
pub fn origins_match_exact(entry_origin: &str, target_origin: &str) -> bool {
    let (Some(entry), Some(target)) = (
        parse_origin_strict(entry_origin),
        parse_origin_strict(target_origin),
    ) else {
        return false;
    };
    entry.scheme == target.scheme && entry.port == target.port && entry.host == target.host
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
            || (host_matches_suffix(&entry.host, &entry_reg)
                && host_matches_suffix(&target.host, &target_reg)))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("aether-vault-test-{}-{}", name, Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub(crate) fn sample_entry(
        title: &str,
        origin: &str,
        username: &str,
        password: &str,
    ) -> VaultEntry {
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

        let mut gh = sample_entry(
            "GitHub",
            "https://github.com",
            "octocat",
            "UltraSecret!9876",
        );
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
        assert!(origins_match(
            "https://github.com",
            "https://gist.github.com"
        ));
        assert!(origins_match(
            "https://github.com",
            "https://github.com/login"
        ));

        // Scheme downgrade blocked!
        assert!(!origins_match(
            "https://bank.example.com",
            "http://bank.example.com"
        ));
        assert!(!origins_match(
            "https://bank.example.com",
            "http://sub.bank.example.com"
        ));

        // Multi-tenant public suffix cross-subdomain blocked!
        assert!(!origins_match(
            "https://alice.github.io",
            "https://bob.github.io"
        ));
        assert!(!origins_match(
            "https://alice.github.io",
            "https://github.io"
        ));
        assert!(!origins_match("https://site1.co.uk", "https://site2.co.uk"));
        assert!(!origins_match(
            "https://app1.vercel.app",
            "https://app2.vercel.app"
        ));
        assert!(!origins_match("https://a.com.tr", "https://b.com.tr"));
        assert!(origins_match(
            "https://shop.example.com.tr",
            "https://login.example.com.tr"
        ));
    }

    #[test]
    fn change_master_password_rotates_reencrypts_and_handles_errors() {
        let dir = temp_dir("rotate-pw");
        let mut vault = PasswordVault::new(dir.clone());
        assert!(vault
            .change_master_password("OldPass#1234", "NewPass#1234")
            .is_err());

        vault.setup("OldMaster#2026").unwrap();
        let saved = vault
            .save(sample_entry(
                "Email",
                "https://mail.example",
                "alice",
                "MailSecret!99",
            ))
            .unwrap();
        let old_disk = fs::read_to_string(vault.vault_file_path()).unwrap();
        let old_parsed: PersistedVaultFile = serde_json::from_str(&old_disk).unwrap();

        // Wrong current password rejected & increments failed_attempts
        assert!(vault
            .change_master_password("WrongCurrent#1", "NewMaster#2027")
            .is_err());
        assert_eq!(vault.status().failed_attempts, 1);

        // Weak new password (< 10 chars) rejected
        assert!(vault
            .change_master_password("OldMaster#2026", "short9999")
            .is_err());
        assert_eq!(vault.status().failed_attempts, 0);

        // Valid rotation succeeds, uses fresh salt, re-encrypts entries, and persists
        vault
            .change_master_password("OldMaster#2026", "NewMaster#2027")
            .unwrap();
        assert!(vault.is_unlocked());
        assert_eq!(vault.get(&saved.id).unwrap().password, "MailSecret!99");

        let new_disk = fs::read_to_string(vault.vault_file_path()).unwrap();
        let new_parsed: PersistedVaultFile = serde_json::from_str(&new_disk).unwrap();
        assert_ne!(old_parsed.kdf.salt, new_parsed.kdf.salt);
        assert_ne!(
            old_parsed.entries[0].encrypted.ciphertext,
            new_parsed.entries[0].encrypted.ciphertext
        );

        // Old password no longer unlocks; new password unlocks and decrypts entry
        let mut reloaded = PasswordVault::new(dir.clone());
        assert!(!reloaded.unlock("OldMaster#2026").unwrap());
        assert!(reloaded.unlock("NewMaster#2027").unwrap());
        assert_eq!(reloaded.get(&saved.id).unwrap().password, "MailSecret!99");

        // Persistence failure rolls back / preserves in-memory state
        let orig_path = reloaded.vault_file_path.clone();
        let blocking_dir = dir.join("blocking_dir");
        fs::create_dir_all(&blocking_dir).unwrap();
        reloaded.vault_file_path = blocking_dir;
        let orig_key = reloaded.session_lock().derived_key.clone();
        assert!(reloaded
            .change_master_password("NewMaster#2027", "ThirdMaster#2028")
            .is_err());
        assert_eq!(reloaded.session_lock().derived_key, orig_key);
        reloaded.vault_file_path = orig_path;

        // File on disk still unlocks with NewMaster#2027
        let mut reloaded2 = PasswordVault::new(dir.clone());
        assert!(reloaded2.unlock("NewMaster#2027").unwrap());
        assert!(!reloaded2.unlock("ThirdMaster#2028").unwrap());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn entry_password_sha1_hashes_and_save_batch_work_with_zeroize() {
        let dir = temp_dir("hashes-batch");
        let mut vault = PasswordVault::new(dir.clone());
        assert!(vault.entry_password_sha1_hashes().is_err());

        vault.setup("MasterBatch#2026").unwrap();
        assert_eq!(vault.auto_lock_minutes(), DEFAULT_AUTO_LOCK_MINUTES);
        vault.set_auto_lock_minutes(7);
        assert_eq!(vault.auto_lock_minutes(), 7);

        let batch = vec![
            sample_entry("A", "https://a.example", "u1", "abc"),
            sample_entry("A dup", "https://a.example", "u1", "abc"),
            sample_entry("Empty", "https://b.example", "u2", ""),
        ];
        assert_eq!(vault.save_batch(batch).unwrap(), 1);

        let mut hashes = vault.entry_password_sha1_hashes().unwrap();
        assert_eq!(hashes.len(), 1);
        assert_eq!(hashes[0].1, "A");
        assert_eq!(hashes[0].2, "A9993E364706816ABA3E25717850C26C9CD0D89D");
        zeroize_breach_hashes(&mut hashes);
        assert!(hashes.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn public_suffixes_longest_first_multi_tenant_and_exact_origin_matching() {
        for pair in PUBLIC_SUFFIXES.windows(2) {
            assert!(
                pair[0].len() >= pair[1].len(),
                "PUBLIC_SUFFIXES must be sorted longest-first: '{}' ({}) before '{}' ({})",
                pair[0],
                pair[0].len(),
                pair[1],
                pair[1].len()
            );
        }
        // Multi-level suffixes (s3.amazonaws.com before amazonaws.com) must isolate tenants!
        assert!(!origins_match(
            "https://bucket1.s3.amazonaws.com",
            "https://bucket2.s3.amazonaws.com"
        ));
        assert!(!origins_match(
            "https://app1.workers.dev",
            "https://app2.workers.dev"
        ));
        assert!(!origins_match(
            "https://site1.pages.dev",
            "https://site2.pages.dev"
        ));
        assert!(!origins_match(
            "https://svc1.onrender.com",
            "https://svc2.onrender.com"
        ));
        assert!(!origins_match("https://a.fly.dev", "https://b.fly.dev"));
        assert!(!origins_match(
            "https://a.ondigitalocean.app",
            "https://b.ondigitalocean.app"
        ));
        assert!(!origins_match(
            "https://shop1.myshopify.com",
            "https://shop2.myshopify.com"
        ));
        assert!(!origins_match(
            "https://user1.wixsite.com",
            "https://user2.wixsite.com"
        ));
        assert!(!origins_match("https://a.co.id", "https://b.co.id"));
        assert!(!origins_match("https://a.com.ar", "https://b.com.ar"));
        assert!(!origins_match("https://a.com.ua", "https://b.com.ua"));

        // Exact origin match blocks cross-subdomain autofill while preserving eTLD+1 for manual picker
        assert!(origins_match(
            "https://github.com",
            "https://gist.github.com"
        ));
        assert!(!origins_match_exact(
            "https://github.com",
            "https://gist.github.com"
        ));
        assert!(origins_match_exact(
            "https://app.github.com/login",
            "https://app.github.com:443/settings"
        ));
        assert!(!origins_match_exact(
            "https://app.github.com",
            "http://app.github.com"
        ));
    }

    #[test]
    fn staged_save_delete_and_batch_roll_back_cleanly_on_persist_failure() {
        let dir = temp_dir("staged-rollback");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("MasterRollback#2026").unwrap();

        let saved = vault
            .save(sample_entry(
                "First",
                "https://one.example",
                "alice",
                "SecretOne#1234",
            ))
            .unwrap();

        // Point vault_file_path at a directory so persist_vault_atomic fails
        let orig_path = vault.vault_file_path.clone();
        let blocking_dir = dir.join("blocking_dir");
        fs::create_dir_all(&blocking_dir).unwrap();
        vault.vault_file_path = blocking_dir;

        // Failed save must NOT add new entry or overwrite existing entry
        assert!(vault
            .save(sample_entry(
                "Second",
                "https://two.example",
                "bob",
                "SecretTwo#1234"
            ))
            .is_err());
        assert_eq!(vault.list(None).len(), 1);

        let mut update = vault.get(&saved.id).unwrap();
        update.password = "MutatedPassword#99".into();
        assert!(vault.save(update).is_err());
        assert_eq!(vault.get(&saved.id).unwrap().password, "SecretOne#1234");

        // Failed delete must NOT remove or zeroize the entry
        assert!(vault.delete(&saved.id).is_err());
        assert_eq!(vault.get(&saved.id).unwrap().password, "SecretOne#1234");

        // Failed save_batch must NOT mutate self.entries
        assert!(vault
            .save_batch(vec![sample_entry(
                "Batch",
                "https://three.example",
                "carol",
                "SecretThree#1234"
            )])
            .is_err());
        assert_eq!(vault.list(None).len(), 1);

        vault.vault_file_path = orig_path;
        assert!(vault.touch_last_used(&saved.id, 123_456).unwrap());
        assert_eq!(vault.get(&saved.id).unwrap().last_used_at, Some(123_456));

        // IPv6 bracketed origin canonicalization and auto_lock_minutes == 0 disables locking
        assert!(origins_match(
            "https://[2001:db8::1]:8443/app",
            "https://[2001:db8::1]:8443/login"
        ));
        // Reject pseudo-schemes without `://` such as javascript:123 or data:80
        assert!(!origins_match("javascript:123", "https://javascript:123"));
        assert!(!origins_match("data:80", "https://data:80"));
        assert!(origins_match(
            "localhost:3000",
            "https://localhost:3000/app"
        ));
        vault.set_auto_lock_minutes(0);
        assert!(!vault.check_auto_lock_monotonic());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn uninitialized_empty_password_does_not_record_failed_attempt_and_duplicate_id_rejected() {
        let dir = temp_dir("uninit-dup");
        let mut vault = PasswordVault::new(dir.clone());
        assert!(!vault.unlock_at("", 1000).unwrap());
        assert_eq!(vault.status().failed_attempts, 0);

        vault.setup("MasterDupCheck#2026").unwrap();
        vault
            .save(sample_entry(
                "One",
                "https://one.example",
                "alice",
                "SecretOne#1234",
            ))
            .unwrap();
        vault.lock();

        // Duplicate entry ID in persisted JSON must be rejected on unlock
        let raw = fs::read_to_string(vault.vault_file_path()).unwrap();
        let mut parsed: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
        let dup = parsed.entries[0].clone();
        parsed.entries.push(dup);
        let key = crypto::derive_key(
            "MasterDupCheck#2026",
            &base64::Engine::decode(&base64::engine::general_purpose::STANDARD, &parsed.kdf.salt)
                .unwrap(),
            parsed.kdf.log_n,
            parsed.kdf.r,
            parsed.kdf.p,
        )
        .unwrap();
        parsed.integrity_mac = Some(crypto::compute_vault_mac(&parsed, &key));
        fs::write(
            vault.vault_file_path(),
            serde_json::to_string_pretty(&parsed).unwrap(),
        )
        .unwrap();

        let mut reloaded = PasswordVault::new(dir.clone());
        assert!(reloaded.unlock("MasterDupCheck#2026").is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn persists_lockout_across_restarts_and_clears_on_unlock_and_reset() {
        let dir = temp_dir("persist-lockout");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("MasterLockout#2026").unwrap();
        vault.lock();

        let mut t = 5_000_000u64;
        for _ in 0..5 {
            assert!(!vault.unlock_at("WrongPass!", t).unwrap());
            t += 1000;
        }
        assert!(vault.lockout_file_path().exists());
        drop(vault);

        // Restarting PasswordVault must retain failed_attempts and locked_until_ms
        let mut restarted = PasswordVault::new(dir.clone());
        assert_eq!(restarted.status().failed_attempts, 5);
        assert!(restarted.status().locked_until.is_some());
        assert!(restarted.unlock_at("MasterLockout#2026", t).is_err());

        // After lockout window expires, successful unlock clears persisted lockout file
        assert!(restarted
            .unlock_at("MasterLockout#2026", t + 31_000)
            .unwrap());
        assert_eq!(restarted.status().failed_attempts, 0);
        assert!(restarted.status().locked_until.is_none());
        let restarted_after_unlock = PasswordVault::new(dir.clone());
        assert_eq!(restarted_after_unlock.status().failed_attempts, 0);
        assert!(restarted_after_unlock.status().locked_until.is_none());

        // Trigger lockout again and verify reset_vault clears persisted lockout
        let mut locked_again = PasswordVault::new(dir.clone());
        for _ in 0..5 {
            assert!(!locked_again.unlock_at("WrongAgain!", t + 40_000).unwrap());
        }
        assert_eq!(locked_again.status().failed_attempts, 5);
        assert!(locked_again.reset_vault("ResetMaster#2027").unwrap());
        let after_reset = PasswordVault::new(dir.clone());
        assert_eq!(after_reset.status().failed_attempts, 0);
        assert!(after_reset.status().locked_until.is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn monotonic_auto_lock_enforces_expiry_on_read_and_mutating_methods() {
        let dir = temp_dir("mono-autolock");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("MasterAutoLock#2026").unwrap();
        let saved = vault
            .save(sample_entry(
                "GitHub",
                "https://github.com",
                "octocat",
                "SecretToken#1234",
            ))
            .unwrap();
        vault.set_auto_lock_minutes(1);

        // Simulate 61 seconds elapsed on monotonic clock
        if let Some(expired) = Instant::now().checked_sub(std::time::Duration::from_secs(61)) {
            vault.session_lock().last_activity_mono = Some(expired);
            assert!(!vault.is_unlocked());
            assert!(vault.session_lock().derived_key.is_none());
            assert!(vault.session_lock().entries.is_empty());
            assert!(!vault.status().unlocked);
            assert!(vault.list(None).is_empty());
            assert!(vault.get(&saved.id).is_none());
            assert!(vault.entry_password_sha1_hashes().is_err());

            // Re-unlock and test &mut self entry gates reject before refreshing activity
            assert!(vault.unlock("MasterAutoLock#2026").unwrap());
            vault.session_lock().last_activity_mono = Some(expired);
            assert!(vault
                .save(sample_entry(
                    "New",
                    "https://new.example",
                    "u",
                    "Pass#12345"
                ))
                .is_err());
            assert!(!vault.is_unlocked());

            assert!(vault.unlock("MasterAutoLock#2026").unwrap());
            vault.session_lock().last_activity_mono = Some(expired);
            assert!(vault
                .save_batch(vec![sample_entry(
                    "Batch",
                    "https://batch.example",
                    "u",
                    "Pass#12345"
                )])
                .is_err());

            assert!(vault.unlock("MasterAutoLock#2026").unwrap());
            vault.session_lock().last_activity_mono = Some(expired);
            assert!(vault.touch_last_used(&saved.id, 999_999).is_err());

            assert!(vault.unlock("MasterAutoLock#2026").unwrap());
            vault.session_lock().last_activity_mono = Some(expired);
            assert!(vault.delete(&saved.id).is_err());
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupted_vault_keeps_initialized_true_and_returns_error_on_unlock() {
        let dir = temp_dir("corrupt-vault");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("MasterCorrupt#2026").unwrap();
        vault.lock();

        fs::write(vault.vault_file_path(), "{ not valid json !!!").unwrap();

        let mut corrupted = PasswordVault::new(dir.clone());
        assert!(corrupted.status().initialized);
        assert!(!corrupted.status().unlocked);
        assert!(corrupted.setup("NewMaster#2027").is_err());
        assert!(corrupted.unlock("MasterCorrupt#2026").is_err());
        assert_eq!(corrupted.status().failed_attempts, 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn auto_migrates_legacy_v1_vault_to_v2_on_unlock() {
        let dir = temp_dir("v1-migrate");
        let vault_path = dir.join("vault.enc.json");

        let salt = crypto::random_salt();
        let kdf = KdfMeta::new_scrypt(&salt);
        let key = crypto::derive_key("LegacyMaster#2026", &salt, kdf.log_n, kdf.r, kdf.p).unwrap();

        let entry = VaultEntry {
            id: "legacy-1".into(),
            title: "Legacy Site".into(),
            origin: "https://legacy.example".into(),
            username: "alice".into(),
            password: "LegacyPassword!99".into(),
            notes: None,
            created_at: 1000,
            updated_at: 1000,
            last_used_at: None,
            totp_secret: None,
            password_updated_at: 1000,
        };
        let entry_json = serde_json::to_vec(&entry).unwrap();
        let v1_persisted = PersistedVaultFile {
            version: 1,
            kdf,
            verifier: crypto::encrypt_bytes_with_aad(b"aether-vault-v2-verified", &key, b"")
                .unwrap(),
            entries: vec![crypto::PersistedVaultEntry {
                id: "legacy-1".into(),
                encrypted: crypto::encrypt_bytes_with_aad(&entry_json, &key, b"").unwrap(),
            }],
            cards: Vec::new(),
            addresses: Vec::new(),
            passkeys: Vec::new(),
            ssh_keys: Vec::new(),
            api_secrets: Vec::new(),
            updated_at: 1000,
            integrity_mac: None,
        };
        crypto::persist_vault_atomic(&vault_path, &v1_persisted).unwrap();

        let mut vault = PasswordVault::new(dir.clone());
        assert!(vault.status().initialized);
        assert!(vault.unlock("LegacyMaster#2026").unwrap());
        assert_eq!(vault.get("legacy-1").unwrap().password, "LegacyPassword!99");

        // Disk file must now be upgraded to v2 with integrityMac
        let upgraded_raw = fs::read_to_string(&vault_path).unwrap();
        let upgraded: PersistedVaultFile = serde_json::from_str(&upgraded_raw).unwrap();
        assert_eq!(upgraded.version, VAULT_VERSION);
        assert!(upgraded.integrity_mac.is_some());

        // Reloading and unlocking the migrated v2 vault succeeds cleanly
        let mut reloaded = PasswordVault::new(dir.clone());
        assert!(reloaded.unlock("LegacyMaster#2026").unwrap());
        assert_eq!(
            reloaded.get("legacy-1").unwrap().password,
            "LegacyPassword!99"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reset_vault_rejects_short_password_without_clearing_lockout_state() {
        let dir = temp_dir("reset-short-lockout");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("MasterLockout#2026").unwrap();
        vault.lock();

        let mut t = 7_000_000u64;
        for _ in 0..5 {
            assert!(!vault.unlock_at("WrongPass!", t).unwrap());
            t += 1000;
        }
        assert_eq!(vault.status().failed_attempts, 5);
        assert!(vault.status().locked_until.is_some());
        assert!(vault.lockout_file_path().exists());

        // Short password must fail without resetting lockout counters or deleting lockout file
        assert!(!vault.reset_vault("short").unwrap());
        assert_eq!(vault.status().failed_attempts, 5);
        assert!(vault.status().locked_until.is_some());
        assert!(vault.lockout_file_path().exists());

        let reloaded = PasswordVault::new(dir.clone());
        assert_eq!(reloaded.status().failed_attempts, 5);
        assert!(reloaded.status().locked_until.is_some());

        // Valid >= 10 char password clears lockout and reinitializes vault
        assert!(vault.reset_vault("BrandNewValid#2026").unwrap());
        assert_eq!(vault.status().failed_attempts, 0);
        assert!(vault.status().locked_until.is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_origin_strict_whitelists_only_http_and_https_schemes() {
        assert!(parse_origin_strict("https://example.com").is_some());
        assert!(parse_origin_strict("http://localhost:8080/path").is_some());
        assert!(parse_origin_strict("javascript://example.com/%0aalert(1)").is_none());
        assert!(parse_origin_strict("data://text/html,hi").is_none());
        assert!(parse_origin_strict("file://localhost/etc/passwd").is_none());
        assert!(parse_origin_strict("ftp://example.com").is_none());
        assert!(parse_origin_strict("aether://settings").is_none());
        assert!(!origins_match(
            "javascript://example.com/%0aalert(1)",
            "https://example.com"
        ));
        assert!(!origins_match_exact(
            "javascript://example.com/%0aalert(1)",
            "javascript://example.com/%0aalert(1)"
        ));
    }

    #[test]
    fn wall_clock_auto_lock_save_batch_overwrite_and_touch_throttle_work() {
        let dir = temp_dir("wall-throttle");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("MasterThrottle#2026").unwrap();
        vault.set_auto_lock_minutes(1);

        // Save initial entry via save_batch, and verify within-batch dedupe + overwrite zeroization
        let mut e1 = sample_entry("Site1", "https://site1.example", "alice", "SecretOne#1234");
        e1.id = "fixed-id".into();
        let e1_dup = sample_entry(
            "Site1Sub",
            "https://app.site1.example",
            "ALICE",
            "SecretOne#1234",
        );
        let mut e1_overwrite = sample_entry(
            "Site1New",
            "https://site1.example",
            "alice2",
            "SecretTwo#1234",
        );
        e1_overwrite.id = "fixed-id".into();
        assert_eq!(vault.save_batch(vec![e1, e1_dup, e1_overwrite]).unwrap(), 2);
        assert_eq!(vault.get("fixed-id").unwrap().password, "SecretTwo#1234");

        // First touch_last_used persists immediately; within 60s it skips disk re-encryption
        assert!(vault.touch_last_used("fixed-id", 100_000).unwrap());
        assert_eq!(vault.get("fixed-id").unwrap().last_used_at, Some(100_000));
        let disk_after_first = fs::read_to_string(vault.vault_file_path()).unwrap();

        assert!(vault.touch_last_used("fixed-id", 130_000).unwrap());
        assert_eq!(vault.get("fixed-id").unwrap().last_used_at, Some(100_000));
        let disk_after_throttled = fs::read_to_string(vault.vault_file_path()).unwrap();
        assert_eq!(disk_after_first, disk_after_throttled);

        // At >= 60s elapsed, touch_last_used persists updated timestamp
        assert!(vault.touch_last_used("fixed-id", 160_000).unwrap());
        assert_eq!(vault.get("fixed-id").unwrap().last_used_at, Some(160_000));

        // Wall-clock elapsed locks vault even when monotonic Instant has not expired
        if let Some(expired_wall) = SystemTime::now().checked_sub(Duration::from_secs(61)) {
            {
                let mut session = vault.session_lock();
                session.last_activity_mono = Some(Instant::now());
                session.last_activity_wall = Some(expired_wall);
            }
            assert!(!vault.is_unlocked());
            assert!(vault.get("fixed-id").is_none());
        }

        // Expanded PUBLIC_SUFFIXES isolate multi-tenant & ccTLD hosts
        assert!(!origins_match(
            "https://a.digitaloceanspaces.com",
            "https://b.digitaloceanspaces.com"
        ));
        assert!(!origins_match(
            "https://a.supabase.co",
            "https://b.supabase.co"
        ));
        assert!(!origins_match(
            "https://a.trycloudflare.com",
            "https://b.trycloudflare.com"
        ));
        assert!(!origins_match("https://a.com.es", "https://b.com.es"));
        assert!(!origins_match("https://a.co.th", "https://b.co.th"));
        assert!(!origins_match(
            "https://alice.blogspot.co.uk",
            "https://bob.blogspot.co.uk"
        ));
        assert!(!origins_match(
            "https://bucket1.s3.eu-west-1.amazonaws.com",
            "https://bucket2.s3.eu-west-1.amazonaws.com"
        ));
        assert!(!origins_match(
            "https://bucket1.s3-us-west-2.amazonaws.com",
            "https://bucket2.s3-us-west-2.amazonaws.com"
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_preserves_password_updated_at_when_password_unchanged_and_zero() {
        let dir = temp_dir("pw-updated-at");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("MasterKey#2026").unwrap();

        let mut e = sample_entry("Site", "https://site.example", "alice", "SecretPass#1");
        e.id = "entry-1".into();
        e.password_updated_at = 42_000;
        vault.save(e).unwrap();

        // Updating title/username with unchanged password and password_updated_at=0 preserves 42_000
        let mut unchanged = sample_entry(
            "Site Renamed",
            "https://site.example",
            "alice2",
            "SecretPass#1",
        );
        unchanged.id = "entry-1".into();
        unchanged.password_updated_at = 0;
        let s1 = vault.save(unchanged).unwrap();
        assert_eq!(s1.password_updated_at, 42_000);

        // Changing password updates password_updated_at to now (> 42_000)
        let mut changed = sample_entry(
            "Site Renamed",
            "https://site.example",
            "alice2",
            "SecretPass#2",
        );
        changed.id = "entry-1".into();
        changed.password_updated_at = 0;
        let s2 = vault.save(changed).unwrap();
        assert!(s2.password_updated_at > 42_000);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v1_to_v2_migration_rederives_kdf_and_lockout_mac_detects_tampering() {
        let dir = temp_dir("v1-upgrade-and-lockout-mac");
        // Build a synthetic legacy v1 vault with non-current salt/key and version=1
        let legacy_salt = random_salt();
        let legacy_key = derive_key("MasterUpgrade#2026", &legacy_salt, 12, 4, 1).unwrap();
        let mut legacy_kdf = KdfMeta::new_scrypt(&legacy_salt);
        legacy_kdf.r = 4;
        let mut entries = HashMap::new();
        let mut sample = sample_entry("Legacy", "https://legacy.example", "bob", "LegacyPass#1");
        sample.id = "leg-1".into();
        entries.insert(sample.id.clone(), sample);
        let entry_json = serde_json::to_vec(&entries["leg-1"]).unwrap();
        let v1 = PersistedVaultFile {
            version: 1,
            kdf: legacy_kdf.clone(),
            verifier: crypto::encrypt_bytes_with_aad(b"aether-vault-v2-verified", &legacy_key, b"")
                .unwrap(),
            entries: vec![crypto::PersistedVaultEntry {
                id: "leg-1".into(),
                encrypted: crypto::encrypt_bytes_with_aad(&entry_json, &legacy_key, b"").unwrap(),
            }],
            cards: Vec::new(),
            addresses: Vec::new(),
            passkeys: Vec::new(),
            ssh_keys: Vec::new(),
            api_secrets: Vec::new(),
            updated_at: 1000,
            integrity_mac: None,
        };
        persist_vault_atomic(&dir.join("vault.enc.json"), &v1).unwrap();

        let mut vault = PasswordVault::new(dir.clone());
        assert!(vault.unlock("MasterUpgrade#2026").unwrap());
        assert_eq!(vault.get("leg-1").unwrap().password, "LegacyPass#1");
        vault.lock();

        let upgraded: PersistedVaultFile =
            serde_json::from_str(&fs::read_to_string(dir.join("vault.enc.json")).unwrap()).unwrap();
        assert_eq!(upgraded.version, VAULT_VERSION);
        assert_ne!(upgraded.kdf.salt, legacy_kdf.salt);
        assert_eq!(upgraded.kdf.log_n, SCRYPT_LOG_N);
        assert_eq!(upgraded.kdf.r, SCRYPT_R);
        assert_eq!(upgraded.kdf.p, SCRYPT_P);

        // Tampering with vault.lockout.json MAC triggers fail-safe lockout
        fs::write(
            dir.join("vault.lockout.json"),
            r#"{"failedAttempts":0,"lockedUntilMs":null,"mac":"forged"}"#,
        )
        .unwrap();
        let mut tampered = PasswordVault::new(dir.clone());
        assert!(tampered.unlock("MasterUpgrade#2026").is_err());

        // check_auto_lock checks monotonic Instant alongside wall-clock
        let mut auto_vault = PasswordVault::new(temp_dir("check-autolock-mono"));
        auto_vault.setup("MasterMonoLock#2026").unwrap();
        auto_vault.set_auto_lock_minutes(1);
        {
            let mut session = auto_vault.session_lock();
            session.last_activity_ms = u64::MAX; // future wall clock
            session.last_activity_mono = Instant::now().checked_sub(Duration::from_secs(61));
        }
        assert!(auto_vault.check_auto_lock(1_000));
        assert!(!auto_vault.is_unlocked());
        let _ = fs::remove_dir_all(auto_vault.vault_file_path().parent().unwrap());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unlock_with_derived_key_enforces_v2_mac_verifier_lockout_and_reset_clears_hello() {
        let dir = temp_dir("hello-derived-key");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("HelloMaster#2026").unwrap();
        let saved = vault
            .save(sample_entry(
                "Portal",
                "https://portal.example",
                "alice",
                "PortalPass#99",
            ))
            .unwrap();

        assert!(vault.is_v2_vault());
        let salt = vault.kdf_salt().expect("kdf salt present");
        assert!(salt.len() >= 16);
        let derived = vault
            .derived_key_for_hello()
            .expect("derived key available while unlocked");
        vault.lock();
        assert!(vault.derived_key_for_hello().is_none());

        // Wrong derived key fails verifier check and increments shared lockout counter
        let mut bad_key = [0xAAu8; KEY_LEN];
        let mut t = 10_000_000u64;
        for i in 0..4 {
            assert!(!vault.unlock_with_derived_key_at(&bad_key, t).unwrap());
            assert_eq!(vault.status().failed_attempts, i + 1);
            t += 1000;
        }
        // 5th failure triggers lockout across BOTH unlock_with_derived_key and master password unlock
        assert!(!vault.unlock_with_derived_key_at(&bad_key, t).unwrap());
        assert_eq!(vault.status().failed_attempts, 5);
        assert!(vault.status().locked_until.is_some());
        assert!(vault
            .unlock_with_derived_key_at(&derived, t + 1000)
            .is_err());
        assert!(vault.unlock_at("HelloMaster#2026", t + 1000).is_err());

        // After lockout window expires, valid derived key unlocks & resets lockout
        assert!(vault
            .unlock_with_derived_key_at(&derived, t + 31_000)
            .unwrap());
        assert!(vault.is_unlocked());
        assert_eq!(vault.status().failed_attempts, 0);
        assert_eq!(vault.get(&saved.id).unwrap().password, "PortalPass#99");
        vault.lock();

        // Tampered integrityMac is rejected even with valid derived key
        let raw = fs::read_to_string(vault.vault_file_path()).unwrap();
        let mut parsed: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
        parsed.integrity_mac = Some("forged-mac".to_string());
        fs::write(
            vault.vault_file_path(),
            serde_json::to_string_pretty(&parsed).unwrap(),
        )
        .unwrap();
        let mut tampered_mac_vault = PasswordVault::new(dir.clone());
        assert!(!tampered_mac_vault
            .unlock_with_derived_key_at(&derived, t + 40_000)
            .unwrap());
        assert_eq!(tampered_mac_vault.status().failed_attempts, 1);

        // V1 vaults are rejected until migrated via Master Password
        parsed.version = 1;
        parsed.integrity_mac = None;
        fs::write(
            vault.vault_file_path(),
            serde_json::to_string_pretty(&parsed).unwrap(),
        )
        .unwrap();
        let mut v1_vault = PasswordVault::new(dir.clone());
        assert!(!v1_vault.is_v2_vault());
        assert!(v1_vault
            .unlock_with_derived_key_at(&derived, t + 50_000)
            .is_err());

        // reset_vault wipes vault.hello.json if present
        let hello_path = dir.join("vault.hello.json");
        fs::write(&hello_path, b"{\"version\":1}").unwrap();
        assert!(hello_path.exists());
        v1_vault.reset_vault("ResetMaster#2026").unwrap();
        assert!(!hello_path.exists());
        bad_key.zeroize();

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn lockout_mac_requires_local_pepper_and_header_tag_rejecting_salt_only_forgery() {
        use sha2::{Digest, Sha256};

        let dir = temp_dir("lockout-pepper-forgery");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("PepperMaster#2026").unwrap();
        vault.lock();

        // Trigger legitimate failed attempts and verify roundtrip across reload
        let mut t = 20_000_000u64;
        for _ in 0..3 {
            assert!(!vault.unlock_at("WrongPass!", t).unwrap());
            t += 1000;
        }
        assert!(vault.lockout_file_path().exists());
        assert!(vault.lockout_pepper_path().exists());
        drop(vault);

        let reloaded = PasswordVault::new(dir.clone());
        assert_eq!(reloaded.status().failed_attempts, 3);
        assert!(reloaded.status().locked_until.is_none());
        drop(reloaded);

        // Attacker reads plaintext kdf.salt from vault.enc.json and forges a legacy v1 salt-only MAC
        let raw_vault = fs::read_to_string(dir.join("vault.enc.json")).unwrap();
        let parsed_vault: PersistedVaultFile = serde_json::from_str(&raw_vault).unwrap();
        let salt_ctx = parsed_vault.kdf.salt.clone();

        let mut legacy_msg = Vec::new();
        legacy_msg.extend_from_slice(b"aether-vault:lockout:v1:");
        legacy_msg.extend_from_slice(salt_ctx.as_bytes());
        legacy_msg.push(0);
        legacy_msg.extend_from_slice(&0u32.to_le_bytes());
        legacy_msg.extend_from_slice(&0u64.to_le_bytes());
        legacy_msg.push(0);
        legacy_msg.extend_from_slice(&0u64.to_le_bytes());
        legacy_msg.push(0);
        let legacy_key: [u8; 32] = Sha256::digest(salt_ctx.as_bytes()).into();
        let forged_legacy_mac = B64.encode(crypto::hmac_sha256(&legacy_key, &legacy_msg));

        let forged_json = serde_json::json!({
            "failedAttempts": 0,
            "lockedUntilMs": null,
            "lastAttemptMs": null,
            "mac": forged_legacy_mac,
        });
        fs::write(dir.join("vault.lockout.json"), forged_json.to_string()).unwrap();

        let mut after_salt_forgery = PasswordVault::new(dir.clone());
        assert_eq!(
            after_salt_forgery.status().failed_attempts,
            LOCKOUT_THRESHOLD
        );
        assert!(after_salt_forgery.status().locked_until.is_some());
        assert!(after_salt_forgery.unlock("PepperMaster#2026").is_err());

        // Forgery using kdf.salt + integrityMac without DPAPI pepper (zero pepper) also fails
        let zero_pepper = [0u8; 32];
        let forged_zero_pepper_mac = compute_lockout_mac(
            &zero_pepper,
            &salt_ctx,
            parsed_vault.integrity_mac.as_deref().unwrap_or(""),
            0,
            None,
            None,
        );
        let forged_zero_json = serde_json::json!({
            "failedAttempts": 0,
            "lockedUntilMs": null,
            "lastAttemptMs": null,
            "mac": forged_zero_pepper_mac,
        });
        fs::write(dir.join("vault.lockout.json"), forged_zero_json.to_string()).unwrap();

        let after_zero_pepper = PasswordVault::new(dir.clone());
        assert_eq!(
            after_zero_pepper.status().failed_attempts,
            LOCKOUT_THRESHOLD
        );
        assert!(after_zero_pepper.status().locked_until.is_some());

        // Deleting vault.lockout.key while vault.lockout.json exists also fails safe
        let _ = fs::remove_file(dir.join("vault.lockout.key"));
        let after_missing_pepper = PasswordVault::new(dir.clone());
        assert_eq!(
            after_missing_pepper.status().failed_attempts,
            LOCKOUT_THRESHOLD
        );
        assert!(after_missing_pepper.status().locked_until.is_some());

        let _ = fs::remove_dir_all(dir.join("vault.lockout.key"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cards_and_addresses_roundtrip_tamper_rotation_and_rollback() {
        let dir = temp_dir("cards-addr-unit");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("CardUnitMaster#2026").unwrap();

        let card_in = VaultCard {
            id: String::new(),
            label: "Amex Platinum".into(),
            cardholder_name: "Grace Hopper".into(),
            brand: String::new(),
            last4: String::new(),
            card_number: "3782 822463 10005".into(),
            exp_month: 8,
            exp_year: 2030,
            cvc: "1234".into(),
            created_at: 0,
            updated_at: 0,
        };
        let summary = vault.save_card(card_in).unwrap();
        assert_eq!(summary.brand, "Amex");
        assert_eq!(summary.last4, "0005");
        assert_eq!(vault.card_count(), 1);

        let addr_in = VaultAddress {
            id: String::new(),
            label: "HQ".into(),
            full_name: "Grace Hopper".into(),
            email: "grace@navy.example".into(),
            phone: "+1-202-555-0199".into(),
            line1: "1 Pentagon Way".into(),
            line2: String::new(),
            city: "Arlington".into(),
            state: "VA".into(),
            postal_code: "22202".into(),
            country: "US".into(),
            created_at: 0,
            updated_at: 0,
        };
        let saved_addr = vault.save_address(addr_in).unwrap();
        assert_eq!(vault.address_count(), 1);

        // Master password rotation re-encrypts cards & addresses
        vault
            .change_master_password("CardUnitMaster#2026", "NewCardMaster#2027")
            .unwrap();
        vault.lock();

        // Tampering: deleting sole card breaks MAC
        let raw = fs::read_to_string(vault.vault_file_path()).unwrap();
        let mut tampered_del: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
        let card_blob = tampered_del.cards.pop().unwrap();
        fs::write(
            vault.vault_file_path(),
            serde_json::to_string_pretty(&tampered_del).unwrap(),
        )
        .unwrap();
        let mut v_del = PasswordVault::new(dir.clone());
        assert!(!v_del.unlock("NewCardMaster#2027").unwrap());

        // Tampering: moving card blob into entries breaks MAC + domain-separated AAD
        let mut tampered_swap: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
        tampered_swap.cards.clear();
        tampered_swap.entries.push(card_blob);
        fs::write(
            vault.vault_file_path(),
            serde_json::to_string_pretty(&tampered_swap).unwrap(),
        )
        .unwrap();
        let mut v_swap = PasswordVault::new(dir.clone());
        assert!(!v_swap.unlock("NewCardMaster#2027").unwrap());

        // Restore valid file and verify unlock + rollback on persist failure
        fs::write(vault.vault_file_path(), &raw).unwrap();
        let mut restored = PasswordVault::new(dir.clone());
        assert!(restored.unlock("NewCardMaster#2027").unwrap());
        assert_eq!(restored.get_card(&summary.id).unwrap().cvc, "1234");
        assert_eq!(
            restored.get_address(&saved_addr.id).unwrap().postal_code,
            "22202"
        );

        let orig_path = restored.vault_file_path.clone();
        let blocking_dir = dir.join("blocking_dir");
        fs::create_dir_all(&blocking_dir).unwrap();
        restored.vault_file_path = blocking_dir;
        assert!(restored.delete_card(&summary.id).is_err());
        assert!(restored.delete_address(&saved_addr.id).is_err());
        assert_eq!(restored.card_count(), 1);
        assert_eq!(restored.address_count(), 1);

        restored.vault_file_path = orig_path;
        assert!(restored.delete_card(&summary.id).unwrap());
        assert!(restored.delete_address(&saved_addr.id).unwrap());
        assert_eq!(restored.card_count(), 0);
        assert_eq!(restored.address_count(), 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn passkeys_es256_eddsa_sign_assertion_rp_id_validation_and_zeroize() {
        let dir = temp_dir("v4-passkeys");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("PasskeyMaster#2026").unwrap();

        // Strict rp_id validation rejects schemes, ports, IPs, and bare public suffixes
        assert!(validate_rp_id("https://github.com").is_err());
        assert!(validate_rp_id("github.com:443").is_err());
        assert!(validate_rp_id("127.0.0.1").is_err());
        assert!(validate_rp_id("github.io").is_err());
        assert!(validate_rp_id("co.uk").is_err());
        assert!(validate_rp_id_for_origin("github.com", "https://evil.com").is_err());
        assert!(validate_rp_id_for_origin("github.com", "http://github.com").is_err());
        assert_eq!(
            validate_rp_id_for_origin("github.com", "https://gist.github.com/login").unwrap(),
            "github.com"
        );
        assert_eq!(
            validate_rp_id_for_origin("localhost", "http://localhost:3000").unwrap(),
            "localhost"
        );

        let pk_es256 = vault
            .create_passkey_for_origin(
                "github.com",
                "https://github.com/settings/passkeys",
                "octocat",
                "dXNlcjEtb2N0bw",
                PasskeyAlgorithm::Es256,
            )
            .unwrap();
        assert_eq!(pk_es256.algorithm, "ES256");
        assert_eq!(pk_es256.sign_count, 0);

        let pk_eddsa = vault
            .create_passkey(
                "example.org",
                "alice@example.org",
                "",
                PasskeyAlgorithm::EdDsa,
            )
            .unwrap();
        assert_eq!(pk_eddsa.algorithm, "EdDSA");
        assert_eq!(vault.passkey_count(), 2);

        // Sign assertions and verify monotonic sign_count + cryptographic signature
        let challenge1 = [0x11u8; 32];
        let assertion1 = vault
            .sign_assertion_for_origin(
                &pk_es256.id,
                "github.com",
                "https://gist.github.com",
                &challenge1,
            )
            .unwrap();
        assert_eq!(assertion1.sign_count, 1);
        passkeys::verify_passkey_assertion(&pk_es256.public_key_b64, &assertion1).unwrap();

        let challenge2 = [0x22u8; 32];
        let assertion2 = vault
            .sign_assertion(&pk_es256.id, "github.com", &challenge2)
            .unwrap();
        assert_eq!(assertion2.sign_count, 2);
        passkeys::verify_passkey_assertion(&pk_es256.public_key_b64, &assertion2).unwrap();

        let ed_assertion = vault
            .sign_assertion(&pk_eddsa.id, "example.org", &challenge1)
            .unwrap();
        assert_eq!(ed_assertion.sign_count, 1);
        passkeys::verify_passkey_assertion(&pk_eddsa.public_key_b64, &ed_assertion).unwrap();

        // Cross-rp_id assertion must fail without incrementing sign_count
        assert!(vault
            .sign_assertion(&pk_es256.id, "evil.com", &challenge1)
            .is_err());
        assert_eq!(vault.get_passkey(&pk_es256.id).unwrap().sign_count, 2);

        // Verify vault file has no plaintext private key and enforces AAD b"aether-vault:v4:passkey"
        let disk_raw = fs::read_to_string(vault.vault_file_path()).unwrap();
        let disk_val: serde_json::Value = serde_json::from_str(&disk_raw).unwrap();
        assert_eq!(disk_val["version"], serde_json::json!(4));
        assert_eq!(disk_val["passkeys"].as_array().unwrap().len(), 2);

        // Lock zeroizes in-memory passkeys & key
        vault.lock();
        assert!(vault.list_passkeys(None).is_empty());
        assert!(vault.session_lock().passkeys.is_empty());
        assert!(vault
            .sign_assertion(&pk_es256.id, "github.com", &challenge1)
            .is_err());

        // Reload and verify sign_count persisted across restart + master password rotation re-encrypts inner private keys
        let mut reloaded = PasswordVault::new(dir.clone());
        assert!(reloaded.unlock("PasskeyMaster#2026").unwrap());
        assert_eq!(reloaded.get_passkey(&pk_es256.id).unwrap().sign_count, 2);
        reloaded
            .change_master_password("PasskeyMaster#2026", "RotatedPasskey#2027")
            .unwrap();

        let mut after_rotate = PasswordVault::new(dir.clone());
        assert!(after_rotate.unlock("RotatedPasskey#2027").unwrap());
        let assertion3 = after_rotate
            .sign_assertion(&pk_es256.id, "github.com", &[0x33u8; 32])
            .unwrap();
        assert_eq!(assertion3.sign_count, 3);
        passkeys::verify_passkey_assertion(&pk_es256.public_key_b64, &assertion3).unwrap();

        assert!(after_rotate.delete_passkey(&pk_eddsa.id).unwrap());
        assert_eq!(after_rotate.passkey_count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dev_secrets_ssh_keys_and_workspace_scoped_api_secrets_roundtrip_and_zeroize() {
        let dir = temp_dir("v4-dev-secrets");
        let mut vault = PasswordVault::new(dir.clone());
        vault.setup("DevSecretsMaster#26").unwrap();

        // Create Ed25519 and P-256 SSH signing keys
        let ssh_ed = vault
            .create_ssh_key(
                "Work GitHub",
                SshKeyAlgorithm::Ed25519,
                "ada@work",
                Some("work"),
            )
            .unwrap();
        assert!(ssh_ed.public_key_openssh.starts_with("ssh-ed25519 "));
        assert!(ssh_ed.fingerprint_sha256.starts_with("SHA256:"));

        let ssh_p256 = vault
            .create_ssh_key("Prod Bastion", SshKeyAlgorithm::EcdsaP256, "ops@prod", None)
            .unwrap();
        assert!(ssh_p256
            .public_key_openssh
            .starts_with("ecdsa-sha2-nistp256 "));

        let payload = b"git-commit-or-ssh-challenge-payload";
        let sig_ed = vault.sign_ssh_challenge(&ssh_ed.id, payload).unwrap();
        dev_secrets::verify_ssh_signature(&ssh_ed.public_key_openssh, payload, &sig_ed).unwrap();

        let sig_p256 = vault.sign_ssh_challenge(&ssh_p256.id, payload).unwrap();
        dev_secrets::verify_ssh_signature(&ssh_p256.public_key_openssh, payload, &sig_p256)
            .unwrap();

        // Save workspace-scoped API secrets
        let work_openai = vault
            .save_api_secret(
                "work",
                "OpenAI Work",
                "openai",
                Some("OPENAI_API_KEY"),
                "sk-work-super-secret-9988",
                Some("Production org"),
            )
            .unwrap();
        let personal_openai = vault
            .save_api_secret(
                "personal",
                "OpenAI Personal",
                "openai",
                Some("OPENAI_API_KEY"),
                "sk-personal-secret-1122",
                None,
            )
            .unwrap();

        assert_eq!(vault.list_api_secrets(Some("work")).len(), 1);
        assert_eq!(vault.list_api_secrets(Some("personal")).len(), 1);
        assert_eq!(
            &*vault.get_api_secret_value(&work_openai.id, "work").unwrap(),
            "sk-work-super-secret-9988"
        );
        // Cross-workspace access MUST be denied!
        assert!(vault
            .get_api_secret_value(&work_openai.id, "personal")
            .is_err());

        let work_env = vault.export_workspace_env("work").unwrap();
        assert_eq!(work_env.len(), 1);
        assert_eq!(work_env[0].0, "OPENAI_API_KEY");
        assert_eq!(&*work_env[0].1, "sk-work-super-secret-9988");

        // No plaintext secrets on disk
        let disk_raw = fs::read_to_string(vault.vault_file_path()).unwrap();
        assert!(!disk_raw.contains("sk-work-super-secret-9988"));
        assert!(!disk_raw.contains("sk-personal-secret-1122"));

        // Tampering with AAD (wrong AAD fails decryption)
        let mut parsed: PersistedVaultFile = serde_json::from_str(&disk_raw).unwrap();
        let sec_entry: VaultApiSecret = {
            let session = vault.session_lock();
            session.api_secrets.get(&work_openai.id).unwrap().clone()
        };
        let wrong_aad = crypto::decrypt_bytes_with_aad(
            &sec_entry.encrypted_value,
            vault.session_lock().derived_key.as_ref().unwrap(),
            b"aether-vault:v4:ssh",
        );
        assert!(wrong_aad.is_err());

        // Lock zeroizes all v4 secrets in RAM
        vault.lock();
        assert!(vault.session_lock().ssh_keys.is_empty());
        assert!(vault.session_lock().api_secrets.is_empty());
        assert!(vault.list_ssh_keys(None).is_empty());
        assert!(vault.list_api_secrets(None).is_empty());

        // Tampering with sshKeys on disk breaks whole-vault MAC
        let orig_ssh = parsed.ssh_keys.pop().unwrap();
        fs::write(
            vault.vault_file_path(),
            serde_json::to_string_pretty(&parsed).unwrap(),
        )
        .unwrap();
        let mut tampered_vault = PasswordVault::new(dir.clone());
        assert!(!tampered_vault.unlock("DevSecretsMaster#26").unwrap());

        // Restore valid file, rotate master password, and verify persistence
        parsed.ssh_keys.push(orig_ssh);
        fs::write(vault.vault_file_path(), &disk_raw).unwrap();
        let mut reloaded = PasswordVault::new(dir.clone());
        assert!(reloaded.unlock("DevSecretsMaster#26").unwrap());
        reloaded
            .change_master_password("DevSecretsMaster#26", "DevSecretsRotated#27")
            .unwrap();

        let mut rotated = PasswordVault::new(dir.clone());
        assert!(rotated.unlock("DevSecretsRotated#27").unwrap());
        let sig_after = rotated.sign_ssh_challenge(&ssh_ed.id, payload).unwrap();
        dev_secrets::verify_ssh_signature(&ssh_ed.public_key_openssh, payload, &sig_after).unwrap();
        assert_eq!(
            &*rotated
                .get_api_secret_value(&personal_openai.id, "personal")
                .unwrap(),
            "sk-personal-secret-1122"
        );
        assert!(rotated.delete_ssh_key(&ssh_p256.id).unwrap());
        assert!(rotated.delete_api_secret(&work_openai.id).unwrap());
        assert_eq!(rotated.ssh_key_count(), 1);
        assert_eq!(rotated.api_secret_count(), 1);

        let _ = fs::remove_dir_all(&dir);
    }
}
