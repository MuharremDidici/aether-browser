//! Vault setup, unlock (password and pre-derived Hello key), master password rotation,
//! and transparent legacy vault format migration.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use zeroize::{Zeroize, Zeroizing};

use aether_core::models::now_millis;

use crate::crypto::{
    build_persisted_vault_v4, constant_time_eq, decrypt_bytes_with_aad,
    decrypt_persisted_vault_data_v4, derive_key, persist_vault_atomic, random_salt,
    validate_kdf_meta, verify_persisted_password, verify_v2_vault_mac, DecryptedVaultData, KdfMeta,
    VaultMacMatch, VaultSnapshotRef, KEY_LEN, SCRYPT_LOG_N, SCRYPT_P, SCRYPT_R, VAULT_VERSION,
};
use crate::dev_secrets::{
    reencrypt_api_secret_value, reencrypt_ssh_private_key, zeroize_api_secrets_map,
    zeroize_ssh_keys_map, VaultApiSecret, VaultSshKey,
};
use crate::passkeys::{reencrypt_passkey_private_key, zeroize_passkeys_map, VaultPasskeyEntry};
use crate::PasswordVault;

const HELLO_VERIFIER_PLAINTEXT: &[u8] = b"aether-vault-v2-verified";
const HELLO_VERIFIER_AAD: &[u8] = b"aether-vault:v2:verifier";

const MIN_MASTER_PASSWORD_LEN: usize = 10;

impl PasswordVault {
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

    /// Initializes a brand-new encrypted vault with a caller-supplied 32-byte OS CSPRNG key
    /// (used for `device-seamless` and `device-hello` passwordless protection modes).
    /// Keeps a valid `KdfMeta::new_scrypt(&salt)` header so `validate_kdf_meta` stays intact.
    pub fn setup_with_raw_key(&mut self, raw_key: &[u8; KEY_LEN]) -> Result<bool, String> {
        if self.initialized || self.vault_file_path.exists() {
            return Err(
                "Vault is already initialized. Unlock it or call reset_vault() explicitly."
                    .to_string(),
            );
        }
        let salt = random_salt();
        let key = Zeroizing::new(*raw_key);
        let empty_entries = HashMap::new();
        let empty_cards = HashMap::new();
        let empty_addresses = HashMap::new();
        let empty_passkeys = HashMap::new();
        let empty_ssh_keys = HashMap::new();
        let empty_api_secrets = HashMap::new();
        let persisted = build_persisted_vault_v4(
            VaultSnapshotRef {
                entries: &empty_entries,
                cards: &empty_cards,
                addresses: &empty_addresses,
                passkeys: &empty_passkeys,
                ssh_keys: &empty_ssh_keys,
                api_secrets: &empty_api_secrets,
            },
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

    /// Generates a fresh 32-byte OS CSPRNG vault key and matching salt + valid `KdfMeta`.
    pub fn generate_random_key_and_kdf() -> (Zeroizing<[u8; KEY_LEN]>, [u8; 32], KdfMeta) {
        use rand::RngCore;
        let mut raw_key = Zeroizing::new([0u8; KEY_LEN]);
        rand::rngs::OsRng.fill_bytes(&mut *raw_key);
        let salt = random_salt();
        let kdf = KdfMeta::new_scrypt(&salt);
        (raw_key, salt, kdf)
    }

    /// Derives a new vault key and fresh `KdfMeta` from a master password (min 10 chars).
    /// Useful for deriving scrypt keys off `vault.lock()` before calling `rekey_to_new_key`.
    pub fn derive_new_master_key(
        master_password: &str,
    ) -> Result<(Zeroizing<[u8; KEY_LEN]>, KdfMeta), String> {
        if !Self::has_valid_master_password_length(master_password) {
            return Err(format!(
                "Master password must be at least {MIN_MASTER_PASSWORD_LEN} characters"
            ));
        }
        let salt = random_salt();
        let key = derive_key(master_password, &salt, SCRYPT_LOG_N, SCRYPT_R, SCRYPT_P)?;
        Ok((key, KdfMeta::new_scrypt(&salt)))
    }

    /// Formats a 32-byte vault key as an RFC 4648 Base32 (no padding, uppercase, grouped in 4s)
    /// recovery key with `AETH-` prefix (52 Base32 chars across 13 groups of 4).
    pub fn format_recovery_key(key: &[u8; KEY_LEN]) -> String {
        let encoded = Zeroizing::new(crate::totp::encode_base32_nopad(key));
        let mut out = String::with_capacity(5 + encoded.len() + encoded.len() / 4);
        out.push_str("AETH");
        for chunk in encoded.as_bytes().chunks(4) {
            out.push('-');
            if let Ok(part) = std::str::from_utf8(chunk) {
                out.push_str(part);
            }
        }
        out
    }

    /// Parses a formatted `AETH-...` Base32 recovery key into its exact 32-byte vault key.
    /// Rejects malformed characters, padding, wrong length, or non-zero trailing padding bits.
    pub fn parse_recovery_key(input: &str) -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
        crate::totp::decode_recovery_key_base32(input)
    }

    /// Non-destructively re-keys an unlocked vault to `new_key` and `new_kdf`.
    /// Re-encrypts all v4 inner secrets (passkeys, SSH keys, API secrets), atomically persists
    /// the re-encrypted envelope BEFORE mutating in-memory session/key, and zeroizes old secrets.
    pub fn rekey_to_new_key(
        &mut self,
        new_key: Zeroizing<[u8; KEY_LEN]>,
        new_kdf: KdfMeta,
    ) -> Result<(), String> {
        validate_kdf_meta(&new_kdf)?;
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }
        let now_ms = now_millis();
        let (mut old_key, mut temp_data) = {
            let session = self.session_lock();
            let old = session
                .derived_key
                .as_ref()
                .ok_or_else(|| "Password vault is locked".to_string())?;
            (
                Zeroizing::new(**old),
                DecryptedVaultData {
                    entries: session.entries.clone(),
                    cards: session.cards.clone(),
                    addresses: session.addresses.clone(),
                    passkeys: session.passkeys.clone(),
                    ssh_keys: session.ssh_keys.clone(),
                    api_secrets: session.api_secrets.clone(),
                },
            )
        };

        let reenc_res = reencrypt_v4_inner_secrets(
            &mut temp_data.passkeys,
            &mut temp_data.ssh_keys,
            &mut temp_data.api_secrets,
            &old_key,
            &new_key,
        );
        old_key.zeroize();
        reenc_res?;

        let new_persisted = build_persisted_vault_v4(
            VaultSnapshotRef {
                entries: &temp_data.entries,
                cards: &temp_data.cards,
                addresses: &temp_data.addresses,
                passkeys: &temp_data.passkeys,
                ssh_keys: &temp_data.ssh_keys,
                api_secrets: &temp_data.api_secrets,
            },
            &new_key,
            new_kdf,
        )?;

        // Persist atomically BEFORE mutating in-memory session/key.
        persist_vault_atomic(&self.vault_file_path, &new_persisted)?;

        self.persisted = Some(new_persisted);
        self.initialized = true;
        self.load_error = None;
        {
            let mut session = self.session_lock();
            if let Some(mut old) = session.derived_key.take() {
                old.zeroize();
            }
            session.derived_key = Some(new_key);
            let mut old_pk = std::mem::replace(
                &mut session.passkeys,
                std::mem::take(&mut temp_data.passkeys),
            );
            let mut old_ssh = std::mem::replace(
                &mut session.ssh_keys,
                std::mem::take(&mut temp_data.ssh_keys),
            );
            let mut old_api = std::mem::replace(
                &mut session.api_secrets,
                std::mem::take(&mut temp_data.api_secrets),
            );
            zeroize_passkeys_map(&mut old_pk);
            zeroize_ssh_keys_map(&mut old_ssh);
            zeroize_api_secrets_map(&mut old_api);
            session.last_activity_ms = now_ms;
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
        }
        Ok(())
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
        self.clear_device_key_state();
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
        let empty_passkeys = HashMap::new();
        let empty_ssh_keys = HashMap::new();
        let empty_api_secrets = HashMap::new();
        let persisted = build_persisted_vault_v4(
            VaultSnapshotRef {
                entries: &empty_entries,
                cards: &empty_cards,
                addresses: &empty_addresses,
                passkeys: &empty_passkeys,
                ssh_keys: &empty_ssh_keys,
                api_secrets: &empty_api_secrets,
            },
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
        let kdf_needs_upgrade = persisted.kdf.log_n < SCRYPT_LOG_N
            || persisted.kdf.r != SCRYPT_R
            || persisted.kdf.p != SCRYPT_P;
        if mac_match != VaultMacMatch::Current || kdf_needs_upgrade {
            ensure_migration_backup(&self.vault_file_path)?;

            let needs_kdf_upgrade = mac_match == VaultMacMatch::LegacyV1NoMac || kdf_needs_upgrade;

            let (next_key, next_kdf) = if needs_kdf_upgrade {
                // Re-derive key with current hardened scrypt parameters (`SCRYPT_LOG_N`/`R`/`P`) and fresh salt.
                let new_salt = random_salt();
                let upgraded_key =
                    derive_key(master_password, &new_salt, SCRYPT_LOG_N, SCRYPT_R, SCRYPT_P)?;
                reencrypt_v4_inner_secrets(
                    &mut decrypted.passkeys,
                    &mut decrypted.ssh_keys,
                    &mut decrypted.api_secrets,
                    &active_key,
                    &upgraded_key,
                )?;
                (upgraded_key, KdfMeta::new_scrypt(&new_salt))
            } else {
                (active_key, persisted.kdf.clone())
            };

            let upgraded = build_persisted_vault_v4(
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
            )?;
            persist_vault_atomic(&self.vault_file_path, &upgraded)?;
            active_key = next_key;
            migrated_persisted = Some(upgraded);
        }

        self.lock();
        if let Some(upgraded) = migrated_persisted {
            self.persisted = Some(upgraded);
        }
        {
            let (
                decrypted_entries,
                decrypted_cards,
                decrypted_addresses,
                decrypted_passkeys,
                decrypted_ssh_keys,
                decrypted_api_secrets,
            ) = decrypted.take_all();
            let mut session = self.session_lock();
            session.derived_key = Some(active_key);
            session.entries = decrypted_entries;
            session.cards = decrypted_cards;
            session.addresses = decrypted_addresses;
            session.passkeys = decrypted_passkeys;
            session.ssh_keys = decrypted_ssh_keys;
            session.api_secrets = decrypted_api_secrets;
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
            ensure_migration_backup(&self.vault_file_path)?;
            let upgraded = build_persisted_vault_v4(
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
            )?;
            persist_vault_atomic(&self.vault_file_path, &upgraded)?;
            migrated_persisted = Some(upgraded);
        }

        self.lock();
        if let Some(upgraded) = migrated_persisted {
            self.persisted = Some(upgraded);
        }
        {
            let (
                decrypted_entries,
                decrypted_cards,
                decrypted_addresses,
                decrypted_passkeys,
                decrypted_ssh_keys,
                decrypted_api_secrets,
            ) = decrypted.take_all();
            let mut session = self.session_lock();
            session.derived_key = Some(Zeroizing::new(*derived_key));
            session.entries = decrypted_entries;
            session.cards = decrypted_cards;
            session.addresses = decrypted_addresses;
            session.passkeys = decrypted_passkeys;
            session.ssh_keys = decrypted_ssh_keys;
            session.api_secrets = decrypted_api_secrets;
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
            DecryptedVaultData {
                entries: session.entries.clone(),
                cards: session.cards.clone(),
                addresses: session.addresses.clone(),
                passkeys: session.passkeys.clone(),
                ssh_keys: session.ssh_keys.clone(),
                api_secrets: session.api_secrets.clone(),
            }
        } else {
            let is_v2 = persisted.version >= 2;
            decrypt_persisted_vault_data_v4(&persisted, &old_key, is_v2)?
        };

        let new_salt = random_salt();
        let new_key = derive_key(new_password, &new_salt, SCRYPT_LOG_N, SCRYPT_R, SCRYPT_P)?;

        reencrypt_v4_inner_secrets(
            &mut temp_data.passkeys,
            &mut temp_data.ssh_keys,
            &mut temp_data.api_secrets,
            &old_key,
            &new_key,
        )?;
        old_key.zeroize();

        let new_persisted = build_persisted_vault_v4(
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
        )?;

        // Persist BEFORE mutating in-memory key/persisted state so failures roll back cleanly.
        if mac_match != VaultMacMatch::Current {
            ensure_migration_backup(&self.vault_file_path)?;
        }
        persist_vault_atomic(&self.vault_file_path, &new_persisted)?;

        self.persisted = Some(new_persisted);
        if was_unlocked {
            let mut session = self.session_lock();
            if let Some(mut old) = session.derived_key.take() {
                old.zeroize();
            }
            session.derived_key = Some(new_key);
            let mut old_pk = std::mem::replace(
                &mut session.passkeys,
                std::mem::take(&mut temp_data.passkeys),
            );
            let mut old_ssh = std::mem::replace(
                &mut session.ssh_keys,
                std::mem::take(&mut temp_data.ssh_keys),
            );
            let mut old_api = std::mem::replace(
                &mut session.api_secrets,
                std::mem::take(&mut temp_data.api_secrets),
            );
            zeroize_passkeys_map(&mut old_pk);
            zeroize_ssh_keys_map(&mut old_ssh);
            zeroize_api_secrets_map(&mut old_api);
            session.last_activity_ms = now_ms;
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
        }
        // `temp_data` drops here and automatically zeroizes all remaining cloned collections.

        Ok(())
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
