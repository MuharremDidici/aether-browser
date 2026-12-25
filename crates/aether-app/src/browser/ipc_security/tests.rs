use super::helpers::{
    build_security_audit_payload_with, parse_shield_config_update, parse_site_override_payload,
    rebuild_shield_off_thread_and_swap,
};
use crate::app_runtime::SharedShield;
use aether_core::models::{ShieldConfig, VaultStatus};
use aether_shield::ShieldEngine;
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

#[test]
fn parse_ipc_message_identifies_panic_burn_channel_without_reparse() {
    let valid = r#"{"id":"req-99","channel":"security:panic-burn","args":[]}"#;
    let parsed = super::super::parse_ipc_message(valid).expect("valid IPC message");
    assert_eq!(parsed.id, "req-99");
    assert_eq!(parsed.channel, "security:panic-burn");

    let other = r#"{"id":"req-100","channel":"security:get-audit","args":[]}"#;
    let parsed_other = super::super::parse_ipc_message(other).expect("valid IPC message");
    assert_ne!(parsed_other.channel, "security:panic-burn");
    assert!(super::super::parse_ipc_message("not json").is_none());
}

#[test]
fn parse_shield_config_and_site_override_validate_inputs() {
    let base = ShieldConfig::default();
    let updated = parse_shield_config_update(
        &base,
        Some(&json!({ "httpsOnly": true, "blockTrackers": false })),
    )
    .expect("valid shield patch");
    assert!(updated.https_only);
    assert!(!updated.block_trackers);

    assert!(parse_shield_config_update(&base, Some(&json!("bad"))).is_err());

    let (host, ov) = parse_site_override_payload(
        "HTTPS://Sub.Example.COM:8443/path",
        None,
        Some(&json!({ "blockAds": false })),
    )
    .expect("valid override");
    assert_eq!(host, "sub.example.com");
    assert!(!ov.unwrap().block_ads);
    assert!(parse_site_override_payload("   ", None, None).is_err());
}

#[test]
fn security_audit_payload_reports_honest_runtime_flags() {
    let dir = std::env::temp_dir().join(format!("aether-audit-test-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();

    let cfg = ShieldConfig {
        enabled: true,
        https_only: false,
        anti_fingerprint: true,
        smartscreen_enabled: false,
        strict_tracking_prevention: true,
        strict_origin_isolation: true,
        ..Default::default()
    };
    let vault_status = VaultStatus {
        initialized: true,
        unlocked: false,
        entry_count: 3,
        uses_safe_storage: false,
        auto_lock_minutes: 15,
        failed_attempts: 0,
        locked_until: None,
        hello_available: Some(true),
        hello_enabled: Some(false),
        protection_mode: None,
        has_master_password: None,
        require_verify_on_reveal: None,
        cards_count: None,
        addresses_count: None,
        passkeys_count: None,
        notes_count: None,
    };

    let payload = build_security_audit_payload_with(&cfg, vault_status, &dir, true, false);
    assert_eq!(payload["cspEnforced"], json!(true));
    assert_eq!(payload["sandboxEnabled"], json!(true));
    assert_eq!(payload["contextIsolation"], json!(true));
    assert_eq!(payload["nodeIntegrationDisabled"], json!(true));
    assert_eq!(payload["httpsOnly"], json!(false));
    assert_eq!(payload["antiFingerprint"], json!(true));
    assert_eq!(payload["shieldEnabled"], json!(true));
    assert_eq!(payload["smartscreenEnabled"], json!(false));
    assert_eq!(payload["strictTrackingPrevention"], json!(true));
    assert_eq!(payload["strictOriginIsolation"], json!(true));
    assert_eq!(payload["ed25519KeyConfigured"], json!(true));
    assert_eq!(payload["authenticodeSigned"], json!(false));
    assert_eq!(payload["helloHardwareBacked"], json!(false));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rebuild_shield_off_thread_and_swap_updates_engine_and_preserves_concurrent_flags() {
    let dir = std::env::temp_dir().join(format!("aether-shield-swap-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let shield = Arc::new(SharedShield::new(ShieldEngine::new_empty(
        ShieldConfig::default(),
    )));

    let target = ShieldConfig {
        custom_blocklist: vec!["||ads.invalid^".to_string()],
        ..Default::default()
    };
    let (total, _lists, _js, _stats, applied) =
        rebuild_shield_off_thread_and_swap(&shield, &dir, target);
    assert!(total > 0);
    assert_eq!(applied.custom_blocklist, vec!["||ads.invalid^".to_string()]);
    assert_eq!(
        shield.read().unwrap().config().custom_blocklist,
        vec!["||ads.invalid^".to_string()]
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn site_permission_validation_enforces_strict_allowlists() {
    use super::helpers::validate_site_permission_entry;

    assert_eq!(
        validate_site_permission_entry("camera", "allow").unwrap(),
        ("camera".to_string(), "allow")
    );
    assert_eq!(
        validate_site_permission_entry("notifications", "deny").unwrap(),
        ("notifications".to_string(), "deny")
    );
    assert_eq!(
        validate_site_permission_entry("openExternal:mailto", "ask").unwrap(),
        ("openExternal:mailto".to_string(), "ask")
    );

    assert!(validate_site_permission_entry("arbitrary-key", "allow").is_err());
    assert!(validate_site_permission_entry("other", "allow").is_err());
    assert!(validate_site_permission_entry("openExternal:file", "allow").is_err());
    assert!(validate_site_permission_entry("openExternal:MAILTO", "allow").is_err());
    assert!(validate_site_permission_entry("camera", "yes").is_err());
    assert!(validate_site_permission_entry("camera", "ALLOW").is_err());
    assert!(validate_site_permission_entry("", "deny").is_err());
}
