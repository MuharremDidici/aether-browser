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
    assert_eq!(absent_json["available"], json!(true));
    assert_eq!(absent_json["enabled"], json!(false));

    std::fs::write(
        dir.join(crate::vault_hello::VAULT_HELLO_FILE),
        r#"{"version":2,"vaultSaltSha256":"abc","sealedKey":"tpm-cng:v2:xyz","createdAt":100,"clearOnLock":false,"protection":"tpm-cng"}"#,
    )
    .unwrap();
    let tpm_json = enrich_hello_status_json(&status, &dir);
    assert_eq!(tpm_json["hardwareBacked"], json!(true));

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
}
