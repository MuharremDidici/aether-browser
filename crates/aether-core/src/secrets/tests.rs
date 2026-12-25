use super::*;

#[test]
fn base64_roundtrip_and_validation() {
    for sample in [
        b"".as_slice(),
        b"a",
        b"ab",
        b"abc",
        b"sk-ant-api03-secret-key-987654321",
        &[0u8, 1, 2, 254, 255],
    ] {
        let enc = base64_encode(sample);
        let dec = base64_decode(&enc).unwrap();
        assert_eq!(dec, sample);
    }
    assert!(base64_decode("abc").is_err());
    assert!(base64_decode("ab==cd==").is_err());
    assert!(base64_decode("ab*d").is_err());
}

#[test]
fn encrypt_decrypt_roundtrip_empty_and_non_empty() {
    assert_eq!(encrypt_secret("").unwrap(), "");
    assert_eq!(decrypt_secret("").unwrap(), "");

    let raw = "sk-live-aether-dpapi-test-1234567890!";
    let sealed = encrypt_secret(raw).unwrap();
    #[cfg(windows)]
    {
        assert!(sealed.starts_with(DPAPI_PREFIX));
        assert!(!sealed.contains(raw));
        assert!(decrypt_secret("not-prefixed").is_err());
        assert!(decrypt_secret("dpapi:v1:!!!").is_err());
    }
    #[cfg(not(windows))]
    {
        assert!(decrypt_secret("dpapi:v1:abc").is_err());
    }
    let unsealed = decrypt_secret(&sealed).unwrap();
    assert_eq!(unsealed, raw);
}

#[test]
fn zeroize_bytes_and_string_wipe_plaintext_buffers() {
    let mut buf = b"super-secret-api-key".to_vec();
    zeroize_bytes(&mut buf);
    assert!(buf.iter().all(|&b| b == 0));

    let mut s = "super-secret-string".to_string();
    zeroize_string_in_place(&mut s);
    assert!(s.is_empty());
}

#[test]
fn entropy_bound_bytes_roundtrip_and_reject_wrong_entropy() {
    let secret = b"0123456789abcdef0123456789abcdef";
    let entropy = b"aether-vault:hello-dpapi-v1:test-salt:profile";
    let wrong_entropy = b"aether-vault:hello-dpapi-v1:other-salt:profile";

    let sealed = encrypt_secret_bytes_with_entropy(secret, entropy).unwrap();
    #[cfg(windows)]
    assert!(sealed.starts_with(DPAPI_PREFIX));

    let unsealed = decrypt_secret_bytes_with_entropy(&sealed, entropy).unwrap();
    assert_eq!(unsealed.as_slice(), secret);

    assert!(decrypt_secret_bytes_with_entropy(&sealed, wrong_entropy).is_err());
    assert!(decrypt_secret_bytes_with_entropy("", entropy).is_err());
}

#[test]
fn harden_path_user_only_acl_succeeds_on_temp_dir_and_file() {
    let dir = std::env::temp_dir().join(format!("aether-acl-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("vault.enc.json");
    std::fs::write(&file, b"{}").unwrap();

    harden_path_user_only_acl(&dir).expect("hardening directory ACL must succeed");
    harden_path_user_only_acl(&file).expect("hardening file ACL must succeed");
    assert!(harden_path_user_only_acl(&dir.join("missing.json")).is_err());

    // Directory and file remain readable/writable by the current user
    assert_eq!(std::fs::read(&file).unwrap(), b"{}");
    std::fs::write(&file, b"{\"ok\":true}").unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir_mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        let file_mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn harden_path_user_only_acl_if_needed_is_idempotent_and_non_recursive() {
    let dir = std::env::temp_dir().join(format!("aether-acl-nonrec-{}", uuid::Uuid::new_v4()));
    let wv_dir = dir.join("WebView2Profile").join("Default");
    std::fs::create_dir_all(&wv_dir).unwrap();
    let wv_cache_file = wv_dir.join("cache.dat");
    std::fs::write(&wv_cache_file, b"webview-cache").unwrap();
    let sensitive_file = dir.join("settings.json");
    std::fs::write(&sensitive_file, b"{}").unwrap();

    // First hardening updates `dir` (returns true); repeat launch skips in O(1) (returns false).
    assert!(harden_path_user_only_acl_if_needed(&dir)
        .expect("initial directory ACL hardening must succeed"));
    assert!(is_path_user_only_acl_hardened(&dir));
    assert!(!harden_path_user_only_acl_if_needed(&dir)
        .expect("repeat directory ACL check must succeed without rewriting"));

    // Directory hardening must NEVER cascade/propagate into `WebView2Profile/` children.
    assert!(
        !is_path_user_only_acl_hardened(&wv_dir),
        "WebView2Profile directory must not be recursively rewritten"
    );
    assert!(
        !is_path_user_only_acl_hardened(&wv_cache_file),
        "WebView2Profile files must not be recursively rewritten"
    );

    // Sensitive data files harden independently and skip on repeat check.
    assert!(harden_path_user_only_acl_if_needed(&sensitive_file)
        .expect("initial sensitive file hardening must succeed"));
    assert!(is_path_user_only_acl_hardened(&sensitive_file));
    assert!(!harden_path_user_only_acl_if_needed(&sensitive_file)
        .expect("repeat sensitive file check must skip rewriting"));

    // Newly created subdirectories/files after hardening `dir` must inherit user/SYSTEM
    // full access cleanly (regression check for WebView2 LPAC `Cache_Data` lockout).
    let fresh_dir = dir.join("FreshChild").join("Cache_Data");
    std::fs::create_dir_all(&fresh_dir).unwrap();
    let fresh_file = fresh_dir.join("data_0");
    std::fs::write(&fresh_file, b"cache-entry").unwrap();
    assert_eq!(std::fs::read(&fresh_file).unwrap(), b"cache-entry");

    std::fs::remove_dir_all(&dir)
        .expect("removing hardened dir with newly created children must succeed");
}

#[test]
fn non_windows_release_error_message_is_explicit_fail_closed() {
    assert_eq!(
        NON_WINDOWS_SECRET_ENCRYPTION_ERR,
        "OS secret encryption is required on this platform; plaintext fallback is disabled in release builds"
    );
}
