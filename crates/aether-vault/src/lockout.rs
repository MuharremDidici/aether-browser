//! Brute-force exponential backoff lockout state, DPAPI-sealed lockout pepper,
//! and Windows Hello metadata cleanup.

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use rand::RngCore;
use zeroize::{Zeroize, Zeroizing};

use aether_core::models::now_millis;

use crate::crypto::{compute_lockout_mac, compute_lockout_mac_legacy_v1, constant_time_eq};
use crate::PasswordVault;

pub(crate) const LOCKOUT_THRESHOLD: u32 = 5;
const BASE_LOCKOUT_MS: u64 = 30_000;
const MAX_LOCKOUT_MS: u64 = 3_600_000;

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

impl PasswordVault {
    fn lockout_mac_context(&self) -> String {
        self.persisted
            .as_ref()
            .map(|p| p.kdf.salt.clone())
            .unwrap_or_else(|| self.vault_file_path.to_string_lossy().into_owned())
    }

    pub(crate) fn check_lockout(&self, now_ms: u64, enforce_monotonic: bool) -> Result<(), String> {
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

    pub(crate) fn lockout_file_path(&self) -> PathBuf {
        match self.vault_file_path.parent() {
            Some(parent) => parent.join("vault.lockout.json"),
            None => PathBuf::from("vault.lockout.json"),
        }
    }

    pub(crate) fn lockout_pepper_path(&self) -> PathBuf {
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

    pub(crate) fn clear_lockout_pepper(&self) {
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

    fn device_key_file_path(&self) -> PathBuf {
        match self.vault_file_path.parent() {
            Some(parent) => parent.join("vault.devicekey.json"),
            None => PathBuf::from("vault.devicekey.json"),
        }
    }

    pub(crate) fn clear_hello_state(&self) {
        let path = self.hello_file_path();
        if let Ok(meta) = fs::metadata(&path) {
            let zeros = vec![0u8; meta.len().min(64 * 1024) as usize];
            if !zeros.is_empty() {
                let _ = fs::write(&path, &zeros);
            }
        }
        let _ = fs::remove_file(&path);
    }

    pub(crate) fn clear_device_key_state(&self) {
        let path = self.device_key_file_path();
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

    pub(crate) fn load_lockout_state(&mut self) {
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

    pub(crate) fn clear_lockout_state(&self) {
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

    pub(crate) fn record_failed_attempt(&mut self, now_ms: u64) {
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
}
