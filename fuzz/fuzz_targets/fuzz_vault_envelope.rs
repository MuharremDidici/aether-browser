#![no_main]

use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

use aether_vault::{origins_match, origins_match_exact, PasswordVault};
use libfuzzer_sys::fuzz_target;

fn fuzz_vault_dir() -> &'static PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("aether-fuzz-vault-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        dir
    })
}

fuzz_target!(|data: &[u8]| {
    let dir = fuzz_vault_dir();
    let vault_path = dir.join("vault.enc.json");
    let lockout_path = dir.join("vault.lockout.json");

    let (vault_bytes, lockout_bytes) = match data.windows(4).position(|w| w == b"\n---") {
        Some(pos) => (&data[..pos], Some(&data[pos + 4..])),
        None => (data, None),
    };

    let _ = fs::write(&vault_path, vault_bytes);
    if let Some(lockout) = lockout_bytes {
        let _ = fs::write(&lockout_path, lockout);
    } else {
        let _ = fs::remove_file(&lockout_path);
    }

    // Verify adversarial KDF bounds fail closed before running expensive scrypt.
    let has_oversized_kdf = serde_json::from_slice::<serde_json::Value>(vault_bytes)
        .ok()
        .and_then(|v| {
            let kdf = v.get("kdf")?;
            let log_n = kdf.get("logN")?.as_u64()?;
            let r = kdf.get("r")?.as_u64()?;
            let p = kdf.get("p")?.as_u64()?;
            Some(log_n > 18 || r > 8 || p > 4)
        })
        .unwrap_or(false);

    let mut vault = PasswordVault::new(dir.clone());
    let _ = vault.status();
    let res = vault.unlock_at("MasterKey#9999", 1_700_000_000_000);
    if has_oversized_kdf {
        assert!(res.is_err(), "oversized KDF parameters must fail closed");
    }
    let _ = vault.change_master_password_at("MasterKey#9999", "RotatedKey#9999", 1_700_000_001_000);
    vault.lock();

    let s = String::from_utf8_lossy(data);
    let _ = origins_match(&s, "https://example.com");
    let _ = origins_match_exact(&s, "https://example.com");
    let _ = PasswordVault::generate_totp(&s, 1_700_000_000);
});
