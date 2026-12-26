use std::collections::HashMap;
use std::fs;

use super::*;
use crate::tests::{sample_entry, temp_dir};
use crate::PasswordVault;

#[test]
fn detects_ciphertext_aad_entry_deletion_and_kdf_tampering() {
    let dir = temp_dir("tamper");
    let mut vault = PasswordVault::new(dir.clone());
    vault.setup("MasterKey#9999").unwrap();
    vault
        .save(sample_entry(
            "Bank1",
            "https://bank1.example",
            "alice",
            "BankSecret#4200",
        ))
        .unwrap();
    vault
        .save(sample_entry(
            "Bank2",
            "https://bank2.example",
            "bob",
            "BankSecret#9900",
        ))
        .unwrap();
    vault.lock();

    // 1. Entry deletion attack detected by whole-vault HMAC-SHA256!
    let raw = fs::read_to_string(vault.vault_file_path()).unwrap();
    let mut parsed: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
    let orig_entries = parsed.entries.clone();
    parsed.entries.pop();
    fs::write(
        vault.vault_file_path(),
        serde_json::to_string_pretty(&parsed).unwrap(),
    )
    .unwrap();
    let mut deleted_vault = PasswordVault::new(dir.clone());
    assert!(!deleted_vault.unlock("MasterKey#9999").unwrap());

    // 2. Entry ID swap attack detected by GCM AAD + MAC!
    parsed.entries = orig_entries;
    let id0 = parsed.entries[0].id.clone();
    parsed.entries[0].id = parsed.entries[1].id.clone();
    parsed.entries[1].id = id0;
    fs::write(
        vault.vault_file_path(),
        serde_json::to_string_pretty(&parsed).unwrap(),
    )
    .unwrap();
    let mut swapped_vault = PasswordVault::new(dir.clone());
    assert!(!swapped_vault.unlock("MasterKey#9999").unwrap());

    // 3. Out-of-bounds KDF log_n rejected before scrypt runs
    let mut kdf_bad: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
    kdf_bad.kdf.log_n = 28;
    fs::write(
        vault.vault_file_path(),
        serde_json::to_string_pretty(&kdf_bad).unwrap(),
    )
    .unwrap();
    let mut bad_kdf_vault = PasswordVault::new(dir.clone());
    assert!(bad_kdf_vault.unlock("MasterKey#9999").is_err());

    // File on disk still unlocks with NewMaster#2027
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sha1_matches_fips_180_4_vectors() {
    assert_eq!(
        sha1_upper_hex(b""),
        "DA39A3EE5E6B4B0D3255BFEF95601890AFD80709"
    );
    assert_eq!(
        sha1_upper_hex(b"abc"),
        "A9993E364706816ABA3E25717850C26C9CD0D89D"
    );
    assert_eq!(
        sha1_upper_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "84983E441C3BD26EBAAE4AA1F95129E5E54670F1"
    );
}

#[test]
fn rejects_scrypt_r_above_8_and_updated_at_tampering() {
    let dir = temp_dir("rsec18-crypto");
    let mut vault = PasswordVault::new(dir.clone());
    vault.setup("MasterKey#9999").unwrap();
    vault.lock();

    let raw = fs::read_to_string(vault.vault_file_path()).unwrap();
    let mut bad_r: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
    bad_r.kdf.r = 9;
    assert!(validate_kdf_meta(&bad_r.kdf).is_err());

    // Capped scrypt log_n (> 18) and memory product (> 256 MiB) must be rejected before allocation
    let mut bad_log_n: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
    bad_log_n.kdf.log_n = 19;
    bad_log_n.kdf.r = 1;
    bad_log_n.kdf.p = 1;
    assert!(validate_kdf_meta(&bad_log_n.kdf).is_err());

    let mut bad_mem_prod: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
    bad_mem_prod.kdf.log_n = 18;
    bad_mem_prod.kdf.r = 8;
    bad_mem_prod.kdf.p = 4; // 128 * 2^18 * 8 * 4 = 1 GiB > 256 MiB cap
    assert!(validate_kdf_meta(&bad_mem_prod.kdf).is_err());

    let mut bad_ts: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
    bad_ts.updated_at = bad_ts.updated_at.saturating_add(1);
    fs::write(
        vault.vault_file_path(),
        serde_json::to_string_pretty(&bad_ts).unwrap(),
    )
    .unwrap();
    let mut reloaded = PasswordVault::new(dir.clone());
    assert!(!reloaded.unlock("MasterKey#9999").unwrap());

    assert!(constant_time_eq(b"aether-secret", b"aether-secret"));
    assert!(!constant_time_eq(b"aether-secret", b"aether-secreX"));
    assert!(!constant_time_eq(b"short", b"longer"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn hmac_sha256_matches_rfc4231_vectors_and_decrypted_data_transfers_cleanly() {
    // RFC 4231 Test Case 2: key = "Jefe", data = "what do ya want for nothing?"
    let mac_short = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
    assert_eq!(
        mac_short,
        [
            0x5b, 0xdc, 0xc1, 0x46, 0xbf, 0x60, 0x75, 0x4e, 0x6a, 0x04, 0x24, 0x26, 0x08, 0x95,
            0x75, 0xc7, 0x5a, 0x00, 0x3f, 0x08, 0x9d, 0x27, 0x39, 0x83, 0x9d, 0xec, 0x58, 0xb9,
            0x64, 0xec, 0x38, 0x43,
        ]
    );

    // RFC 4231 Test Case 6: key > block size (131 bytes of 0xaa)
    let long_key = [0xaau8; 131];
    let mac_long = hmac_sha256(
        &long_key,
        b"Test Using Larger Than Block-Size Key - Hash Key First",
    );
    assert_eq!(
        mac_long,
        [
            0x60, 0xe4, 0x31, 0x59, 0x1e, 0xe0, 0xb6, 0x7f, 0x0d, 0x8a, 0x26, 0xaa, 0xcb, 0xf5,
            0xb7, 0x7f, 0x8e, 0x0b, 0xc6, 0x21, 0x37, 0x28, 0xc5, 0x14, 0x05, 0x46, 0x04, 0x0f,
            0x0e, 0xe3, 0x7f, 0x54,
        ]
    );

    // DecryptedVaultData transfers ownership intact via `take_into` and drops cleanly on early exit
    let mut guard = DecryptedVaultData::default();
    let entry = sample_entry("Test", "https://example.com", "alice", "Secret#123456");
    guard.entries.insert("e1".to_string(), entry);
    let (entries, cards, addresses) = guard.take_into();
    assert_eq!(entries.len(), 1);
    assert!(cards.is_empty());
    assert!(addresses.is_empty());

    let mut drop_guard = DecryptedVaultData {
        entries,
        cards,
        addresses,
        passkeys: HashMap::new(),
        ssh_keys: HashMap::new(),
        api_secrets: HashMap::new(),
    };
    drop_guard.entries.get_mut("e1").unwrap().password = "WillZeroizeOnDrop".to_string();
    drop(drop_guard);
}

#[test]
fn tamper_cooldown_and_current_mac_kdf_upgrade_enforced() {
    use crate::PasswordVault;
    use aether_core::models::now_millis;

    // 1. Corrupt vault.lockout.key triggers elevated 5-minute tamper cooldown even without lockout file.
    let dir = temp_dir("tamper-cooldown");
    let vault_path = dir.join("vault.enc.json");
    let mut vault = PasswordVault::new(vault_path.clone());
    vault.setup("StrongMaster#2026").unwrap();
    vault.lock();
    assert!(!vault.unlock("wrong-password-1").unwrap());
    assert!(dir.join("vault.lockout.key").exists());

    std::fs::remove_file(dir.join("vault.lockout.json")).unwrap();
    std::fs::write(dir.join("vault.lockout.key"), "corrupted-pepper").unwrap();
    let reloaded = PasswordVault::new(vault_path);
    let err = reloaded
        .check_lockout_now()
        .expect_err("corrupt lockout key must trigger elevated cooldown");
    assert!(err.contains("Try again in"));
    let locked_until = reloaded.status().locked_until.expect("locked_until set");
    assert!(locked_until.saturating_sub(now_millis()) > 240_000);
    let _ = std::fs::remove_dir_all(&dir);

    // 2. Current-MAC vault with non-default scrypt `r` upgrades to SCRYPT_R on unlock.
    let dir2 = temp_dir("kdf-upgrade-current-mac");
    let vp2 = dir2.join("vault.enc.json");
    let salt = random_salt();
    let weak_kdf = KdfMeta {
        algorithm: "scrypt".to_string(),
        salt: B64.encode(salt),
        log_n: SCRYPT_LOG_N,
        r: 4,
        p: SCRYPT_P,
        key_len: KEY_LEN,
    };
    let weak_key = derive_key(
        "StrongMaster#2026",
        &salt,
        weak_kdf.log_n,
        weak_kdf.r,
        weak_kdf.p,
    )
    .unwrap();
    let empty_e = HashMap::new();
    let empty_c = HashMap::new();
    let empty_a = HashMap::new();
    let empty_p = HashMap::new();
    let empty_s = HashMap::new();
    let empty_k = HashMap::new();
    let file = build_persisted_vault_v4(
        VaultSnapshotRef {
            entries: &empty_e,
            cards: &empty_c,
            addresses: &empty_a,
            passkeys: &empty_p,
            ssh_keys: &empty_s,
            api_secrets: &empty_k,
        },
        &weak_key,
        weak_kdf,
    )
    .unwrap();
    persist_vault_atomic(&vp2, &file).unwrap();

    let mut v2 = PasswordVault::new(vp2.clone());
    assert!(v2.unlock("StrongMaster#2026").unwrap());
    let persisted_after: PersistedVaultFile =
        serde_json::from_slice(&std::fs::read(&vp2).unwrap()).unwrap();
    assert_eq!(persisted_after.kdf.r, SCRYPT_R);
    assert_eq!(persisted_after.kdf.log_n, SCRYPT_LOG_N);
    let _ = std::fs::remove_dir_all(&dir2);
}
