//! `PasswordVault` persistence and assertion signing methods for Vault v4 WebAuthn passkeys.

use std::time::{Instant, SystemTime};

use aether_core::models::now_millis;

use crate::passkeys::{
    generate_passkey_entry, sign_passkey_assertion_with_key, validate_rp_id,
    validate_rp_id_for_origin, zeroize_passkey, zeroize_passkeys_map, PasskeyAlgorithm,
    PasskeyAssertion, VaultPasskeyEntry, VaultPasskeySummary,
};
use crate::PasswordVault;

impl PasswordVault {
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
}
