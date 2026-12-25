use std::fs;
use std::time::{Duration, Instant, SystemTime};

use super::{sample_entry, temp_dir};
use crate::{
    origins_match, origins_match_exact, parse_origin_strict, zeroize_breach_hashes, PasswordVault,
    DEFAULT_AUTO_LOCK_MINUTES,
};

#[test]
fn enforces_10_char_password_prevents_overwrite_and_roundtrips() {
    let dir = temp_dir("roundtrip");
    let mut vault = PasswordVault::new(dir.clone());
    assert!(!vault.status().initialized);

    // Passwords shorter than 10 chars rejected
    assert!(!vault.setup("short9999").unwrap());
    assert!(vault.setup("SuperSecretMaster#2026").unwrap());

    // Second setup() refuses to overwrite existing initialized vault
    assert!(vault.setup("AnotherPassword#2026").is_err());

    let mut gh = sample_entry(
        "GitHub",
        "https://github.com",
        "octocat",
        "UltraSecret!9876",
    );
    gh.totp_secret = Some("JBSWY3DPEHPK3PXP".into());
    let saved = vault.save(gh).unwrap();
    assert!(saved.has_totp);

    // Zero plaintext leakage on disk
    let disk_raw = fs::read_to_string(vault.vault_file_path()).unwrap();
    assert!(!disk_raw.contains("UltraSecret!9876"));
    assert!(!disk_raw.contains("octocat"));
    assert!(!disk_raw.contains("JBSWY3DPEHPK3PXP"));
    assert!(disk_raw.contains("integrityMac"));

    // Lock & reload
    vault.lock();
    assert!(!vault.is_unlocked());
    let mut vault2 = PasswordVault::new(dir.clone());
    assert!(vault2.unlock("SuperSecretMaster#2026").unwrap());
    let loaded = vault2.get(&saved.id).unwrap();
    assert_eq!(loaded.password, "UltraSecret!9876");
    assert_eq!(loaded.totp_secret.as_deref(), Some("JBSWY3DPEHPK3PXP"));

    // Explicit reset_vault works intentionally
    assert!(vault2.reset_vault("BrandNewMaster#2027").unwrap());
    assert_eq!(vault2.list(None).len(), 0);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn strict_origin_matching_blocks_http_downgrade_and_public_suffix_leaks() {
    assert!(origins_match(
        "https://github.com",
        "https://gist.github.com"
    ));
    assert!(origins_match(
        "https://github.com",
        "https://github.com/login"
    ));

    // Scheme downgrade blocked!
    assert!(!origins_match(
        "https://bank.example.com",
        "http://bank.example.com"
    ));
    assert!(!origins_match(
        "https://bank.example.com",
        "http://sub.bank.example.com"
    ));

    // Multi-tenant public suffix cross-subdomain blocked!
    assert!(!origins_match(
        "https://alice.github.io",
        "https://bob.github.io"
    ));
    assert!(!origins_match(
        "https://alice.github.io",
        "https://github.io"
    ));
    assert!(!origins_match("https://site1.co.uk", "https://site2.co.uk"));
    assert!(!origins_match(
        "https://app1.vercel.app",
        "https://app2.vercel.app"
    ));
    assert!(!origins_match("https://a.com.tr", "https://b.com.tr"));
    assert!(origins_match(
        "https://shop.example.com.tr",
        "https://login.example.com.tr"
    ));
}

#[test]
fn entry_password_sha1_hashes_and_save_batch_work_with_zeroize() {
    let dir = temp_dir("hashes-batch");
    let mut vault = PasswordVault::new(dir.clone());
    assert!(vault.entry_password_sha1_hashes().is_err());

    vault.setup("MasterBatch#2026").unwrap();
    assert_eq!(vault.auto_lock_minutes(), DEFAULT_AUTO_LOCK_MINUTES);
    vault.set_auto_lock_minutes(7);
    assert_eq!(vault.auto_lock_minutes(), 7);

    let batch = vec![
        sample_entry("A", "https://a.example", "u1", "abc"),
        sample_entry("A dup", "https://a.example", "u1", "abc"),
        sample_entry("Empty", "https://b.example", "u2", ""),
    ];
    assert_eq!(vault.save_batch(batch).unwrap(), 1);

    let mut hashes = vault.entry_password_sha1_hashes().unwrap();
    assert_eq!(hashes.len(), 1);
    assert_eq!(hashes[0].1, "A");
    assert_eq!(hashes[0].2, "A9993E364706816ABA3E25717850C26C9CD0D89D");
    zeroize_breach_hashes(&mut hashes);
    assert!(hashes.is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn staged_save_delete_and_batch_roll_back_cleanly_on_persist_failure() {
    let dir = temp_dir("staged-rollback");
    let mut vault = PasswordVault::new(dir.clone());
    vault.setup("MasterRollback#2026").unwrap();

    let saved = vault
        .save(sample_entry(
            "First",
            "https://one.example",
            "alice",
            "SecretOne#1234",
        ))
        .unwrap();

    // Point vault_file_path at a directory so persist_vault_atomic fails
    let orig_path = vault.vault_file_path.clone();
    let blocking_dir = dir.join("blocking_dir");
    fs::create_dir_all(&blocking_dir).unwrap();
    vault.vault_file_path = blocking_dir;

    // Failed save must NOT add new entry or overwrite existing entry
    assert!(vault
        .save(sample_entry(
            "Second",
            "https://two.example",
            "bob",
            "SecretTwo#1234"
        ))
        .is_err());
    assert_eq!(vault.list(None).len(), 1);

    let mut update = vault.get(&saved.id).unwrap();
    update.password = "MutatedPassword#99".into();
    assert!(vault.save(update).is_err());
    assert_eq!(vault.get(&saved.id).unwrap().password, "SecretOne#1234");

    // Failed delete must NOT remove or zeroize the entry
    assert!(vault.delete(&saved.id).is_err());
    assert_eq!(vault.get(&saved.id).unwrap().password, "SecretOne#1234");

    // Failed save_batch must NOT mutate self.entries
    assert!(vault
        .save_batch(vec![sample_entry(
            "Batch",
            "https://three.example",
            "carol",
            "SecretThree#1234"
        )])
        .is_err());
    assert_eq!(vault.list(None).len(), 1);

    vault.vault_file_path = orig_path;
    assert!(vault.touch_last_used(&saved.id, 123_456).unwrap());
    assert_eq!(vault.get(&saved.id).unwrap().last_used_at, Some(123_456));

    // IPv6 bracketed origin canonicalization and auto_lock_minutes == 0 disables locking
    assert!(origins_match(
        "https://[2001:db8::1]:8443/app",
        "https://[2001:db8::1]:8443/login"
    ));
    // Reject pseudo-schemes without `://` such as javascript:123 or data:80
    assert!(!origins_match("javascript:123", "https://javascript:123"));
    assert!(!origins_match("data:80", "https://data:80"));
    assert!(origins_match(
        "localhost:3000",
        "https://localhost:3000/app"
    ));
    vault.set_auto_lock_minutes(0);
    assert!(!vault.check_auto_lock_monotonic());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn parse_origin_strict_whitelists_only_http_and_https_schemes() {
    assert!(parse_origin_strict("https://example.com").is_some());
    assert!(parse_origin_strict("http://localhost:8080/path").is_some());
    assert!(parse_origin_strict("javascript://example.com/%0aalert(1)").is_none());
    assert!(parse_origin_strict("data://text/html,hi").is_none());
    assert!(parse_origin_strict("file://localhost/etc/passwd").is_none());
    assert!(parse_origin_strict("ftp://example.com").is_none());
    assert!(parse_origin_strict("aether://settings").is_none());
    assert!(!origins_match(
        "javascript://example.com/%0aalert(1)",
        "https://example.com"
    ));
    assert!(!origins_match_exact(
        "javascript://example.com/%0aalert(1)",
        "javascript://example.com/%0aalert(1)"
    ));
}

#[test]
fn wall_clock_auto_lock_save_batch_overwrite_and_touch_throttle_work() {
    let dir = temp_dir("wall-throttle");
    let mut vault = PasswordVault::new(dir.clone());
    vault.setup("MasterThrottle#2026").unwrap();
    vault.set_auto_lock_minutes(1);

    // Save initial entry via save_batch, and verify exact-host dedupe (distinct subdomains kept) + overwrite zeroization
    let mut e1 = sample_entry("Site1", "https://site1.example", "alice", "SecretOne#1234");
    e1.id = "fixed-id".into();
    let e1_dup = sample_entry(
        "Site1DupPort",
        "https://site1.example:443",
        "ALICE",
        "SecretOne#1234",
    );
    let e1_sub = sample_entry(
        "Site1Sub",
        "https://app.site1.example",
        "ALICE",
        "SecretOne#1234",
    );
    let mut e1_overwrite = sample_entry(
        "Site1New",
        "https://site1.example",
        "alice2",
        "SecretTwo#1234",
    );
    e1_overwrite.id = "fixed-id".into();
    assert_eq!(
        vault
            .save_batch(vec![e1, e1_dup, e1_sub, e1_overwrite])
            .unwrap(),
        3
    );
    assert_eq!(vault.get("fixed-id").unwrap().password, "SecretTwo#1234");

    // First touch_last_used persists immediately; within 60s it skips disk re-encryption
    assert!(vault.touch_last_used("fixed-id", 100_000).unwrap());
    assert_eq!(vault.get("fixed-id").unwrap().last_used_at, Some(100_000));
    let disk_after_first = fs::read_to_string(vault.vault_file_path()).unwrap();

    assert!(vault.touch_last_used("fixed-id", 130_000).unwrap());
    assert_eq!(vault.get("fixed-id").unwrap().last_used_at, Some(100_000));
    let disk_after_throttled = fs::read_to_string(vault.vault_file_path()).unwrap();
    assert_eq!(disk_after_first, disk_after_throttled);

    // At >= 60s elapsed, touch_last_used persists updated timestamp
    assert!(vault.touch_last_used("fixed-id", 160_000).unwrap());
    assert_eq!(vault.get("fixed-id").unwrap().last_used_at, Some(160_000));

    // Wall-clock elapsed locks vault even when monotonic Instant has not expired
    if let Some(expired_wall) = SystemTime::now().checked_sub(Duration::from_secs(61)) {
        {
            let mut session = vault.session_lock();
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(expired_wall);
        }
        assert!(!vault.is_unlocked());
        assert!(vault.get("fixed-id").is_none());
    }

    // Expanded PUBLIC_SUFFIXES isolate multi-tenant & ccTLD hosts
    assert!(!origins_match(
        "https://a.digitaloceanspaces.com",
        "https://b.digitaloceanspaces.com"
    ));
    assert!(!origins_match(
        "https://a.supabase.co",
        "https://b.supabase.co"
    ));
    assert!(!origins_match(
        "https://a.trycloudflare.com",
        "https://b.trycloudflare.com"
    ));
    assert!(!origins_match("https://a.com.es", "https://b.com.es"));
    assert!(!origins_match("https://a.co.th", "https://b.co.th"));
    assert!(!origins_match(
        "https://alice.blogspot.co.uk",
        "https://bob.blogspot.co.uk"
    ));
    assert!(!origins_match(
        "https://bucket1.s3.eu-west-1.amazonaws.com",
        "https://bucket2.s3.eu-west-1.amazonaws.com"
    ));
    assert!(!origins_match(
        "https://bucket1.s3-us-west-2.amazonaws.com",
        "https://bucket2.s3-us-west-2.amazonaws.com"
    ));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn save_preserves_password_updated_at_when_password_unchanged_and_zero() {
    let dir = temp_dir("pw-updated-at");
    let mut vault = PasswordVault::new(dir.clone());
    vault.setup("MasterKey#2026").unwrap();

    let mut e = sample_entry("Site", "https://site.example", "alice", "SecretPass#1");
    e.id = "entry-1".into();
    e.password_updated_at = 42_000;
    vault.save(e).unwrap();

    // Updating title/username with unchanged password and password_updated_at=0 preserves 42_000
    let mut unchanged = sample_entry(
        "Site Renamed",
        "https://site.example",
        "alice2",
        "SecretPass#1",
    );
    unchanged.id = "entry-1".into();
    unchanged.password_updated_at = 0;
    let s1 = vault.save(unchanged).unwrap();
    assert_eq!(s1.password_updated_at, 42_000);

    // Changing password updates password_updated_at to now (> 42_000)
    let mut changed = sample_entry(
        "Site Renamed",
        "https://site.example",
        "alice2",
        "SecretPass#2",
    );
    changed.id = "entry-1".into();
    changed.password_updated_at = 0;
    let s2 = vault.save(changed).unwrap();
    assert!(s2.password_updated_at > 42_000);

    let _ = fs::remove_dir_all(&dir);
}
