use super::helpers::{
    enrich_hello_status_json, should_apply_staged_unlock, validate_inline_autofill_request_context,
};
use super::hibp::run_hibp_breach_check_bounded;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use uuid::Uuid;

#[test]
fn hibp_bounded_concurrency_deduplicates_prefixes_and_caps_workers() {
    let hashes = vec![
        (
            "1".into(),
            "A".into(),
            "5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8".into(),
        ),
        (
            "2".into(),
            "B".into(),
            "5BAA6AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".into(),
        ),
        (
            "3".into(),
            "C".into(),
            "11111BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB".into(),
        ),
        (
            "4".into(),
            "D".into(),
            "22222CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC".into(),
        ),
        (
            "5".into(),
            "E".into(),
            "33333DDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDD".into(),
        ),
        (
            "6".into(),
            "F".into(),
            "44444EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE".into(),
        ),
    ];
    let active = AtomicUsize::new(0);
    let max_seen = AtomicUsize::new(0);
    let calls = AtomicUsize::new(0);

    let report = run_hibp_breach_check_bounded(hashes, 4, |prefix| {
        let cur = active.fetch_add(1, Ordering::SeqCst) + 1;
        max_seen.fetch_max(cur, Ordering::SeqCst);
        calls.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(10));
        active.fetch_sub(1, Ordering::SeqCst);
        if prefix == "5BAA6" {
            Ok("1E4C9B93F3F0682250B6CF8331B7EE68FD8:42\n".into())
        } else {
            Ok("00000000000000000000000000000000000:0\n".into())
        }
    });

    assert_eq!(calls.load(Ordering::SeqCst), 5);
    assert!(max_seen.load(Ordering::SeqCst) <= 4);
    assert_eq!(report.checked_count, 6);
    assert_eq!(report.breached_entries.len(), 1);
    assert_eq!(report.breached_entries[0].id, "1");
    assert_eq!(report.breached_entries[0].count, 42);
}

#[test]
fn vault_unlock_never_clobbers_already_unlocked_vault_on_error_or_wrong_password() {
    assert!(!should_apply_staged_unlock(true, &Ok(false), true));
    assert!(!should_apply_staged_unlock(
        true,
        &Err("IO error".into()),
        true
    ));
    assert!(should_apply_staged_unlock(true, &Ok(true), true));
    assert!(!should_apply_staged_unlock(true, &Ok(true), false));

    // When locked, failed unlock updates lockout counters if generation matches
    assert!(should_apply_staged_unlock(false, &Ok(false), true));
    assert!(should_apply_staged_unlock(
        false,
        &Err("Too many failed attempts".into()),
        true
    ));
    assert!(!should_apply_staged_unlock(false, &Ok(false), false));
}

#[test]
fn hello_status_json_includes_hardware_backed_metadata() {
    let dir = std::env::temp_dir().join(format!("aether-hello-meta-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let status = aether_core::models::VaultHelloStatus {
        available: true,
        enabled: false,
        biometric_type: Some("windows-hello".into()),
        unavailable_reason: None,
        clear_on_lock: Some(false),
    };

    let absent_json = enrich_hello_status_json(&status, &dir);
    assert_eq!(absent_json["hardwareBacked"], json!(false));
    assert_eq!(absent_json["dpapiFallback"], json!(false));
    assert!(absent_json.get("protection").is_none());
    assert_eq!(absent_json["available"], json!(true));
    assert_eq!(absent_json["enabled"], json!(false));

    std::fs::write(
        dir.join(crate::vault_hello::VAULT_HELLO_FILE),
        r#"{"version":2,"vaultSaltSha256":"abc","sealedKey":"tpm-cng:v2:xyz","createdAt":100,"clearOnLock":false,"protection":"tpm-cng"}"#,
    )
    .unwrap();
    let tpm_json = enrich_hello_status_json(&status, &dir);
    assert_eq!(tpm_json["hardwareBacked"], json!(true));
    assert_eq!(tpm_json["dpapiFallback"], json!(false));
    assert_eq!(tpm_json["protection"], json!("tpm-cng"));

    std::fs::write(
        dir.join(crate::vault_hello::VAULT_HELLO_FILE),
        r#"{"version":2,"vaultSaltSha256":"abc","sealedKey":"dpapi:v1:xyz","createdAt":100,"clearOnLock":false,"protection":"dpapi-fallback"}"#,
    )
    .unwrap();
    let dpapi_json = enrich_hello_status_json(&status, &dir);
    assert_eq!(dpapi_json["hardwareBacked"], json!(false));
    assert_eq!(dpapi_json["dpapiFallback"], json!(true));
    assert_eq!(dpapi_json["protection"], json!("dpapi-fallback"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn inline_autofill_context_validation_enforces_origin_and_privacy() {
    assert_eq!(
        validate_inline_autofill_request_context(
            "https://shop.example.com/checkout",
            false,
            false,
            "https://shop.example.com",
            "card"
        ),
        Some("https://shop.example.com".to_string())
    );
    assert_eq!(
        validate_inline_autofill_request_context(
            "https://shop.example.com/checkout",
            false,
            false,
            "https://evil.example.net",
            "card"
        ),
        None
    );
    assert_eq!(
        validate_inline_autofill_request_context(
            "https://shop.example.com/checkout",
            true,
            false,
            "https://shop.example.com",
            "password"
        ),
        None
    );
    assert_eq!(
        validate_inline_autofill_request_context(
            "https://shop.example.com/checkout",
            false,
            true,
            "https://shop.example.com",
            "address"
        ),
        None
    );
    assert_eq!(
        validate_inline_autofill_request_context(
            "https://shop.example.com/checkout",
            false,
            false,
            "https://shop.example.com",
            "unknown"
        ),
        None
    );
    // Plaintext HTTP blocks password and card autofill except loopback dev hosts.
    assert_eq!(
        validate_inline_autofill_request_context(
            "http://shop.example.com/login",
            false,
            false,
            "http://shop.example.com",
            "password"
        ),
        None
    );
    assert_eq!(
        validate_inline_autofill_request_context(
            "http://shop.example.com/checkout",
            false,
            false,
            "http://shop.example.com",
            "card"
        ),
        None
    );
    assert_eq!(
        validate_inline_autofill_request_context(
            "http://localhost:3000/login",
            false,
            false,
            "http://localhost:3000",
            "password"
        ),
        Some("http://localhost:3000".to_string())
    );
    assert_eq!(
        validate_inline_autofill_request_context(
            "http://127.0.0.1:8080/checkout",
            false,
            false,
            "http://127.0.0.1:8080",
            "card"
        ),
        Some("http://127.0.0.1:8080".to_string())
    );
    // Non-loopback plaintext HTTP also blocks address autofill; loopback remains allowed.
    assert_eq!(
        validate_inline_autofill_request_context(
            "http://shop.example.com/shipping",
            false,
            false,
            "http://shop.example.com",
            "address"
        ),
        None
    );
    assert_eq!(
        validate_inline_autofill_request_context(
            "http://localhost:3000/shipping",
            false,
            false,
            "http://localhost:3000",
            "address"
        ),
        Some("http://localhost:3000".to_string())
    );
}

#[test]
fn hibp_body_reader_caps_response_at_one_mib() {
    let ok = super::hibp::read_hibp_body_bounded(b"ABC:1\n".as_slice(), 1024).unwrap();
    assert_eq!(ok, "ABC:1\n");
    let big = vec![b'A'; 1024 * 1024 + 1];
    assert!(super::hibp::read_hibp_body_bounded(big.as_slice(), 1024 * 1024).is_err());
}

#[test]
fn device_seamless_setup_auto_unlock_and_tamper_rejection() {
    use super::hello_workers::{
        setup_mode_off_lock, unlock_device_off_lock, VaultSetupModeRequest,
    };
    use std::sync::atomic::AtomicU64;
    use std::sync::{Arc, Mutex};

    let dir = std::env::temp_dir().join(format!("aether-seamless-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let vault_path = dir.join("vault.enc.json");
    let vault = Arc::new(Mutex::new(aether_vault::PasswordVault::new(
        vault_path.clone(),
    )));
    let kdf_lock = Arc::new(Mutex::new(()));
    let write_gen = Arc::new(AtomicU64::new(0));

    let res = setup_mode_off_lock(
        &vault,
        &kdf_lock,
        &write_gen,
        15,
        VaultSetupModeRequest {
            mode: "device-seamless".into(),
            master_password: String::new(),
            enable_hello: false,
            require_verify_on_reveal: false,
            require_hardware_hello: false,
        },
        || crate::vault_hello::HelloVerificationOutcome::Unavailable,
    );
    assert!(res.ok);
    assert_eq!(
        res.status.protection_mode.as_deref(),
        Some("device-seamless")
    );
    assert_eq!(res.status.has_master_password, Some(false));
    assert!(res.status.unlocked);
    assert_eq!(vault.lock().unwrap().auto_lock_minutes(), 0);

    // Save an entry, lock manually, then re-open via unlock_device_off_lock
    let saved = vault
        .lock()
        .unwrap()
        .save(aether_core::models::VaultEntry {
            id: String::new(),
            title: "Example".into(),
            origin: "https://example.com".into(),
            username: "alice".into(),
            password: "StrongPassword!123".into(),
            notes: None,
            created_at: 0,
            updated_at: 0,
            last_used_at: None,
            totp_secret: None,
            password_updated_at: 0,
            favorite: true,
            tags: vec!["work".into()],
            category: Some("login".into()),
        })
        .unwrap();
    vault.lock().unwrap().lock();
    assert!(!vault.lock().unwrap().is_unlocked());

    let (unlock_res, st) = unlock_device_off_lock(&vault, &kdf_lock, &write_gen, None);
    assert_eq!(unlock_res, Ok(true));
    assert!(st.unlocked);
    assert_eq!(
        vault.lock().unwrap().get(&saved.id).unwrap().password,
        "StrongPassword!123"
    );

    // Plaintext password must never appear on disk
    let raw_enc = std::fs::read_to_string(&vault_path).unwrap();
    assert!(!raw_enc.contains("StrongPassword!123"));

    // Tampered vault.devicekey.json must reject unlock
    vault.lock().unwrap().lock();
    let mut rec = crate::vault_hello::read_device_key_record(&dir).unwrap();
    rec.sealed_key = "dpapi:v1:tampered".into();
    std::fs::write(
        crate::vault_hello::device_key_file_path(&dir),
        serde_json::to_vec(&rec).unwrap(),
    )
    .unwrap();
    let (bad_res, bad_st) = unlock_device_off_lock(&vault, &kdf_lock, &write_gen, None);
    assert_eq!(bad_res, Ok(false));
    assert!(!bad_st.unlocked);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn device_hello_recovery_key_unlock_5_fail_lockout_and_mode_switching() {
    use super::hello_workers::{
        export_passwords_with, setup_mode_off_lock, switch_mode_off_lock, unlock_device_off_lock,
        VaultSetupModeRequest, VaultSwitchModeRequest,
    };
    use std::sync::atomic::{AtomicBool, AtomicU64};
    use std::sync::{Arc, Mutex};

    let dir = std::env::temp_dir().join(format!("aether-modeswitch-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let vault_path = dir.join("vault.enc.json");
    let vault = Arc::new(Mutex::new(aether_vault::PasswordVault::new(
        vault_path.clone(),
    )));
    let kdf_lock = Arc::new(Mutex::new(()));
    let write_gen = Arc::new(AtomicU64::new(0));
    let in_flight = Arc::new(AtomicBool::new(false));

    // Start in device-seamless and store a login + a note
    let setup = setup_mode_off_lock(
        &vault,
        &kdf_lock,
        &write_gen,
        15,
        VaultSetupModeRequest {
            mode: "device-seamless".into(),
            master_password: String::new(),
            enable_hello: false,
            require_verify_on_reveal: true,
            require_hardware_hello: false,
        },
        || crate::vault_hello::HelloVerificationOutcome::Verified,
    );
    assert!(setup.ok);
    vault
        .lock()
        .unwrap()
        .save(aether_core::models::VaultEntry {
            id: String::new(),
            title: "GitLab".into(),
            origin: "https://gitlab.com".into(),
            username: "dev@example.com".into(),
            password: "GitLabSecret#2026".into(),
            notes: Some("ssh backup".into()),
            created_at: 0,
            updated_at: 0,
            last_used_at: None,
            totp_secret: Some("JBSWY3DPEHPK3PXP".into()),
            password_updated_at: 0,
            favorite: false,
            tags: vec!["dev".into()],
            category: Some("login".into()),
        })
        .unwrap();
    vault
        .lock()
        .unwrap()
        .save(aether_core::models::VaultEntry {
            id: String::new(),
            title: "Private Note".into(),
            origin: String::new(),
            username: String::new(),
            password: String::new(),
            notes: Some("Top secret note".into()),
            created_at: 0,
            updated_at: 0,
            last_used_at: None,
            totp_secret: None,
            password_updated_at: 0,
            favorite: true,
            tags: Vec::new(),
            category: Some("note".into()),
        })
        .unwrap();

    // Export denied when requireVerifyOnReveal is true and verification fails
    let denied = export_passwords_with(&vault, "csv", || {
        crate::vault_hello::HelloVerificationOutcome::Canceled
    });
    assert_eq!(denied["ok"], json!(false));

    // Export CSV & JSON exclude notes and CSV round-trips via parse_passwords_import
    let csv_out = export_passwords_with(&vault, "csv", || {
        crate::vault_hello::HelloVerificationOutcome::Verified
    });
    assert_eq!(csv_out["ok"], json!(true));
    assert_eq!(csv_out["count"], json!(1));
    let csv_str = csv_out["content"].as_str().unwrap();
    assert!(!csv_str.contains("Top secret note"));
    let parsed_import = aether_core::importer::parse_passwords_import(csv_str).unwrap();
    assert_eq!(parsed_import.len(), 1);
    assert_eq!(parsed_import[0].origin, "https://gitlab.com");
    assert_eq!(parsed_import[0].password, "GitLabSecret#2026");

    // Formula injection neutralization check
    assert_eq!(super::helpers::csv_escape_safe("=SUM(A1)"), "'=SUM(A1)");
    assert_eq!(super::helpers::csv_escape_safe("+cmd"), "'+cmd");
    assert_eq!(super::helpers::csv_escape_safe("-1"), "'-1");
    assert_eq!(super::helpers::csv_escape_safe("@evil"), "'@evil");

    let json_out = export_passwords_with(&vault, "json", || {
        crate::vault_hello::HelloVerificationOutcome::Verified
    });
    assert_eq!(json_out["ok"], json!(true));
    assert_eq!(json_out["count"], json!(1));

    // Disabling requireVerifyOnReveal (true -> false) in device-seamless MUST require OS verification!
    let disable_denied = switch_mode_off_lock(
        &vault,
        &kdf_lock,
        &write_gen,
        &in_flight,
        15,
        VaultSwitchModeRequest {
            target_mode: "device-seamless".into(),
            current_password: String::new(),
            new_password: String::new(),
            enable_hello: false,
            require_verify_on_reveal: Some(false),
            require_hardware_hello: None,
        },
        || crate::vault_hello::HelloVerificationOutcome::Canceled,
    );
    assert!(!disable_denied.ok);
    assert_eq!(disable_denied.status.require_verify_on_reveal, Some(true));

    let disable_allowed = switch_mode_off_lock(
        &vault,
        &kdf_lock,
        &write_gen,
        &in_flight,
        15,
        VaultSwitchModeRequest {
            target_mode: "device-seamless".into(),
            current_password: String::new(),
            new_password: String::new(),
            enable_hello: false,
            require_verify_on_reveal: Some(false),
            require_hardware_hello: None,
        },
        || crate::vault_hello::HelloVerificationOutcome::Verified,
    );
    assert!(disable_allowed.ok);
    assert_eq!(disable_allowed.status.require_verify_on_reveal, Some(false));

    // Switch: device-seamless -> device-hello (wipes vault.devicekey.json, returns recoveryKey)
    let to_hello = switch_mode_off_lock(
        &vault,
        &kdf_lock,
        &write_gen,
        &in_flight,
        15,
        VaultSwitchModeRequest {
            target_mode: "device-hello".into(),
            current_password: String::new(),
            new_password: String::new(),
            enable_hello: false,
            require_verify_on_reveal: None,
            require_hardware_hello: None,
        },
        || crate::vault_hello::HelloVerificationOutcome::Verified,
    );
    assert!(to_hello.ok, "to_hello failed: {:?}", to_hello.error);
    assert_eq!(
        to_hello.status.protection_mode.as_deref(),
        Some("device-hello")
    );
    assert!(!crate::vault_hello::device_key_file_path(&dir).exists());
    let recovery_key = to_hello.recovery_key.expect("recoveryKey returned once");
    assert!(recovery_key.starts_with("AETH-"));

    // Lock and unlock with valid recovery key
    vault.lock().unwrap().lock();
    let (rk_ok, rk_st) =
        unlock_device_off_lock(&vault, &kdf_lock, &write_gen, Some(recovery_key.clone()));
    assert_eq!(rk_ok, Ok(true));
    assert!(rk_st.unlocked);
    assert_eq!(vault.lock().unwrap().list(None).len(), 2);

    // SEC-14: requireHardwareHello=true rejects switch to device-hello when TPM KSP is unavailable
    let hw_reject = switch_mode_off_lock(
        &vault,
        &kdf_lock,
        &write_gen,
        &in_flight,
        15,
        VaultSwitchModeRequest {
            target_mode: "device-hello".into(),
            current_password: String::new(),
            new_password: String::new(),
            enable_hello: false,
            require_verify_on_reveal: None,
            require_hardware_hello: Some(true),
        },
        || crate::vault_hello::HelloVerificationOutcome::Verified,
    );
    assert!(!hw_reject.ok);
    assert!(hw_reject
        .error
        .as_deref()
        .is_some_and(|e| e.contains("requireHardwareHello")));

    // Switch: device-hello -> master-password (wipes passwordless vault.hello.json)
    let to_master = switch_mode_off_lock(
        &vault,
        &kdf_lock,
        &write_gen,
        &in_flight,
        15,
        VaultSwitchModeRequest {
            target_mode: "master-password".into(),
            current_password: String::new(),
            new_password: "NewMasterPassword#2026".into(),
            enable_hello: false,
            require_verify_on_reveal: None,
            require_hardware_hello: None,
        },
        || crate::vault_hello::HelloVerificationOutcome::Unavailable,
    );
    assert!(to_master.ok, "to_master failed: {:?}", to_master.error);
    assert_eq!(
        to_master.status.protection_mode.as_deref(),
        Some("master-password")
    );
    assert_eq!(to_master.status.has_master_password, Some(true));
    assert!(!crate::vault_hello::hello_file_path(&dir).exists());

    // Leaving master-password requires currentPassword
    let bad_leave = switch_mode_off_lock(
        &vault,
        &kdf_lock,
        &write_gen,
        &in_flight,
        15,
        VaultSwitchModeRequest {
            target_mode: "device-seamless".into(),
            current_password: "WrongPassword#123".into(),
            new_password: String::new(),
            enable_hello: false,
            require_verify_on_reveal: None,
            require_hardware_hello: None,
        },
        || crate::vault_hello::HelloVerificationOutcome::Unavailable,
    );
    assert!(!bad_leave.ok);

    // Valid switch: master-password -> device-seamless preserves all entries
    let back_seamless = switch_mode_off_lock(
        &vault,
        &kdf_lock,
        &write_gen,
        &in_flight,
        15,
        VaultSwitchModeRequest {
            target_mode: "device-seamless".into(),
            current_password: "NewMasterPassword#2026".into(),
            new_password: String::new(),
            enable_hello: false,
            require_verify_on_reveal: Some(false),
            require_hardware_hello: None,
        },
        || crate::vault_hello::HelloVerificationOutcome::Unavailable,
    );
    assert!(
        back_seamless.ok,
        "back_seamless failed: {:?}",
        back_seamless.error
    );
    assert_eq!(
        back_seamless.status.protection_mode.as_deref(),
        Some("device-seamless")
    );
    assert_eq!(vault.lock().unwrap().list(None).len(), 2);

    // 5 failed recovery key attempts trigger shared lockout
    vault.lock().unwrap().lock();
    for _ in 0..5 {
        let (res, _) =
            unlock_device_off_lock(&vault, &kdf_lock, &write_gen, Some("AETH-BAD".into()));
        assert_eq!(res, Ok(false));
    }
    let (locked_res, locked_st) = unlock_device_off_lock(&vault, &kdf_lock, &write_gen, None);
    assert!(locked_res.is_err());
    assert!(locked_st.locked_until.is_some());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dev_secrets_dotenv_formatter_and_vault_roundtrip_work() {
    use super::handlers_core::format_dotenv_value;
    use aether_vault::{PasskeyAlgorithm, PasswordVault, SshKeyAlgorithm};

    assert_eq!(format_dotenv_value("sk_live_123"), "sk_live_123");
    assert_eq!(format_dotenv_value("hello world #1"), "\"hello world #1\"");
    assert_eq!(format_dotenv_value("a=\"b\"\nc"), "\"a=\\\"b\\\"\\nc\"");
    assert_eq!(format_dotenv_value(""), "\"\"");

    let dir = std::env::temp_dir().join(format!("aether-ipc-dev-secrets-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut vault = PasswordVault::new(dir.join("vault.enc.json"));
    vault.setup("VaultDevSecrets#2026").unwrap();

    let pk = vault
        .create_passkey(
            "example.com",
            "alice@example.com",
            "",
            PasskeyAlgorithm::EdDsa,
        )
        .unwrap();
    assert_eq!(vault.list_passkeys(Some("example.com")).len(), 1);
    assert!(vault.delete_passkey(&pk.id).unwrap());
    assert!(vault.list_passkeys(None).is_empty());

    let ssh = vault
        .create_ssh_key(
            "Laptop",
            SshKeyAlgorithm::Ed25519,
            "alice@host",
            Some("ws-dev"),
        )
        .unwrap();
    let sig = vault.sign_ssh_challenge(&ssh.id, b"commit").unwrap();
    aether_vault::dev_secrets::verify_ssh_signature(&ssh.public_key_openssh, b"commit", &sig)
        .unwrap();
    let raw_hex = "11".repeat(32);
    let imported = vault
        .import_ssh_key(
            "Imported",
            &raw_hex,
            Some(SshKeyAlgorithm::Ed25519),
            "ci",
            Some("ws-dev"),
        )
        .unwrap();
    assert_eq!(vault.list_ssh_keys(Some("ws-dev")).len(), 2);
    assert!(vault.delete_ssh_key(&imported.id).unwrap());
    assert!(vault.delete_ssh_key(&ssh.id).unwrap());

    let sec = vault
        .save_api_secret(
            "ws-dev",
            "Anthropic Key",
            "anthropic",
            Some("ANTHROPIC_API_KEY"),
            "sk-ant-test-value",
            Some("dev key"),
        )
        .unwrap();
    assert_eq!(vault.list_api_secrets(Some("ws-dev")).len(), 1);
    assert_eq!(
        &*vault.get_api_secret_value(&sec.id, "ws-dev").unwrap(),
        "sk-ant-test-value"
    );
    assert!(vault.get_api_secret_value(&sec.id, "ws-other").is_err());
    let exported = vault.export_workspace_env("ws-dev").unwrap();
    assert_eq!(exported.len(), 1);
    assert_eq!(exported[0].0, "ANTHROPIC_API_KEY");
    assert_eq!(&*exported[0].1, "sk-ant-test-value");
    assert!(vault.delete_api_secret(&sec.id).unwrap());

    let _ = std::fs::remove_dir_all(&dir);
}
