use std::collections::HashMap;
use std::fs;
use std::time::{Duration, Instant};

use zeroize::Zeroize;

use super::{sample_entry, temp_dir};
use crate::crypto::{
    self, derive_key, persist_vault_atomic, random_salt, KdfMeta, PersistedVaultFile, KEY_LEN,
    SCRYPT_LOG_N, SCRYPT_P, SCRYPT_R, VAULT_VERSION,
};
use crate::{PasswordVault, VaultEntry};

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
        favorite: false,
        tags: Vec::new(),
        category: None,
    };
    let entry_json = serde_json::to_vec(&entry).unwrap();
    let v1_persisted = PersistedVaultFile {
        version: 1,
        kdf,
        verifier: crypto::encrypt_bytes_with_aad(b"aether-vault-v2-verified", &key, b"").unwrap(),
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
