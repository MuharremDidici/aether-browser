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

mod auth;
mod cards_addresses;
mod crypto;
pub mod dev_secrets;
mod dev_secrets_store;
mod entries;
mod lockout;
pub mod passkeys;
mod passkeys_store;
mod totp;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use zeroize::Zeroize;
pub use zeroize::Zeroizing;

use aether_core::models::VaultStatus;
pub use aether_core::models::{
    VaultAddress, VaultCard, VaultCardSummary, VaultEntry, VaultEntrySummary,
};
#[cfg(test)]
use aether_core::net::PUBLIC_SUFFIXES;
use aether_core::net::{host_matches_suffix, registrable_domain};

pub use crypto::KdfMeta;
use crypto::{
    build_persisted_vault_v4, persist_vault_atomic, zeroize_addresses_map, zeroize_cards_map,
    zeroize_entries_map, PersistedVaultFile, VaultSnapshotRef, KEY_LEN, VAULT_VERSION,
    VAULT_VERSION_V4,
};
use dev_secrets::{zeroize_api_secrets_map, zeroize_ssh_keys_map};
pub use dev_secrets::{
    SshKeyAlgorithm, SshSignature, VaultApiSecret, VaultApiSecretSummary, VaultSshKey,
    VaultSshKeySummary,
};
use passkeys::zeroize_passkeys_map;
pub use passkeys::{PasskeyAlgorithm, PasskeyAssertion, VaultPasskeyEntry, VaultPasskeySummary};

pub(crate) const DEFAULT_AUTO_LOCK_MINUTES: u32 = 15;

pub(crate) struct VaultSession {
    pub(crate) derived_key: Option<Zeroizing<[u8; KEY_LEN]>>,
    pub(crate) entries: HashMap<String, VaultEntry>,
    pub(crate) cards: HashMap<String, VaultCard>,
    pub(crate) addresses: HashMap<String, VaultAddress>,
    pub(crate) passkeys: HashMap<String, VaultPasskeyEntry>,
    pub(crate) ssh_keys: HashMap<String, VaultSshKey>,
    pub(crate) api_secrets: HashMap<String, VaultApiSecret>,
    pub(crate) last_activity_ms: u64,
    pub(crate) last_activity_mono: Option<Instant>,
    pub(crate) last_activity_wall: Option<SystemTime>,
}

impl Drop for VaultSession {
    fn drop(&mut self) {
        self.lock_and_zeroize();
    }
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

    pub(crate) fn check_unlocked(&mut self, auto_lock_minutes: u32) -> bool {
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
    pub(crate) vault_file_path: PathBuf,
    pub(crate) auto_lock_minutes: u32,
    pub(crate) initialized: bool,
    pub(crate) load_error: Option<String>,
    pub(crate) persisted: Option<PersistedVaultFile>,
    session: Mutex<VaultSession>,
    pub(crate) failed_attempts: u32,
    pub(crate) locked_until_ms: Option<u64>,
    pub(crate) last_attempt_ms: Option<u64>,
    pub(crate) lockout_recorded_mono: Option<Instant>,
    pub(crate) lockout_backoff_ms: u64,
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

    pub(crate) fn session_lock(&self) -> MutexGuard<'_, VaultSession> {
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
        let cards_count = if unlocked {
            session.cards.len()
        } else {
            self.persisted.as_ref().map(|p| p.cards.len()).unwrap_or(0)
        };
        let addresses_count = if unlocked {
            session.addresses.len()
        } else {
            self.persisted
                .as_ref()
                .map(|p| p.addresses.len())
                .unwrap_or(0)
        };
        let passkeys_count = if unlocked {
            session.passkeys.len()
        } else {
            self.persisted
                .as_ref()
                .map(|p| p.passkeys.len())
                .unwrap_or(0)
        };
        let notes_count = if unlocked {
            Some(
                session
                    .entries
                    .values()
                    .filter(|e| e.category.as_deref() == Some("note"))
                    .count(),
            )
        } else {
            None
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
            protection_mode: None,
            has_master_password: None,
            require_verify_on_reveal: None,
            cards_count: Some(cards_count),
            addresses_count: Some(addresses_count),
            passkeys_count: Some(passkeys_count),
            notes_count,
        }
    }

    /// Locks the vault immediately and zeroizes derived key AND all plaintext entry secrets in RAM.
    pub fn lock(&mut self) {
        self.session_lock().lock_and_zeroize();
    }

    pub fn vault_file_path(&self) -> &Path {
        &self.vault_file_path
    }

    pub(crate) fn load_persisted_header(&mut self) {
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

    pub(crate) fn persist_staged_snapshot(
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

    pub(crate) fn persist_staged_entries(
        &mut self,
        staged: &HashMap<String, VaultEntry>,
    ) -> Result<(), String> {
        self.persist_staged_snapshot(Some(staged), None, None, None, None, None)
    }

    pub(crate) fn persist_staged_cards(
        &mut self,
        staged_cards: &HashMap<String, VaultCard>,
    ) -> Result<(), String> {
        self.persist_staged_snapshot(None, Some(staged_cards), None, None, None, None)
    }

    pub(crate) fn persist_staged_addresses(
        &mut self,
        staged_addresses: &HashMap<String, VaultAddress>,
    ) -> Result<(), String> {
        self.persist_staged_snapshot(None, None, Some(staged_addresses), None, None, None)
    }
}

/// Generates a 256-bit (32-byte) OS CSPRNG token formatted as 64 lowercase hex characters
/// inside a `Zeroizing<String>`.
pub fn generate_hex_token_256() -> Zeroizing<String> {
    use rand::RngCore;
    let mut bytes = Zeroizing::new([0u8; 32]);
    rand::rngs::OsRng.fill_bytes(&mut *bytes);
    let mut out = Zeroizing::new(String::with_capacity(64));
    for b in bytes.iter() {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Zeroizes a heap-allocated `String` in place.
pub fn zeroize_string(s: &mut String) {
    s.zeroize();
}

/// Zeroizes a slice of UTF-16 code units in place.
pub fn zeroize_u16_slice(buf: &mut [u16]) {
    buf.zeroize();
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
pub(crate) mod tests;

#[cfg(test)]
mod public_suffix_tests {
    use super::{origins_match, origins_match_exact, PUBLIC_SUFFIXES};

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
}
