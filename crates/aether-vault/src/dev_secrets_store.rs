//! `PasswordVault` persistence and signing methods for Vault v4 SSH keys and workspace API secrets.

use std::time::{Instant, SystemTime};

use zeroize::Zeroizing;

use aether_core::models::now_millis;

use crate::dev_secrets::{
    build_api_secret_entry, decrypt_api_secret_with_key, generate_ssh_key_entry,
    import_ssh_key_entry, normalize_workspace_scope, sign_ssh_with_key, zeroize_api_secret,
    zeroize_api_secrets_map, zeroize_ssh_key, zeroize_ssh_keys_map, ApiSecretInput,
    SshKeyAlgorithm, SshSignature, VaultApiSecretSummary, VaultSshKeySummary,
};
use crate::PasswordVault;

impl PasswordVault {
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

    /// Imports an unencrypted OpenSSH private key (`ssh-ed25519` / `ecdsa-sha2-nistp256`)
    /// or raw 32-byte base64/hex private key seed/scalar, sealed with `SSH_KEY_AAD`.
    pub fn import_ssh_key(
        &mut self,
        label: &str,
        private_key_material: &str,
        algorithm_hint: Option<SshKeyAlgorithm>,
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
            let entry = import_ssh_key_entry(
                label,
                private_key_material,
                algorithm_hint,
                comment,
                workspace_scope,
                key,
            )?;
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
