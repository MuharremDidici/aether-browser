//! Regression tests verifying 100% backwards compatibility for vaults and lockout files
//! created by Aether Browser v2.0.0 (v1), v2.0.0–v2.6.4 (pre-`07b3517` v2 MAC without
//! `updated_at`), v2.6.5–v2.6.7 (unsigned lockout), and v2.6.8–v2.9.2 (v1 salt-keyed
//! lockout MAC + v2 vault without `cards`/`addresses`).

use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use scrypt::{scrypt, Params as ScryptParams};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use aether_core::models::VaultEntry;
use aether_vault::PasswordVault;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aether-vault-compat-{name}-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK_LEN: usize = 64;
    let mut key_block = [0u8; BLOCK_LEN];
    if key.len() > BLOCK_LEN {
        let digest: [u8; 32] = Sha256::digest(key).into();
        key_block[..32].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; BLOCK_LEN];
    let mut opad = [0x5cu8; BLOCK_LEN];
    for i in 0..BLOCK_LEN {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_hash: [u8; 32] = inner.finalize().into();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    outer.finalize().into()
}

fn legacy_v1_lockout_mac(
    salt_b64: &str,
    failed_attempts: u32,
    locked_until_ms: Option<u64>,
    last_attempt_ms: Option<u64>,
) -> String {
    let mut msg = Vec::new();
    msg.extend_from_slice(b"aether-vault:lockout:v1:");
    msg.extend_from_slice(salt_b64.as_bytes());
    msg.push(0);
    msg.extend_from_slice(&failed_attempts.to_le_bytes());
    msg.extend_from_slice(&locked_until_ms.unwrap_or(0).to_le_bytes());
    msg.push(u8::from(locked_until_ms.is_some()));
    msg.extend_from_slice(&last_attempt_ms.unwrap_or(0).to_le_bytes());
    msg.push(u8::from(last_attempt_ms.is_some()));
    let key: [u8; 32] = Sha256::digest(salt_b64.as_bytes()).into();
    B64.encode(hmac_sha256(&key, &msg))
}

struct BuiltFixture {
    json: String,
    salt_b64: String,
    derived_key: [u8; 32],
}

/// Constructs an exact historical v2 `vault.enc.json` fixture:
/// - `include_updated_at_in_mac = false`: exact v2.0.0–v2.6.4 (pre-`07b3517`) format
/// - `include_updated_at_in_mac = true`: exact v2.6.5–v2.9.2 (`dfc7eba`) format (no `cards`/`addresses`)
fn build_historical_v2_vault(
    password: &str,
    salt: [u8; 32],
    log_n: u8,
    r: u32,
    p: u32,
    include_updated_at_in_mac: bool,
    entries: &[VaultEntry],
) -> BuiltFixture {
    let salt_b64 = B64.encode(salt);
    let key_len: usize = 32;
    let params = ScryptParams::new(log_n, r, p, key_len).unwrap();
    let mut key = [0u8; 32];
    scrypt(password.as_bytes(), &salt, &params, &mut key).unwrap();

    let cipher = Aes256Gcm::new_from_slice(&key).unwrap();
    let verifier_iv = [0x31u8; 12];
    let verifier_iv_b64 = B64.encode(verifier_iv);
    let verifier_ct = cipher
        .encrypt(
            Nonce::from_slice(&verifier_iv),
            Payload {
                msg: b"aether-vault-v2-verified",
                aad: b"aether-vault:v2:verifier",
            },
        )
        .unwrap();
    let verifier_ct_b64 = B64.encode(verifier_ct);

    let mut enc_entries = Vec::new();
    for (idx, entry) in entries.iter().enumerate() {
        let iv = [0x41u8 + idx as u8; 12];
        let aad = format!("aether-vault:v2:entry:{}", entry.id);
        let pt = serde_json::to_vec(entry).unwrap();
        let ct = cipher
            .encrypt(
                Nonce::from_slice(&iv),
                Payload {
                    msg: &pt,
                    aad: aad.as_bytes(),
                },
            )
            .unwrap();
        enc_entries.push((entry.id.clone(), B64.encode(iv), B64.encode(ct)));
    }
    enc_entries.sort_by(|a, b| a.0.cmp(&b.0));

    let version: u32 = 2;
    let updated_at: u64 = 1_796_984_933_483; // 2026-12-11 historical timestamp

    let mut subkey_hasher = Sha256::new();
    subkey_hasher.update(b"aether-vault-integrity-mac-key-v2");
    subkey_hasher.update(key);
    let mac_key: [u8; 32] = subkey_hasher.finalize().into();

    let mut msg = Vec::new();
    msg.extend_from_slice(&version.to_le_bytes());
    msg.extend_from_slice(b"scrypt");
    msg.push(0);
    msg.extend_from_slice(salt_b64.as_bytes());
    msg.push(log_n);
    msg.extend_from_slice(&r.to_le_bytes());
    msg.extend_from_slice(&p.to_le_bytes());
    msg.extend_from_slice(&(key_len as u64).to_le_bytes());
    if include_updated_at_in_mac {
        msg.extend_from_slice(&updated_at.to_le_bytes());
    }
    msg.extend_from_slice(verifier_iv_b64.as_bytes());
    msg.push(0);
    msg.extend_from_slice(verifier_ct_b64.as_bytes());
    msg.push(0);
    msg.extend_from_slice(&(enc_entries.len() as u64).to_le_bytes());
    for (id, iv_b64, ct_b64) in &enc_entries {
        msg.extend_from_slice(id.as_bytes());
        msg.push(0);
        msg.extend_from_slice(iv_b64.as_bytes());
        msg.push(0);
        msg.extend_from_slice(ct_b64.as_bytes());
        msg.push(0);
    }
    let integrity_mac = B64.encode(hmac_sha256(&mac_key, &msg));

    let entries_json: Vec<Value> = enc_entries
        .into_iter()
        .map(|(id, iv, ciphertext)| {
            json!({
                "id": id,
                "encrypted": {
                    "iv": iv,
                    "ciphertext": ciphertext
                }
            })
        })
        .collect();

    let json = serde_json::to_string_pretty(&json!({
        "version": version,
        "kdf": {
            "algorithm": "scrypt",
            "salt": salt_b64,
            "logN": log_n,
            "r": r,
            "p": p,
            "keyLen": key_len
        },
        "verifier": {
            "iv": verifier_iv_b64,
            "ciphertext": verifier_ct_b64
        },
        "entries": entries_json,
        "updatedAt": updated_at,
        "integrityMac": integrity_mac
    }))
    .unwrap();

    BuiltFixture {
        json,
        salt_b64,
        derived_key: key,
    }
}

fn sample_entries() -> Vec<VaultEntry> {
    vec![
        VaultEntry {
            id: "entry-github".into(),
            title: "GitHub".into(),
            origin: "https://github.com".into(),
            username: "octocat".into(),
            password: "OctoSecret!2026".into(),
            notes: Some("Recovery codes stored safely".into()),
            created_at: 1_796_000_000_000,
            updated_at: 1_796_984_933_483,
            last_used_at: Some(1_796_900_000_000),
            totp_secret: Some("JBSWY3DPEHPK3PXP".into()),
            password_updated_at: 1_796_000_000_000,
            favorite: false,
            tags: Vec::new(),
            category: None,
        },
        VaultEntry {
            id: "entry-mail".into(),
            title: "Fastmail".into(),
            origin: "https://app.fastmail.com".into(),
            username: "alice@example.com".into(),
            password: "MailPassword#99".into(),
            notes: None,
            created_at: 1_796_100_000_000,
            updated_at: 1_796_984_933_483,
            last_used_at: None,
            totp_secret: None,
            password_updated_at: 1_796_100_000_000,
            favorite: false,
            tags: Vec::new(),
            category: None,
        },
        VaultEntry {
            id: "entry-bank".into(),
            title: "Bank".into(),
            origin: "https://bank.example.com".into(),
            username: "customer-42".into(),
            password: "BankVault$7788".into(),
            notes: Some("PIN hint: none".into()),
            created_at: 1_796_200_000_000,
            updated_at: 1_796_984_933_483,
            last_used_at: None,
            totp_secret: Some("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".into()),
            password_updated_at: 1_796_200_000_000,
            favorite: false,
            tags: Vec::new(),
            category: None,
        },
    ]
}

#[test]
fn unlocks_pre_07b3517_v2_vault_creates_v2bak_and_upgrades_mac_preserving_all_entries() {
    let dir = temp_dir("pre-07b3517-v2");
    let vault_path = dir.join("vault.enc.json");
    let bak_path = dir.join("vault.enc.json.v2bak");

    let entries = sample_entries();
    // Exact historical v2.0.0–v2.6.4 format: version=2, logN=14, no updated_at in MAC, no cards/addresses
    let fixture = build_historical_v2_vault(
        "MyOriginalMaster#2026",
        [0x5Au8; 32],
        14,
        8,
        1,
        false,
        &entries,
    );
    fs::write(&vault_path, &fixture.json).unwrap();

    // 1. Entry deletion tampering is STILL rejected even on a legacy v2 vault
    {
        let mut tampered: Value = serde_json::from_str(&fixture.json).unwrap();
        tampered["entries"].as_array_mut().unwrap().pop();
        let tamper_dir = temp_dir("pre-07b3517-tamper");
        fs::write(
            tamper_dir.join("vault.enc.json"),
            serde_json::to_string_pretty(&tampered).unwrap(),
        )
        .unwrap();
        let mut v_tampered = PasswordVault::new(tamper_dir.clone());
        assert!(!v_tampered.unlock("MyOriginalMaster#2026").unwrap());
        let _ = fs::remove_dir_all(&tamper_dir);
    }

    // 2. Wrong password is rejected cleanly without writing a backup or modifying disk file
    let mut vault = PasswordVault::new(dir.clone());
    assert!(vault.status().initialized);
    assert!(!vault.unlock("WrongPassword#9999").unwrap());
    assert!(!bak_path.exists());
    assert_eq!(fs::read_to_string(&vault_path).unwrap(), fixture.json);

    // 3. Correct original master password unlocks, creates `.v2bak`, preserves every field, and upgrades MAC
    assert!(vault.unlock("MyOriginalMaster#2026").unwrap());
    assert!(vault.is_unlocked());
    assert_eq!(vault.status().failed_attempts, 0);
    assert_eq!(vault.list(None).len(), 3);

    let gh = vault.get("entry-github").expect("github entry preserved");
    assert_eq!(gh.password, "OctoSecret!2026");
    assert_eq!(gh.totp_secret.as_deref(), Some("JBSWY3DPEHPK3PXP"));
    assert_eq!(gh.notes.as_deref(), Some("Recovery codes stored safely"));
    assert_eq!(gh.last_used_at, Some(1_796_900_000_000));

    let mail = vault.get("entry-mail").expect("mail entry preserved");
    assert_eq!(mail.password, "MailPassword#99");
    let bank = vault.get("entry-bank").expect("bank entry preserved");
    assert_eq!(bank.password, "BankVault$7788");
    assert_eq!(
        bank.totp_secret.as_deref(),
        Some("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ")
    );

    // Safety backup must exist and match the exact original pre-migration file bytes
    assert!(bak_path.exists());
    assert_eq!(fs::read_to_string(&bak_path).unwrap(), fixture.json);

    // Upgraded vault on disk now binds `updatedAt` in `integrityMac`
    let upgraded_raw = fs::read_to_string(&vault_path).unwrap();
    assert_ne!(upgraded_raw, fixture.json);
    let mut upgraded_val: Value = serde_json::from_str(&upgraded_raw).unwrap();
    assert_eq!(upgraded_val["version"], json!(2));
    assert!(upgraded_val["integrityMac"].as_str().is_some());

    // Subsequent reload unlocks cleanly on the modern path and never clobbers `.v2bak`
    vault.lock();
    let mut reloaded = PasswordVault::new(dir.clone());
    assert!(reloaded.unlock("MyOriginalMaster#2026").unwrap());
    assert_eq!(
        reloaded.get("entry-github").unwrap().password,
        "OctoSecret!2026"
    );
    assert_eq!(fs::read_to_string(&bak_path).unwrap(), fixture.json);

    // Tampering with `updatedAt` on the upgraded vault is now rejected
    upgraded_val["updatedAt"] = json!(upgraded_val["updatedAt"].as_u64().unwrap() + 1);
    fs::write(
        &vault_path,
        serde_json::to_string_pretty(&upgraded_val).unwrap(),
    )
    .unwrap();
    let mut ts_tampered = PasswordVault::new(dir.clone());
    assert!(!ts_tampered.unlock("MyOriginalMaster#2026").unwrap());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pre_07b3517_v2_vault_upgrades_weak_kdf_and_supports_password_rotation_and_derived_key() {
    let entries = sample_entries();

    // A. Legacy v2 vault with non-standard r=4 upgrades KDF on unlock & rotates salt
    {
        let dir = temp_dir("pre-07b3517-kdf-upgrade");
        let fixture = build_historical_v2_vault(
            "WeakKdfMaster#2026",
            [0x61u8; 32],
            12,
            4,
            1,
            false,
            &entries,
        );
        fs::write(dir.join("vault.enc.json"), &fixture.json).unwrap();

        let mut vault = PasswordVault::new(dir.clone());
        assert!(vault.unlock("WeakKdfMaster#2026").unwrap());
        assert_eq!(vault.list(None).len(), 3);
        assert!(dir.join("vault.enc.json.v2bak").exists());

        let upgraded: Value =
            serde_json::from_str(&fs::read_to_string(dir.join("vault.enc.json")).unwrap()).unwrap();
        assert_eq!(upgraded["kdf"]["r"], json!(8));
        assert_ne!(upgraded["kdf"]["salt"], json!(fixture.salt_b64));
        let _ = fs::remove_dir_all(&dir);
    }

    // B. change_master_password works directly on a locked pre-07b3517 v2 vault
    {
        let dir = temp_dir("pre-07b3517-rotate");
        let fixture = build_historical_v2_vault(
            "OldLegacyMaster#26",
            [0x62u8; 32],
            12,
            8,
            1,
            false,
            &entries,
        );
        fs::write(dir.join("vault.enc.json"), &fixture.json).unwrap();

        let mut vault = PasswordVault::new(dir.clone());
        vault
            .change_master_password("OldLegacyMaster#26", "NewRotatedMaster#27")
            .unwrap();
        assert!(dir.join("vault.enc.json.v2bak").exists());

        let mut reloaded = PasswordVault::new(dir.clone());
        assert!(reloaded.unlock("NewRotatedMaster#27").unwrap());
        assert_eq!(
            reloaded.get("entry-bank").unwrap().password,
            "BankVault$7788"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    // C. unlock_with_derived_key (Windows Hello path) unlocks & upgrades pre-07b3517 v2 vault
    {
        let dir = temp_dir("pre-07b3517-hello-key");
        let fixture = build_historical_v2_vault(
            "HelloLegacyMaster#26",
            [0x63u8; 32],
            12,
            8,
            1,
            false,
            &entries,
        );
        fs::write(dir.join("vault.enc.json"), &fixture.json).unwrap();

        let mut vault = PasswordVault::new(dir.clone());
        assert!(vault.unlock_with_derived_key(&fixture.derived_key).unwrap());
        assert_eq!(
            vault.get("entry-github").unwrap().password,
            "OctoSecret!2026"
        );
        assert!(dir.join("vault.enc.json.v2bak").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn unlocks_v268_vault_with_legacy_v1_and_unsigned_lockout_files_without_false_lockout() {
    let entries = sample_entries();

    // 1. Exact v2.6.8 vault (MAC with updated_at, no cards/addresses) + legacy v1 lockout MAC (no vault.lockout.key)
    {
        let dir = temp_dir("v268-legacy-lockout-v1");
        let fixture = build_historical_v2_vault(
            "V268MasterPass#2026",
            [0x71u8; 32],
            12,
            8,
            1,
            true,
            &entries,
        );
        fs::write(dir.join("vault.enc.json"), &fixture.json).unwrap();

        let mac = legacy_v1_lockout_mac(&fixture.salt_b64, 2, None, Some(1_796_984_933_483));
        fs::write(
            dir.join("vault.lockout.json"),
            json!({
                "failedAttempts": 2,
                "lockedUntilMs": null,
                "lastAttemptMs": 1_796_984_933_483u64,
                "mac": mac
            })
            .to_string(),
        )
        .unwrap();

        let mut vault = PasswordVault::new(dir.clone());
        // Must NOT trigger false 5-attempt lockout; preserves real count (2) and migrates to v2 pepper
        assert_eq!(vault.status().failed_attempts, 2);
        assert!(vault.status().locked_until.is_none());
        assert!(dir.join("vault.lockout.key").exists());

        // Legitimate master password unlocks immediately on first try and clears lockout state
        assert!(vault.unlock("V268MasterPass#2026").unwrap());
        assert_eq!(vault.status().failed_attempts, 0);
        assert!(!dir.join("vault.lockout.json").exists());
        assert_eq!(vault.list(None).len(), 3);
        assert_eq!(
            vault.get("entry-github").unwrap().password,
            "OctoSecret!2026"
        );
        // Current-MAC v2.6.8 vault built with weak log_n=12 (< SCRYPT_LOG_N=17) creates `.v2bak`
        // and upgrades its KDF parameters transparently on unlock.
        assert!(dir.join("vault.enc.json.v2bak").exists());
        let upgraded: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join("vault.enc.json")).unwrap()).unwrap();
        assert_eq!(upgraded["kdf"]["logN"].as_u64(), Some(17));

        let _ = fs::remove_dir_all(&dir);
    }

    // 2. Legacy v2.6.8 lockout file with expired lockout window does NOT re-lock
    {
        let dir = temp_dir("v268-expired-lockout-v1");
        let fixture = build_historical_v2_vault(
            "V268ExpiredMaster#26",
            [0x72u8; 32],
            12,
            8,
            1,
            true,
            &entries,
        );
        fs::write(dir.join("vault.enc.json"), &fixture.json).unwrap();

        let mac = legacy_v1_lockout_mac(&fixture.salt_b64, 5, Some(1_000), Some(500));
        fs::write(
            dir.join("vault.lockout.json"),
            json!({
                "failedAttempts": 5,
                "lockedUntilMs": 1_000u64,
                "lastAttemptMs": 500u64,
                "mac": mac
            })
            .to_string(),
        )
        .unwrap();

        let mut vault = PasswordVault::new(dir.clone());
        assert_eq!(vault.status().failed_attempts, 5);
        assert!(vault.unlock("V268ExpiredMaster#26").unwrap());
        assert_eq!(vault.status().failed_attempts, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    // 3. Legacy v2.6.5–v2.6.7 unsigned lockout file (no `mac`, no `vault.lockout.key`, non-zero attempts)
    {
        let dir = temp_dir("v265-unsigned-lockout");
        let fixture = build_historical_v2_vault(
            "V265UnsignedMaster#26",
            [0x73u8; 32],
            12,
            8,
            1,
            true,
            &entries,
        );
        fs::write(dir.join("vault.enc.json"), &fixture.json).unwrap();
        fs::write(
            dir.join("vault.lockout.json"),
            r#"{"failedAttempts":3,"lockedUntilMs":null}"#,
        )
        .unwrap();

        let mut vault = PasswordVault::new(dir.clone());
        assert_eq!(vault.status().failed_attempts, 3);
        assert!(vault.status().locked_until.is_none());
        assert!(dir.join("vault.lockout.key").exists());
        assert!(vault.unlock("V265UnsignedMaster#26").unwrap());
        assert_eq!(vault.status().failed_attempts, 0);
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn fail_safe_lockout_persists_once_and_never_deadlocks_across_reloads() {
    let dir = temp_dir("lockout-no-infinite-loop");
    let mut vault = PasswordVault::new(dir.clone());
    vault.setup("RecoveryMaster#2026").unwrap();
    vault.lock();

    // Corrupt/tamper vault.lockout.json
    fs::write(
        dir.join("vault.lockout.json"),
        r#"{"failedAttempts":0,"lockedUntilMs":null,"mac":"corrupt-mac"}"#,
    )
    .unwrap();

    // First load triggers fail-safe 30s penalty and persists it with a valid v2 MAC
    let mut first = PasswordVault::new(dir.clone());
    assert_eq!(first.status().failed_attempts, 5);
    let first_until = first
        .status()
        .locked_until
        .expect("fail-safe lockout must set locked_until");
    assert!(first.unlock("RecoveryMaster#2026").is_err());

    // A subsequent reload (like ipc_vault.rs worker-thread `PasswordVault::new`) MUST preserve
    // the exact persisted `locked_until` deadline rather than resetting it to `now + 30s`!
    thread::sleep(Duration::from_millis(25));
    let mut second = PasswordVault::new(dir.clone());
    assert_eq!(second.status().locked_until, Some(first_until));

    // Once the 30s penalty expires, the reloaded vault unlocks cleanly and clears the lockout file
    assert!(second
        .unlock_at("RecoveryMaster#2026", first_until + 1_000)
        .unwrap());
    assert!(second.is_unlocked());
    assert_eq!(second.status().failed_attempts, 0);
    assert!(!dir.join("vault.lockout.json").exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn legacy_v1_vault_creates_v2bak_and_migrates_cleanly() {
    let dir = temp_dir("legacy-v1-v2bak");
    let vault_path = dir.join("vault.enc.json");
    let bak_path = dir.join("vault.enc.json.v2bak");

    let salt = [0x88u8; 32];
    let salt_b64 = B64.encode(salt);
    let params = ScryptParams::new(12, 8, 1, 32).unwrap();
    let mut key = [0u8; 32];
    scrypt(b"LegacyV1Master#2026", &salt, &params, &mut key).unwrap();
    let cipher = Aes256Gcm::new_from_slice(&key).unwrap();

    let v_iv = [0x12u8; 12];
    let v_ct = cipher
        .encrypt(
            Nonce::from_slice(&v_iv),
            Payload {
                msg: b"aether-vault-v2-verified",
                aad: b"",
            },
        )
        .unwrap();

    let entry = VaultEntry {
        id: "v1-item".into(),
        title: "Old V1 Site".into(),
        origin: "https://old.example.com".into(),
        username: "legacy-user".into(),
        password: "LegacyV1Password!42".into(),
        notes: Some("Keep me".into()),
        created_at: 1000,
        updated_at: 1000,
        last_used_at: None,
        totp_secret: Some("JBSWY3DPEHPK3PXP".into()),
        password_updated_at: 1000,
        favorite: false,
        tags: Vec::new(),
        category: None,
    };
    let e_iv = [0x13u8; 12];
    let e_ct = cipher
        .encrypt(
            Nonce::from_slice(&e_iv),
            Payload {
                msg: &serde_json::to_vec(&entry).unwrap(),
                aad: b"",
            },
        )
        .unwrap();

    let v1_json = serde_json::to_string_pretty(&json!({
        "version": 1,
        "kdf": {
            "algorithm": "scrypt",
            "salt": salt_b64,
            "logN": 12,
            "r": 8,
            "p": 1,
            "keyLen": 32
        },
        "verifier": {
            "iv": B64.encode(v_iv),
            "ciphertext": B64.encode(v_ct)
        },
        "entries": [{
            "id": "v1-item",
            "encrypted": {
                "iv": B64.encode(e_iv),
                "ciphertext": B64.encode(e_ct)
            }
        }],
        "updatedAt": 1000
    }))
    .unwrap();
    fs::write(&vault_path, &v1_json).unwrap();

    let mut vault = PasswordVault::new(dir.clone());
    assert!(vault.unlock("LegacyV1Master#2026").unwrap());
    let loaded = vault.get("v1-item").expect("v1 entry preserved");
    assert_eq!(loaded.password, "LegacyV1Password!42");
    assert_eq!(loaded.totp_secret.as_deref(), Some("JBSWY3DPEHPK3PXP"));
    assert!(bak_path.exists());
    assert_eq!(fs::read_to_string(&bak_path).unwrap(), v1_json);

    let upgraded: Value = serde_json::from_str(&fs::read_to_string(&vault_path).unwrap()).unwrap();
    assert_eq!(upgraded["version"], json!(2));
    assert!(upgraded["integrityMac"].as_str().is_some());

    let _ = fs::remove_dir_all(&dir);
}
