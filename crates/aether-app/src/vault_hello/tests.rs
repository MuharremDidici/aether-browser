use super::enrollment::seal_hello_dpapi;
use super::*;
use std::fs;
use uuid::Uuid;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "aether-vault-hello-test-{}-{}",
        name,
        Uuid::new_v4()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn seal_unseal_roundtrip_binds_salt_and_profile_dir_and_wipe_deletes() {
    let dir_a = temp_dir("profile-a");
    let dir_b = temp_dir("profile-b");
    let salt_a = [0x11u8; 32];
    let salt_b = [0x22u8; 32];
    let derived_key = [0x42u8; 32];

    // Entropy must vary with both salt and profile directory
    assert_ne!(
        compute_dpapi_entropy(&salt_a, &dir_a),
        compute_dpapi_entropy(&salt_b, &dir_a)
    );
    assert_ne!(
        compute_dpapi_entropy(&salt_a, &dir_a),
        compute_dpapi_entropy(&salt_a, &dir_b)
    );

    seal_hello_key(&dir_a, &salt_a, &derived_key, true).unwrap();
    assert!(hello_file_path(&dir_a).exists());
    assert!(is_hello_enrolled(&dir_a, Some(&salt_a)));
    assert!(!is_hello_enrolled(&dir_a, Some(&salt_b)));
    assert!(should_clear_on_lock(&dir_a));

    // Unsealing with matching profile & salt succeeds
    let unsealed = unseal_hello_key(&dir_a, &salt_a).unwrap();
    assert_eq!(unsealed.0, derived_key);

    // Unsealing with wrong salt fails
    assert!(unseal_hello_key(&dir_a, &salt_b).is_err());

    // Cross-profile replay fails (copied vault.hello.json to dir_b)
    fs::copy(hello_file_path(&dir_a), hello_file_path(&dir_b)).unwrap();
    assert!(unseal_hello_key(&dir_b, &salt_a).is_err());

    // Tampered sealed payload fails cleanly
    let mut rec = read_hello_record(&dir_a).unwrap();
    rec.sealed_key = "dpapi:v1:invalid-tampered".to_string();
    fs::write(hello_file_path(&dir_a), serde_json::to_vec(&rec).unwrap()).unwrap();
    assert!(unseal_hello_key(&dir_a, &salt_a).is_err());

    // wipe_vault_hello_state overwrites and deletes file
    wipe_vault_hello_state(&dir_a);
    assert!(!hello_file_path(&dir_a).exists());
    assert!(!is_hello_enrolled(&dir_a, Some(&salt_a)));

    let _ = fs::remove_dir_all(&dir_a);
    let _ = fs::remove_dir_all(&dir_b);
}

#[test]
fn build_hello_status_reports_reasons_and_enrollment() {
    let dir = temp_dir("status");
    let salt = [0x33u8; 32];
    let key = [0x55u8; 32];

    let unavail = HelloAvailability {
        available: false,
        biometric_type: "none",
        unavailable_reason: Some("not-configured"),
    };
    let st_unavail = build_hello_status(&dir, true, true, Some(&salt), false, &unavail);
    assert!(!st_unavail.available);
    assert!(!st_unavail.enabled);
    assert_eq!(
        st_unavail.unavailable_reason.as_deref(),
        Some("not-configured")
    );

    let avail = HelloAvailability {
        available: true,
        biometric_type: "windows-hello",
        unavailable_reason: None,
    };
    let st_uninit = build_hello_status(&dir, false, false, None, false, &avail);
    assert!(st_uninit.available);
    assert_eq!(
        st_uninit.unavailable_reason.as_deref(),
        Some("vault-uninitialized")
    );

    let st_v1 = build_hello_status(&dir, true, false, Some(&salt), false, &avail);
    assert_eq!(
        st_v1.unavailable_reason.as_deref(),
        Some("vault-v1-migration-required")
    );

    seal_hello_key(&dir, &salt, &key, false).unwrap();
    let st_locked = build_hello_status(&dir, true, true, Some(&salt), true, &avail);
    assert!(st_locked.enabled);
    assert_eq!(st_locked.unavailable_reason.as_deref(), Some("locked-out"));

    let st_ready = build_hello_status(&dir, true, true, Some(&salt), false, &avail);
    assert!(st_ready.available);
    assert!(st_ready.enabled);
    assert!(st_ready.unavailable_reason.is_none());
    assert_eq!(st_ready.clear_on_lock, Some(false));

    wipe_vault_hello_state(&dir);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn hello_record_v1_v2_parsing_hardware_backed_check_and_sid_helpers() {
    let dir = temp_dir("v1-v2-records");
    let salt = [0x77u8; 32];
    let key = [0x88u8; 32];
    let salt_hash = sha256_bytes(&salt);
    let salt_hex = hex_encode(&salt_hash);

    // 1. Legacy v1 record (no `protection` field) parses, is NOT hardware-backed, and unseals cleanly
    let v1_sealed = seal_hello_dpapi(&dir, &salt, &salt_hash, &key).unwrap();
    let v1_json = serde_json::json!({
        "version": 1,
        "vaultSaltSha256": salt_hex,
        "sealedKey": v1_sealed,
        "createdAt": 123456u64,
        "clearOnLock": true
    })
    .to_string();
    let parsed_v1 = parse_hello_record(&v1_json).expect("v1 record should parse");
    assert_eq!(parsed_v1.version, 1);
    assert_eq!(parsed_v1.protection, None);
    fs::write(hello_file_path(&dir), v1_json.as_bytes()).unwrap();
    assert!(!is_hello_hardware_backed(&dir));
    assert!(is_hello_dpapi_fallback(&dir));
    assert_eq!(
        hello_protection_kind(&dir),
        Some(HELLO_PROTECTION_DPAPI_FALLBACK)
    );
    assert!(is_hello_enrolled(&dir, Some(&salt)));
    assert_eq!(unseal_hello_key(&dir, &salt).unwrap().0, key);

    // 2. v2 dpapi-fallback record parses and is NOT hardware-backed
    let v2_dpapi_json = serde_json::json!({
        "version": 2,
        "vaultSaltSha256": salt_hex,
        "sealedKey": v1_sealed,
        "createdAt": 123457u64,
        "clearOnLock": false,
        "protection": "dpapi-fallback"
    })
    .to_string();
    let parsed_v2_dpapi =
        parse_hello_record(&v2_dpapi_json).expect("v2 dpapi-fallback record should parse");
    assert_eq!(parsed_v2_dpapi.version, 2);
    assert_eq!(
        parsed_v2_dpapi.protection.as_deref(),
        Some(HELLO_PROTECTION_DPAPI_FALLBACK)
    );
    fs::write(hello_file_path(&dir), v2_dpapi_json.as_bytes()).unwrap();
    assert!(!is_hello_hardware_backed(&dir));
    assert!(is_hello_dpapi_fallback(&dir));
    assert_eq!(
        hello_protection_kind(&dir),
        Some(HELLO_PROTECTION_DPAPI_FALLBACK)
    );
    assert_eq!(unseal_hello_key(&dir, &salt).unwrap().0, key);

    // 3. v2 tpm-cng record parses and IS hardware-backed (pure record check; does NOT touch TPM UI)
    let v2_tpm_json = serde_json::json!({
        "version": 2,
        "vaultSaltSha256": salt_hex,
        "sealedKey": "tpm-cng:v2:AAAA",
        "createdAt": 123458u64,
        "clearOnLock": false,
        "protection": "tpm-cng"
    })
    .to_string();
    let parsed_v2_tpm = parse_hello_record(&v2_tpm_json).expect("v2 tpm-cng record should parse");
    assert_eq!(
        parsed_v2_tpm.protection.as_deref(),
        Some(HELLO_PROTECTION_TPM_CNG)
    );
    fs::write(hello_file_path(&dir), v2_tpm_json.as_bytes()).unwrap();
    assert!(is_hello_hardware_backed(&dir));
    assert!(!is_hello_dpapi_fallback(&dir));
    assert_eq!(
        hello_protection_kind(&dir),
        Some(HELLO_PROTECTION_TPM_CNG)
    );
    // Corrupted tpm-cng ciphertext MUST fail closed without falling back to DPAPI
    assert!(unseal_hello_key(&dir, &salt).is_err());

    // 4. Invalid versions / missing or unknown protection values fail parsing
    assert!(parse_hello_record(
        r#"{"version":0,"vaultSaltSha256":"aa","sealedKey":"x","createdAt":1}"#
    )
    .is_none());
    assert!(parse_hello_record(r#"{"version":3,"vaultSaltSha256":"aa","sealedKey":"x","createdAt":1,"protection":"tpm-cng"}"#).is_none());
    assert!(parse_hello_record(
        r#"{"version":2,"vaultSaltSha256":"aa","sealedKey":"x","createdAt":1}"#
    )
    .is_none());
    assert!(parse_hello_record(r#"{"version":2,"vaultSaltSha256":"aa","sealedKey":"x","createdAt":1,"protection":"unknown"}"#).is_none());

    // 5. SID comparison helpers reject empty, missing, or mismatched SIDs
    let sid_a = [1u8, 2, 0, 0, 0, 0, 0, 5, 21, 0, 0, 0, 1, 2, 3, 4];
    let sid_b = [1u8, 2, 0, 0, 0, 0, 0, 5, 21, 0, 0, 0, 9, 9, 9, 9];
    assert!(sid_bytes_equal(&sid_a, &sid_a));
    assert!(!sid_bytes_equal(&sid_a, &sid_b));
    assert!(!sid_bytes_equal(&[], &[]));
    assert!(verify_sid_pair_matches(Some(&sid_a), Some(&sid_a)));
    assert!(!verify_sid_pair_matches(Some(&sid_a), Some(&sid_b)));
    assert!(!verify_sid_pair_matches(Some(&sid_a), None));
    assert!(!verify_sid_pair_matches(None, Some(&sid_a)));

    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Security::TOKEN_QUERY;
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        let mut cur_tok = HANDLE::default();
        // SAFETY: Opens a query-only token handle for the current test process.
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut cur_tok) }.unwrap();
        let _guard = platform::read_token_user_sid_bytes(cur_tok).expect("current user SID");
        assert!(platform::verify_logon_token_matches_current_user(cur_tok));
        // SAFETY: Closes the token handle opened above.
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(cur_tok) };
    }

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(target_os = "windows")]
#[test]
fn tpm_cng_policy_enforces_user_presence_without_silent_bypass() {
    use windows::Win32::Security::Cryptography::{
        NCRYPT_PAD_OAEP_FLAG, NCRYPT_SILENT_FLAG, NCRYPT_UI_FORCE_HIGH_PROTECTION_FLAG,
        NCRYPT_UI_PROTECT_KEY_FLAG,
    };

    let candidates = platform::tpm_ui_policy_candidates();
    assert_eq!(
        candidates[0],
        NCRYPT_UI_PROTECT_KEY_FLAG | NCRYPT_UI_FORCE_HIGH_PROTECTION_FLAG
    );
    assert_eq!(candidates[1], NCRYPT_UI_PROTECT_KEY_FLAG);
    assert_eq!(platform::TPM_UI_POLICY_VERSION, 1);

    // Finalize, open, and decrypt must NEVER set `NCRYPT_SILENT_FLAG`.
    assert_eq!(
        platform::tpm_finalize_key_flags().0 & NCRYPT_SILENT_FLAG.0,
        0
    );
    assert_eq!(platform::tpm_open_key_flags().0 & NCRYPT_SILENT_FLAG.0, 0);
    assert_eq!(platform::tpm_decrypt_flags(), NCRYPT_PAD_OAEP_FLAG);
    assert_eq!(platform::tpm_decrypt_flags().0 & NCRYPT_SILENT_FLAG.0, 0);
}

#[test]
fn utf16_credential_buffers_zeroize_and_credui_outcome_fails_closed() {
    let mut secret_utf16: Vec<u16> = "P@ssw0rd!🔑\0".encode_utf16().collect();
    assert!(secret_utf16.iter().any(|&w| w != 0));
    zeroize_utf16_buf(&mut secret_utf16);
    assert!(secret_utf16.iter().all(|&w| w == 0));

    // RAII guard zeroizes buffer contents on drop
    let mut guard = ZeroizedUtf16Buf("SecretUser\0".encode_utf16().collect());
    let ptr = guard.0.as_ptr();
    let len = guard.0.len();
    assert!(!utf16_cstr_is_empty(&guard.0));
    zeroize_utf16_buf(&mut guard.0);
    // SAFETY: `ptr` still points to `len` initialized `u16` elements inside `guard.0`.
    let inspected = unsafe { std::slice::from_raw_parts(ptr, len) };
    assert!(inspected.iter().all(|&w| w == 0));
    assert!(utf16_cstr_is_empty(&guard.0));
    drop(guard);

    // CredUI status + unpack + LogonUserW mapping MUST fail closed
    assert_eq!(
        map_credui_status_and_logon(0, true, true),
        HelloVerificationOutcome::Verified
    );
    assert_eq!(
        map_credui_status_and_logon(0, false, false),
        HelloVerificationOutcome::AuthError
    );
    assert_eq!(
        map_credui_status_and_logon(0, true, false),
        HelloVerificationOutcome::AuthError
    );
    assert_eq!(
        map_credui_status_and_logon(1223, true, true),
        HelloVerificationOutcome::Canceled
    );
    assert_eq!(
        map_credui_status_and_logon(1326, true, true),
        HelloVerificationOutcome::AuthError
    );

    // Logon fallback allowed ONLY for logon-type/privilege errors, never bad password/lockout
    assert!(should_fallback_to_interactive_logon(1385));
    assert!(should_fallback_to_interactive_logon(1314));
    assert!(!should_fallback_to_interactive_logon(1326));
    assert!(!should_fallback_to_interactive_logon(1909));
}

#[test]
fn tpm_dpapi_fallback_allows_only_genuine_unavailability_hresults() {
    // Genuine TPM / provider unavailability codes allow DPAPI fallback.
    for code in [
        0x8009_0011, // NTE_NOT_FOUND
        0x8009_0013, // NTE_BAD_PROVIDER
        0x8009_0017, // NTE_PROV_TYPE_NOT_DEF
        0x8009_001B, // NTE_PROV_TYPE_NO_MATCH
        0x8009_0029, // NTE_NOT_SUPPORTED
        0x8009_0030, // NTE_DEVICE_NOT_READY
        0x8028_0006, // TPM_E_DEACTIVATED
        0x8028_0007, // TPM_E_DISABLED
        0x8028_400F, // TBS_E_TPM_NOT_FOUND
    ] {
        assert!(
            matches!(
                classify_tpm_seal_hresult("TPM", code),
                TpmSealError::Unavailable(_)
            ),
            "expected 0x{code:08X} to classify as Unavailable"
        );
    }

    // User cancel, access denied, and arbitrary policy/crypto errors MUST fail closed.
    for code in [
        0x8009_0036, // NTE_USER_CANCELLED
        0x8007_04C7, // HRESULT_FROM_WIN32(ERROR_CANCELLED)
        0x8009_0010, // NTE_PERM
        0x8009_000B, // NTE_BAD_KEY_STATE
        0x8009_0020, // NTE_INTERNAL_ERROR
        0x8000_4005, // E_FAIL
    ] {
        assert!(
            matches!(
                classify_tpm_seal_hresult("TPM", code),
                TpmSealError::Failed(_)
            ),
            "expected 0x{code:08X} to classify as Failed (no DPAPI fallback)"
        );
    }
}

#[test]
fn device_key_seal_unseal_tamper_cross_profile_mode_detection_and_wipe() {
    let dir_a = temp_dir("dk-a");
    let dir_b = temp_dir("dk-b");
    let salt_a = [0xA1u8; 32];
    let salt_b = [0xB2u8; 32];
    let key = [0x5Cu8; 32];

    assert_eq!(
        determine_protection_mode(&dir_a, false, None),
        PROTECTION_MODE_NONE
    );
    // Legacy vault without device key or passwordless hello resolves to master-password
    assert_eq!(
        determine_protection_mode(&dir_a, true, Some(&salt_a)),
        PROTECTION_MODE_MASTER_PASSWORD
    );

    // Entropy binds salt & profile directory
    assert_ne!(
        compute_device_key_entropy(&salt_a, &dir_a),
        compute_device_key_entropy(&salt_b, &dir_a)
    );
    assert_ne!(
        compute_device_key_entropy(&salt_a, &dir_a),
        compute_device_key_entropy(&salt_a, &dir_b)
    );

    seal_device_key(&dir_a, &salt_a, &key, false).unwrap();
    assert_eq!(
        device_key_file_path(&dir_a)
            .file_name()
            .and_then(|s| s.to_str()),
        Some(VAULT_DEVICE_KEY_FILE)
    );
    let raw_dk = fs::read_to_string(device_key_file_path(&dir_a)).unwrap();
    let parsed_dk = parse_device_key_record(&raw_dk).expect("v2 device key record parses");
    assert_eq!(parsed_dk.version, 2);
    assert!(parse_device_key_record(r#"{"version":3,"mode":"device-seamless"}"#).is_none());
    assert!(device_key_file_path(&dir_a).exists());
    assert!(is_device_key_enrolled(&dir_a, Some(&salt_a)));
    assert!(!is_device_key_enrolled(&dir_a, Some(&salt_b)));
    assert_eq!(
        determine_protection_mode(&dir_a, true, Some(&salt_a)),
        PROTECTION_MODE_DEVICE_SEAMLESS
    );
    assert!(!require_verify_on_reveal_for_vault(&dir_a, Some(&salt_a)));

    set_require_verify_on_reveal(&dir_a, &salt_a, true).unwrap();
    assert!(require_verify_on_reveal_for_vault(&dir_a, Some(&salt_a)));
    assert!(set_require_verify_on_reveal(&dir_a, &salt_b, false).is_err());

    // Tampering plaintext JSON requireVerifyOnReveal=false or downgrading version=1 MUST NOT
    // bypass the authenticated flag inside the DPAPI-sealed v2 envelope!
    let mut tampered_flag = read_device_key_record(&dir_a).unwrap();
    tampered_flag.version = 1;
    tampered_flag.require_verify_on_reveal = false;
    fs::write(
        device_key_file_path(&dir_a),
        serde_json::to_vec(&tampered_flag).unwrap(),
    )
    .unwrap();
    assert!(
        require_verify_on_reveal_for_vault(&dir_a, Some(&salt_a)),
        "plaintext JSON tamper must not disable authenticated require_verify_on_reveal"
    );
    let repaired = read_device_key_record(&dir_a).unwrap();
    assert_eq!(repaired.version, 2);
    assert!(repaired.require_verify_on_reveal);

    // Sealing with require_hardware_hello=true authenticates the flag inside the v2 envelope.
    seal_device_key_with_options(&dir_a, &salt_a, &key, true, true).unwrap();
    assert!(require_hardware_hello_for_vault(&dir_a, Some(&salt_a)));
    let mut tampered_hw = read_device_key_record(&dir_a).unwrap();
    tampered_hw.require_hardware_hello = false;
    fs::write(
        device_key_file_path(&dir_a),
        serde_json::to_vec(&tampered_hw).unwrap(),
    )
    .unwrap();
    assert!(require_hardware_hello_for_vault(&dir_a, Some(&salt_a)));
    // Updating require_verify_on_reveal preserves authenticated require_hardware_hello.
    set_require_verify_on_reveal(&dir_a, &salt_a, false).unwrap();
    assert!(!require_verify_on_reveal_for_vault(&dir_a, Some(&salt_a)));
    assert!(require_hardware_hello_for_vault(&dir_a, Some(&salt_a)));

    // Legacy v1 DPAPI record migrates cleanly to v2 preserving its flags.
    let mut v1_payload = [0u8; 80];
    v1_payload[..16].copy_from_slice(b"AETHER-DEVKEY-V1");
    v1_payload[16..48].copy_from_slice(&sha256_bytes(&salt_a));
    v1_payload[48..80].copy_from_slice(&key);
    let v1_entropy = compute_device_key_entropy(&salt_a, &dir_a);
    let v1_sealed =
        aether_core::secrets::encrypt_secret_bytes_with_entropy(&v1_payload, &v1_entropy).unwrap();
    let v1_json = serde_json::json!({
        "version": 1,
        "mode": "device-seamless",
        "vaultSaltSha256": hex_encode(&sha256_bytes(&salt_a)),
        "sealedKey": v1_sealed,
        "createdAt": 1u64,
        "requireVerifyOnReveal": true
    });
    fs::write(
        device_key_file_path(&dir_a),
        serde_json::to_vec(&v1_json).unwrap(),
    )
    .unwrap();
    let migrated = unseal_device_key_with_policy(&dir_a, &salt_a).unwrap();
    assert_eq!(migrated.key.0, key);
    assert!(migrated.policy.require_verify_on_reveal);
    let after_mig = read_device_key_record(&dir_a).unwrap();
    assert_eq!(after_mig.version, 2);
    assert!(after_mig.require_verify_on_reveal);

    // SEC-14: require_hardware_hello=true rejects DPAPI fallback when TPM KSP is unavailable.
    let hw_err = seal_hello_key_with_policy(&dir_a, &salt_a, &key, false, false, true)
        .expect_err("requireHardwareHello must fail when TPM KSP is unavailable");
    assert!(hw_err.contains("requireHardwareHello"));

    let unsealed = unseal_device_key(&dir_a, &salt_a).unwrap();
    assert_eq!(unsealed.0, key);
    assert!(unseal_device_key(&dir_a, &salt_b).is_err());

    // Cross-profile replay fails
    fs::copy(device_key_file_path(&dir_a), device_key_file_path(&dir_b)).unwrap();
    assert!(unseal_device_key(&dir_b, &salt_a).is_err());

    // Tampered ciphertext rejected AND require_verify_on_reveal_for_vault fails closed (true).
    let mut rec = read_device_key_record(&dir_a).unwrap();
    rec.sealed_key = "dpapi:v1:corrupted".to_string();
    rec.require_verify_on_reveal = false;
    fs::write(
        device_key_file_path(&dir_a),
        serde_json::to_vec(&rec).unwrap(),
    )
    .unwrap();
    assert!(unseal_device_key(&dir_a, &salt_a).is_err());
    assert!(
        require_verify_on_reveal_for_vault(&dir_a, Some(&salt_a)),
        "corrupted device key envelope must fail closed to requiring verification"
    );

    wipe_device_key_state(&dir_a);
    assert!(!device_key_file_path(&dir_a).exists());

    // Passwordless device-hello forces clear_on_lock = false
    seal_hello_key_with_options(&dir_a, &salt_a, &key, true, true).unwrap();
    assert_eq!(
        determine_protection_mode(&dir_a, true, Some(&salt_a)),
        PROTECTION_MODE_DEVICE_HELLO
    );
    assert!(!should_clear_on_lock(&dir_a));
    wipe_vault_hello_state(&dir_a);

    let _ = fs::remove_dir_all(&dir_a);
    let _ = fs::remove_dir_all(&dir_b);
}
