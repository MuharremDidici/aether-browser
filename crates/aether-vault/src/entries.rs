//! Password vault entry CRUD, batch import deduplication, breach-hash export,
//! RFC 6238 TOTP generation, CSPRNG password generation, and health analysis.

use std::collections::HashSet;
use std::time::{Instant, SystemTime};

use uuid::Uuid;
use zeroize::Zeroize;

use aether_core::models::{now_millis, TotpCode, VaultEntry, VaultEntrySummary, VaultHealthReport};

use crate::crypto::{sha1_upper_hex, zeroize_entries_map, zeroize_entry};
use crate::{origins_match, origins_match_exact, parse_origin_strict, totp, PasswordVault};

const TOUCH_LAST_USED_THROTTLE_MS: u64 = 60_000;

impl PasswordVault {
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
                Some(t) => {
                    entry.category.as_deref() != Some("note") && origins_match(&entry.origin, t)
                }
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
            .filter(|entry| {
                entry.category.as_deref() != Some("note")
                    && origins_match_exact(&entry.origin, target)
            })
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
            entry.category = match entry
                .category
                .as_deref()
                .map(|s| s.trim().to_ascii_lowercase())
                .as_deref()
            {
                Some("note") => Some("note".to_string()),
                Some("login") => Some("login".to_string()),
                _ => None,
            };
            let mut seen_tags = HashSet::new();
            let mut cleaned_tags = Vec::new();
            for raw_tag in entry.tags.drain(..) {
                let t = raw_tag.trim();
                if !t.is_empty() && t.chars().count() <= 40 {
                    let key = t.to_ascii_lowercase();
                    if seen_tags.insert(key) {
                        cleaned_tags.push(t.to_string());
                        if cleaned_tags.len() >= 32 {
                            break;
                        }
                    }
                }
            }
            entry.tags = cleaned_tags;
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
            if entry.category.as_deref() == Some("note") || entry.password.is_empty() {
                continue;
            }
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

    /// Generates a cryptographically strong passphrase using an embedded 512+ word list
    /// with `OsRng` rejection sampling (`word_count` clamped to `3..=8`).
    pub fn generate_passphrase(
        &self,
        word_count: usize,
        separator: &str,
        capitalize: bool,
        include_number: bool,
    ) -> String {
        totp::generate_passphrase(word_count, separator, capitalize, include_number)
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
        // Key by exact host (not registrable domain) so distinct subdomains with different
        // accounts (e.g. `app.example.com` vs `admin.example.com`) are never collapsed.
        let default_port = if parsed.scheme == "https" { 443 } else { 80 };
        format!(
            "host:{}:{}:{}",
            parsed.scheme,
            parsed.port.unwrap_or(default_port),
            parsed.host
        )
    } else {
        format!("raw:{}", entry.origin)
    };
    (
        origin_key,
        entry.username.to_ascii_lowercase(),
        ZeroizingSecret(entry.password.clone()),
    )
}
