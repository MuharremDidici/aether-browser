//! RFC 6238 TOTP generation, OS CSPRNG password generator, and vault password health analyzer.

use std::collections::HashMap;

use rand::rngs::OsRng;
use rand::RngCore;
use zeroize::Zeroize;

use aether_core::models::{TotpCode, VaultEntry, VaultHealthReport};

pub(crate) const OLD_PASSWORD_DAYS_MS: u64 = 180 * 24 * 60 * 60 * 1000;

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

/// Generates an RFC 6238 SHA-1 6-digit TOTP code (30s period) from a Base32 secret.
pub(crate) fn generate_totp(secret_base32: &str, now_secs: u64) -> Result<TotpCode, String> {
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
pub(crate) fn generate_password(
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

/// Analyzes password strength, reuse, age (>180d), and 2FA coverage across the vault entries.
pub(crate) fn analyze_health_at(
    entries: &HashMap<String, VaultEntry>,
    is_unlocked: bool,
    now_ms: u64,
) -> VaultHealthReport {
    if !is_unlocked || entries.is_empty() {
        return VaultHealthReport {
            score: if is_unlocked { 100 } else { 0 },
            ..VaultHealthReport::default()
        };
    }

    let total = entries.len();
    let mut pw_groups: HashMap<&str, Vec<&str>> = HashMap::new();
    for entry in entries.values() {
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

    for entry in entries.values() {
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
    if let Some(parsed) = crate::parse_origin_strict(origin) {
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

use crate::crypto::sha1;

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
    use crate::tests::{sample_entry, temp_dir};
    use crate::PasswordVault;
    use aether_core::models::now_millis;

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

        let _ = std::fs::remove_dir_all(&dir);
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

        let _ = std::fs::remove_dir_all(&dir);
    }
}
