use std::fs;
use std::time::Instant;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;

use super::{sample_entry, temp_dir};
use crate::crypto::{self, compute_lockout_mac, PersistedVaultFile};
use crate::lockout::LOCKOUT_THRESHOLD;
use crate::PasswordVault;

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
fn recovery_key_roundtrip_raw_setup_rekey_notes_and_reset_wipes_device_key() {
    let dir = temp_dir("tier3-core");
    let mut vault = PasswordVault::new(dir.clone());
    let (raw_key, _, _) = PasswordVault::generate_random_key_and_kdf();

    let rk = PasswordVault::format_recovery_key(&raw_key);
    assert!(rk.starts_with("AETH-"));
    let parsed = PasswordVault::parse_recovery_key(&rk).unwrap();
    assert_eq!(*parsed, *raw_key);
    assert_eq!(
        *PasswordVault::parse_recovery_key(&rk.to_ascii_lowercase().replace('-', " ")).unwrap(),
        *raw_key
    );
    assert!(PasswordVault::parse_recovery_key("AETH-BAD").is_err());
    assert!(PasswordVault::parse_recovery_key(&format!("{rk}=")).is_err());

    assert!(vault.setup_with_raw_key(&raw_key).unwrap());
    assert!(vault.is_unlocked());

    // Save note with empty origin/username/password + tagged/favorited login
    let mut note = sample_entry("Wi-Fi Note", "", "", "");
    note.category = Some("note".into());
    note.notes = Some("Guest network passcode".into());
    note.favorite = true;
    note.tags = vec![" home ".into(), "Home".into(), "network".into()];
    let saved_note = vault.save(note).unwrap();
    assert_eq!(saved_note.category.as_deref(), Some("note"));
    assert!(saved_note.favorite);
    assert_eq!(saved_note.tags, vec!["home", "network"]);

    let mut login = sample_entry("GitHub", "https://github.com", "octo", "X9!kL2#mQ8$vP4&wR7");
    login.favorite = true;
    login.tags = vec!["dev".into()];
    let saved_login = vault.save(login).unwrap();

    // Notes excluded from origin-filtered list, list_exact, and HIBP hashes
    assert_eq!(vault.list(None).len(), 2);
    assert!(vault.list(Some("https://github.com")).len() == 1);
    assert_eq!(vault.list_exact("https://github.com").len(), 1);
    let hashes = vault.entry_password_sha1_hashes().unwrap();
    assert_eq!(hashes.len(), 1);
    assert_eq!(hashes[0].0, saved_login.id);
    assert_eq!(vault.status().notes_count, Some(1));

    // Re-key non-destructively preserves both login and note
    let (new_key, _, kdf2) = PasswordVault::generate_random_key_and_kdf();
    vault.rekey_to_new_key(new_key.clone(), kdf2).unwrap();
    vault.lock();
    assert!(!vault.unlock_with_derived_key(&raw_key).unwrap());
    assert!(vault.unlock_with_derived_key(&new_key).unwrap());
    assert_eq!(
        vault.get(&saved_note.id).unwrap().notes.as_deref(),
        Some("Guest network passcode")
    );
    assert_eq!(
        vault.get(&saved_login.id).unwrap().password,
        "X9!kL2#mQ8$vP4&wR7"
    );

    // reset_vault wipes vault.devicekey.json alongside vault.hello.json
    let dk_path = dir.join("vault.devicekey.json");
    fs::write(&dk_path, b"{\"version\":1}").unwrap();
    assert!(dk_path.exists());
    assert!(vault.reset_vault("BrandNewMaster#2026").unwrap());
    assert!(!dk_path.exists());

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
