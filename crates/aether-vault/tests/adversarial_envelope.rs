use std::fs;
use std::path::PathBuf;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use scrypt::{scrypt, Params as ScryptParams};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use aether_core::models::VaultEntry;
use aether_vault::{origins_match, origins_match_exact, PasswordVault};

struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn next_usize(&mut self, upper_exclusive: usize) -> usize {
        (self.next_u64() as usize) % upper_exclusive
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aether-vault-adv-{name}-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn load_corpus(target: &str) -> Vec<(String, Vec<u8>)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fuzz")
        .join("corpus")
        .join(target);
    let mut files: Vec<(String, Vec<u8>)> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("failed to read corpus dir {}: {e}", dir.display()))
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let path = entry.path();
            if path.is_file() {
                let name = path.file_name()?.to_string_lossy().into_owned();
                let bytes = fs::read(&path).ok()?;
                Some((name, bytes))
            } else {
                None
            }
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(
        !files.is_empty(),
        "corpus directory {} must contain seeds",
        dir.display()
    );
    files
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

/// Builds a valid v2 `vault.enc.json` payload with fast `logN = 12` scrypt params for
/// rapid deterministic property-based tamper/AAD/MAC regression testing.
fn build_fast_v2_vault_json(password: &str) -> String {
    let salt = [0x42u8; 32];
    let salt_b64 = B64.encode(salt);
    let log_n: u8 = 12;
    let r: u32 = 8;
    let p: u32 = 1;
    let key_len: usize = 32;

    let params = ScryptParams::new(log_n, r, p, key_len).unwrap();
    let mut key = [0u8; 32];
    scrypt(password.as_bytes(), &salt, &params, &mut key).unwrap();

    let cipher = Aes256Gcm::new_from_slice(&key).unwrap();

    let verifier_iv = [0x11u8; 12];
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

    let entry1 = VaultEntry {
        id: "entry-alpha".to_string(),
        title: "Alpha".to_string(),
        origin: "https://alpha.example".to_string(),
        username: "alice".to_string(),
        password: "AlphaPassword#1234".to_string(),
        notes: None,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        last_used_at: None,
        totp_secret: None,
        password_updated_at: 1_700_000_000_000,
        favorite: false,
        tags: Vec::new(),
        category: None,
    };
    let entry2 = VaultEntry {
        id: "entry-beta".to_string(),
        title: "Beta".to_string(),
        origin: "https://beta.example".to_string(),
        username: "bob".to_string(),
        password: "BetaPassword#5678".to_string(),
        notes: None,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        last_used_at: None,
        totp_secret: None,
        password_updated_at: 1_700_000_000_000,
        favorite: false,
        tags: Vec::new(),
        category: None,
    };

    let mut entries = Vec::new();
    for (idx, entry) in [&entry1, &entry2].into_iter().enumerate() {
        let iv = [0x21u8 + idx as u8; 12];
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
        entries.push((entry.id.clone(), B64.encode(iv), B64.encode(ct)));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let version: u32 = 2;
    let updated_at: u64 = 1_700_000_000_000;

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
    msg.extend_from_slice(&updated_at.to_le_bytes());
    msg.extend_from_slice(verifier_iv_b64.as_bytes());
    msg.push(0);
    msg.extend_from_slice(verifier_ct_b64.as_bytes());
    msg.push(0);
    msg.extend_from_slice(&(entries.len() as u64).to_le_bytes());
    for (id, iv_b64, ct_b64) in &entries {
        msg.extend_from_slice(id.as_bytes());
        msg.push(0);
        msg.extend_from_slice(iv_b64.as_bytes());
        msg.push(0);
        msg.extend_from_slice(ct_b64.as_bytes());
        msg.push(0);
    }
    let integrity_mac = B64.encode(hmac_sha256(&mac_key, &msg));

    let entries_json: Vec<Value> = entries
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

    serde_json::to_string_pretty(&json!({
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
    .unwrap()
}

#[test]
fn corpus_replay_fuzz_vault_envelope() {
    for (name, bytes) in load_corpus("fuzz_vault_envelope") {
        let dir = temp_dir("corpus");
        let (vault_bytes, lockout_bytes) = match bytes.windows(4).position(|w| w == b"\n---") {
            Some(pos) => (&bytes[..pos], Some(&bytes[pos + 4..])),
            None => (bytes.as_slice(), None),
        };
        fs::write(dir.join("vault.enc.json"), vault_bytes).unwrap();
        if let Some(lockout) = lockout_bytes {
            fs::write(dir.join("vault.lockout.json"), lockout).unwrap();
        }

        let mut vault = PasswordVault::new(dir.clone());
        let _ = vault.status();
        let res = vault.unlock_at("MasterKey#9999", 1_700_000_000_000);
        assert!(
            !matches!(res, Ok(true)),
            "adversarial corpus {name} must never unlock"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn kdf_dos_bounds_rejected_before_allocation() {
    let base_json = build_fast_v2_vault_json("MasterKey#9999");

    // Verify baseline unlocks first
    let dir_ok = temp_dir("baseline-ok");
    fs::write(dir_ok.join("vault.enc.json"), &base_json).unwrap();
    let mut vault_ok = PasswordVault::new(dir_ok.clone());
    assert!(vault_ok
        .unlock_at("MasterKey#9999", 1_700_000_000_000)
        .unwrap());
    assert_eq!(vault_ok.list(None).len(), 2);
    let _ = fs::remove_dir_all(&dir_ok);

    // Exhaustive KDF DoS parameter boundaries: logN > 18, logN < 12, r > 8, p > 4, mem > 256 MiB, short salt, bad keyLen
    let invalid_kdfs: Vec<(&str, Value)> = vec![
        (
            "log_n_too_low",
            json!({"algorithm":"scrypt","salt":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=","logN":11,"r":8,"p":1,"keyLen":32}),
        ),
        (
            "log_n_19",
            json!({"algorithm":"scrypt","salt":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=","logN":19,"r":1,"p":1,"keyLen":32}),
        ),
        (
            "log_n_28",
            json!({"algorithm":"scrypt","salt":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=","logN":28,"r":8,"p":1,"keyLen":32}),
        ),
        (
            "log_n_255",
            json!({"algorithm":"scrypt","salt":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=","logN":255,"r":8,"p":1,"keyLen":32}),
        ),
        (
            "r_0",
            json!({"algorithm":"scrypt","salt":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=","logN":12,"r":0,"p":1,"keyLen":32}),
        ),
        (
            "r_9",
            json!({"algorithm":"scrypt","salt":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=","logN":12,"r":9,"p":1,"keyLen":32}),
        ),
        (
            "p_0",
            json!({"algorithm":"scrypt","salt":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=","logN":12,"r":8,"p":0,"keyLen":32}),
        ),
        (
            "p_5",
            json!({"algorithm":"scrypt","salt":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=","logN":12,"r":8,"p":5,"keyLen":32}),
        ),
        (
            "mem_gt_256mib_18_8_2",
            json!({"algorithm":"scrypt","salt":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=","logN":18,"r":8,"p":2,"keyLen":32}),
        ),
        (
            "mem_gt_256mib_18_8_4",
            json!({"algorithm":"scrypt","salt":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=","logN":18,"r":8,"p":4,"keyLen":32}),
        ),
        (
            "mem_gt_256mib_17_8_3",
            json!({"algorithm":"scrypt","salt":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=","logN":17,"r":8,"p":3,"keyLen":32}),
        ),
        (
            "wrong_algo",
            json!({"algorithm":"argon2id","salt":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=","logN":12,"r":8,"p":1,"keyLen":32}),
        ),
        (
            "wrong_key_len",
            json!({"algorithm":"scrypt","salt":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=","logN":12,"r":8,"p":1,"keyLen":64}),
        ),
        (
            "short_salt",
            json!({"algorithm":"scrypt","salt":"AAAA","logN":12,"r":8,"p":1,"keyLen":32}),
        ),
        (
            "invalid_b64_salt",
            json!({"algorithm":"scrypt","salt":"!!!not-b64!!!","logN":12,"r":8,"p":1,"keyLen":32}),
        ),
    ];

    for (label, kdf_val) in invalid_kdfs {
        let dir = temp_dir(label);
        let mut parsed: Value = serde_json::from_str(&base_json).unwrap();
        parsed["kdf"] = kdf_val;
        fs::write(
            dir.join("vault.enc.json"),
            serde_json::to_string(&parsed).unwrap(),
        )
        .unwrap();
        let mut vault = PasswordVault::new(dir.clone());
        let res = vault.unlock_at("MasterKey#9999", 1_700_000_000_000);
        assert!(
            res.is_err(),
            "KDF DoS case {label} must return Err before running scrypt"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn aad_swap_mac_truncation_and_ciphertext_tamper_properties() {
    let base_json = build_fast_v2_vault_json("MasterKey#9999");

    // 1. Entry AAD ID swap
    {
        let dir = temp_dir("aad-swap");
        let mut v: Value = serde_json::from_str(&base_json).unwrap();
        let id0 = v["entries"][0]["id"].clone();
        let id1 = v["entries"][1]["id"].clone();
        v["entries"][0]["id"] = id1;
        v["entries"][1]["id"] = id0;
        fs::write(
            dir.join("vault.enc.json"),
            serde_json::to_string(&v).unwrap(),
        )
        .unwrap();
        let mut vault = PasswordVault::new(dir.clone());
        assert!(!vault
            .unlock_at("MasterKey#9999", 1_700_000_000_000)
            .unwrap());
        let _ = fs::remove_dir_all(&dir);
    }

    // 2. MAC truncation / missing MAC
    for mac_val in [
        Value::Null,
        Value::String(String::new()),
        Value::String("AAAA".into()),
    ] {
        let dir = temp_dir("mac-trunc");
        let mut v: Value = serde_json::from_str(&base_json).unwrap();
        v["integrityMac"] = mac_val;
        fs::write(
            dir.join("vault.enc.json"),
            serde_json::to_string(&v).unwrap(),
        )
        .unwrap();
        let mut vault = PasswordVault::new(dir.clone());
        assert!(!vault
            .unlock_at("MasterKey#9999", 1_700_000_000_000)
            .unwrap());
        let _ = fs::remove_dir_all(&dir);
    }

    // 3. Deterministic PRNG bit-flip mutations across verifier, entry ciphertext, nonce, and MAC
    let mut rng = SplitMix64(0xface_b00c_1234_5678);
    for iter in 0..12 {
        let dir = temp_dir(&format!("prng-tamper-{iter}"));
        let mut v: Value = serde_json::from_str(&base_json).unwrap();

        match iter % 4 {
            0 => {
                // Flip a byte in integrityMac
                let mac_str = v["integrityMac"].as_str().unwrap().to_string();
                let mut raw = B64.decode(mac_str).unwrap();
                let idx = rng.next_usize(raw.len());
                raw[idx] ^= 1u8 << (rng.next_usize(8) as u8);
                v["integrityMac"] = Value::String(B64.encode(raw));
            }
            1 => {
                // Flip a byte in verifier ciphertext
                let ct_str = v["verifier"]["ciphertext"].as_str().unwrap().to_string();
                let mut raw = B64.decode(ct_str).unwrap();
                let idx = rng.next_usize(raw.len());
                raw[idx] ^= 1u8 << (rng.next_usize(8) as u8);
                v["verifier"]["ciphertext"] = Value::String(B64.encode(raw));
            }
            2 => {
                // Flip a byte in entry[0] ciphertext
                let ct_str = v["entries"][0]["encrypted"]["ciphertext"]
                    .as_str()
                    .unwrap()
                    .to_string();
                let mut raw = B64.decode(ct_str).unwrap();
                let idx = rng.next_usize(raw.len());
                raw[idx] ^= 1u8 << (rng.next_usize(8) as u8);
                v["entries"][0]["encrypted"]["ciphertext"] = Value::String(B64.encode(raw));
            }
            _ => {
                // Flip a byte in entry[0] nonce
                let iv_str = v["entries"][0]["encrypted"]["iv"]
                    .as_str()
                    .unwrap()
                    .to_string();
                let mut raw = B64.decode(iv_str).unwrap();
                let idx = rng.next_usize(raw.len());
                raw[idx] ^= 1u8 << (rng.next_usize(8) as u8);
                v["entries"][0]["encrypted"]["iv"] = Value::String(B64.encode(raw));
            }
        }

        fs::write(
            dir.join("vault.enc.json"),
            serde_json::to_string(&v).unwrap(),
        )
        .unwrap();
        let mut vault = PasswordVault::new(dir.clone());
        let unlocked = vault
            .unlock_at("MasterKey#9999", 1_700_000_000_000)
            .unwrap_or(false);
        assert!(!unlocked, "tampered vault iter {iter} must never unlock");
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn tampered_lockout_state_fails_safe_and_production_roundtrip() {
    let dir = temp_dir("lockout-tamper");
    let mut vault = PasswordVault::new(dir.clone());
    assert!(vault.setup("ProductionMaster#2026").unwrap());
    vault.lock();

    // Write a tampered lockout file claiming 0 failed attempts with invalid MAC
    fs::write(
        dir.join("vault.lockout.json"),
        r#"{"failedAttempts":0,"lockedUntilMs":null,"mac":"forged-mac"}"#,
    )
    .unwrap();

    let mut reloaded = PasswordVault::new(dir.clone());
    assert_eq!(reloaded.status().failed_attempts, 5);
    assert!(reloaded.status().locked_until.is_some());
    // Must reject even the correct master password while locked out
    assert!(reloaded.unlock("ProductionMaster#2026").is_err());

    let _ = fs::remove_dir_all(&dir);

    // Origin matching invariants
    assert!(!origins_match(
        "https://alice.github.io",
        "https://bob.github.io"
    ));
    assert!(!origins_match("https://example.com", "http://example.com"));
    assert!(!origins_match_exact(
        "https://sub.example.com",
        "https://example.com"
    ));
    assert!(origins_match_exact(
        "https://example.com:8443",
        "https://example.com:8443"
    ));
}
