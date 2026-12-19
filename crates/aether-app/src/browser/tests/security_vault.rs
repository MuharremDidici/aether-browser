//! Security, Shield, permissions, forgetful mode, vault, and endpoint validation tests.

use super::super::ipc_security::{
    apply_permission_prompt_response_with, toggle_forgetful_domain_and_persist,
    toggle_forgetful_domain_in_list,
};
use super::super::{
    classify_password_prompt, extract_origin_strict, parse_limiter_update,
    parse_shield_config_update, parse_site_boost_payload, should_auto_show_autofill_picker,
};
use crate::webview2_hooks::{self, PermissionsStore};
use aether_core::models::{ResourceLimiterConfig, ShieldConfig};
use aether_core::storage::StorageManager;
use aether_shield::ShieldEngine;
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[test]
fn extracts_strict_http_https_origins_only() {
    assert_eq!(
        extract_origin_strict("https://accounts.google.com/v3/signin?hl=tr").as_deref(),
        Some("https://accounts.google.com")
    );
    assert_eq!(
        extract_origin_strict("http://localhost:5173/login").as_deref(),
        Some("http://localhost:5173")
    );
    assert_eq!(extract_origin_strict("aether://vault"), None);
    assert_eq!(extract_origin_strict("file:///C:/test.html"), None);
}

#[test]
fn classifies_save_update_and_unchanged_credentials() {
    let existing = vec![(
        "id-1".to_string(),
        "ali@example.com".to_string(),
        "OldPass!1".to_string(),
    )];

    assert_eq!(
        classify_password_prompt(&existing, "ALI@example.com", "OldPass!1"),
        None
    );
    assert_eq!(
        classify_password_prompt(&existing, "ALI@example.com", "NewPass!2"),
        Some(("update".to_string(), Some("id-1".to_string())))
    );
    assert_eq!(
        classify_password_prompt(&existing, "", "NewPass!2"),
        Some(("update".to_string(), Some("id-1".to_string())))
    );
    assert_eq!(
        classify_password_prompt(&existing, "other@example.com", "Another!3"),
        Some(("save".to_string(), None))
    );
}

#[test]
fn never_auto_opens_autofill_picker_without_multiple_unlocked_matches() {
    assert!(!should_auto_show_autofill_picker(true, false, false, 0));
    assert!(!should_auto_show_autofill_picker(true, false, false, 2));
    assert!(!should_auto_show_autofill_picker(true, false, true, 0));
    assert!(!should_auto_show_autofill_picker(true, false, true, 1));
    assert!(!should_auto_show_autofill_picker(true, true, true, 2));
    assert!(!should_auto_show_autofill_picker(false, false, true, 2));
    assert!(should_auto_show_autofill_picker(true, false, true, 2));
}

#[test]
fn invalid_config_payloads_return_err_instead_of_silently_wiping() {
    let bad_boost = json!({ "forceDark": "not-a-bool" });
    assert!(parse_site_boost_payload("https://example.com", &bad_boost).is_err());
    assert!(parse_site_boost_payload("https://example.com", &json!("bad")).is_err());

    let cur_lim = ResourceLimiterConfig {
        cpu_limit_enabled: true,
        cpu_limit_percent: 40,
        ..Default::default()
    };
    assert!(parse_limiter_update(&cur_lim, Some(&json!({ "cpuLimitPercent": "nope" }))).is_err());
    assert!(parse_limiter_update(&cur_lim, Some(&json!(123))).is_err());

    let cur_shield = ShieldConfig::default();
    assert!(
        parse_shield_config_update(&cur_shield, Some(&json!({ "blockAds": "invalid" }))).is_err()
    );
    assert!(parse_shield_config_update(&cur_shield, Some(&json!(["bad"]))).is_err());
}

#[test]
fn forgetful_domain_toggle_normalizes_and_persists() {
    let mut list = Vec::new();
    let (dom, enabled) = toggle_forgetful_domain_in_list(&mut list, "HTTPS://Bank.Example./login");
    assert_eq!(dom, "bank.example");
    assert!(enabled);
    assert_eq!(list, vec!["bank.example".to_string()]);

    let (dom2, enabled2) = toggle_forgetful_domain_in_list(&mut list, "bank.example");
    assert_eq!(dom2, "bank.example");
    assert!(!enabled2);
    assert!(list.is_empty());

    let temp_dir = std::env::temp_dir().join(format!("aether-test-{}", Uuid::new_v4()));
    let mut storage = StorageManager::new(temp_dir.clone());
    let shield = Arc::new(crate::app_runtime::SharedShield::new(ShieldEngine::new(
        ShieldConfig::default(),
    )));

    let (d, en, saved) =
        toggle_forgetful_domain_and_persist(&mut storage, &shield, "https://News.Example/top");
    assert_eq!(d, "news.example");
    assert!(en);
    assert_eq!(saved.shield.forgetful_domains, vec!["news.example"]);
    assert_eq!(
        shield.lock().unwrap().config().forgetful_domains,
        vec!["news.example"]
    );

    let (d_off, en_off, saved_off) =
        toggle_forgetful_domain_and_persist(&mut storage, &shield, "NEWS.example");
    assert_eq!(d_off, "news.example");
    assert!(!en_off);
    assert!(saved_off.shield.forgetful_domains.is_empty());

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn permission_prompt_response_persists_only_when_remembered_non_private_and_valid_id() {
    let temp_dir = std::env::temp_dir().join(format!("aether-perm-test-{}", Uuid::new_v4()));
    let mut storage = StorageManager::new(temp_dir.clone());
    let perms: PermissionsStore = Arc::new(Mutex::new(HashMap::new()));

    let res_invalid = apply_permission_prompt_response_with(
        &mut storage,
        &perms,
        "missing-req",
        "allow",
        true,
        |_, _| None,
    );
    assert_eq!(res_invalid["ok"], json!(false));
    assert!(storage.list_permissions(None).is_empty());

    let res_private = apply_permission_prompt_response_with(
        &mut storage,
        &perms,
        "req-priv",
        "allow",
        true,
        |_, _| {
            Some(webview2_hooks::ResolvedPermissionInfo {
                origin: "https://meet.example".into(),
                permission: "camera".into(),
                is_private: true,
            })
        },
    );
    assert_eq!(res_private["ok"], json!(true));
    assert_eq!(res_private["remember"], json!(false));
    assert!(storage
        .list_permissions(Some("https://meet.example"))
        .is_empty());

    let res_ephemeral = apply_permission_prompt_response_with(
        &mut storage,
        &perms,
        "req-1",
        "allow",
        false,
        |_, _| {
            Some(webview2_hooks::ResolvedPermissionInfo {
                origin: "https://meet.example".into(),
                permission: "camera".into(),
                is_private: false,
            })
        },
    );
    assert_eq!(res_ephemeral["ok"], json!(true));
    assert!(storage
        .list_permissions(Some("https://meet.example"))
        .is_empty());
    assert!(perms.lock().unwrap().is_empty());

    let res_remember = apply_permission_prompt_response_with(
        &mut storage,
        &perms,
        "req-2",
        "allow",
        true,
        |_, _| {
            Some(webview2_hooks::ResolvedPermissionInfo {
                origin: "https://meet.example".into(),
                permission: "microphone".into(),
                is_private: false,
            })
        },
    );
    assert_eq!(res_remember["ok"], json!(true));
    assert_eq!(res_remember["decision"], json!("allow"));
    assert_eq!(res_remember["remember"], json!(true));
    let stored = storage.list_permissions(Some("https://meet.example"));
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].permission, "microphone");
    assert_eq!(stored[0].setting, "allow");
    assert_eq!(
        perms
            .lock()
            .unwrap()
            .get(&("https://meet.example".into(), "microphone".into()))
            .map(String::as_str),
        Some("allow")
    );

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn hibp_breach_check_deduplicates_prefixes_and_ignores_padding() {
    use super::super::ipc_vault::{parse_hibp_range_suffixes, run_hibp_breach_check_with_fetcher};

    let body =
        "1E4C9B93F3F0682250B6CF8331B7EE68FD8:9800000\r\n00000000000000000000000000000000000:0\r\n";
    let map = parse_hibp_range_suffixes(body);
    assert_eq!(
        map.get("1E4C9B93F3F0682250B6CF8331B7EE68FD8"),
        Some(&9_800_000)
    );
    assert!(!map.contains_key("00000000000000000000000000000000000"));

    // "password" -> 5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8
    // "passwore" -> same prefix 5BAA6... with another suffix
    let hashes = vec![
        (
            "e1".to_string(),
            "Entry1".to_string(),
            "5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8".to_string(),
        ),
        (
            "e2".to_string(),
            "Entry2".to_string(),
            "5BAA6AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".to_string(),
        ),
    ];
    let mut queried_prefixes = Vec::new();
    let report = run_hibp_breach_check_with_fetcher(hashes, |prefix| {
        queried_prefixes.push(prefix.to_string());
        Ok(body.to_string())
    });
    assert_eq!(queried_prefixes, vec!["5BAA6".to_string()]);
    assert_eq!(report.checked_count, 2);
    assert_eq!(report.breached_entries.len(), 1);
    assert_eq!(report.breached_entries[0].id, "e1");
    assert_eq!(report.breached_entries[0].count, 9_800_000);
    assert!(report.error.is_none());
}

#[test]
fn private_and_forgetful_tabs_skip_persistent_origin_zoom() {
    use super::super::forgetful::should_persist_origin_zoom;
    let forgetful = vec!["bank.example".to_string()];

    assert!(!should_persist_origin_zoom(
        true,
        "https://docs.example/page",
        &forgetful
    ));
    assert!(!should_persist_origin_zoom(
        false,
        "https://app.bank.example/login",
        &forgetful
    ));
    assert!(should_persist_origin_zoom(
        false,
        "https://docs.example/page",
        &forgetful
    ));
}

#[test]
fn private_screenshot_payload_returns_in_memory_data_url_without_disk_write() {
    let mut fake_png = vec![0u8; 32];
    fake_png[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
    fake_png[12..16].copy_from_slice(b"IHDR");
    fake_png[16..20].copy_from_slice(&640u32.to_be_bytes());
    fake_png[20..24].copy_from_slice(&360u32.to_be_bytes());

    let payload = super::super::ipc_tabs::build_cdp_screenshot_payload(
        "full",
        "aether-priv-test",
        Some(fake_png),
        false,
    );
    assert_eq!(payload["ok"], json!(true));
    assert_eq!(payload["savedPath"], json!(""));
    assert_eq!(payload["path"], json!(""));
    assert_eq!(payload["savedToDisk"], json!(false));
    assert_eq!(payload["width"], json!(640));
    assert_eq!(payload["height"], json!(360));
    assert!(payload["dataUrl"]
        .as_str()
        .unwrap_or("")
        .starts_with("data:image/png;base64,"));
}

#[test]
fn open_startup_urls_filters_unsafe_or_unrecognized_args() {
    let filtered = super::super::session_restore::filter_startup_urls(&[
        "https://example.com/docs".into(),
        "javascript:alert(1)".into(),
        "data:text/html,<script>alert(1)</script>".into(),
        "file:///C:/Windows/System32/cmd.exe".into(),
        "aether://settings".into(),
        "   ".into(),
    ]);
    assert_eq!(
        filtered,
        vec![
            "https://example.com/docs".to_string(),
            "aether://settings".to_string(),
        ]
    );
}

#[test]
fn global_shield_enabled_hint_is_driven_solely_by_config_not_cosmetic_scripts() {
    use crate::webview2_hooks::resource_filter::{set_shield_enabled_hint, shield_enabled_hint};

    let cfg = ShieldConfig {
        enabled: true,
        custom_whitelist: vec!["whitelisted.example".into()],
        ..Default::default()
    };
    let shield = ShieldEngine::new(cfg);

    set_shield_enabled_hint(shield.config().enabled);
    assert!(shield_enabled_hint());
    // Whitelisted site returns empty cosmetic script, yet global Shield remains enabled.
    assert!(shield
        .cosmetic_script("https://whitelisted.example/")
        .is_empty());
    assert!(shield_enabled_hint());

    set_shield_enabled_hint(false);
    assert!(!shield_enabled_hint());
    // Restore default true so parallel tests in same process see enabled Shield.
    set_shield_enabled_hint(true);
}

#[test]
fn ai_list_models_validates_loopback_http_and_public_https_endpoints() {
    use super::super::ipc_media_ai::validate_ollama_list_models_endpoint;

    assert_eq!(
        validate_ollama_list_models_endpoint("").unwrap(),
        "http://127.0.0.1:11434"
    );
    assert!(validate_ollama_list_models_endpoint("http://127.0.0.1:11434").is_ok());
    assert!(validate_ollama_list_models_endpoint("http://localhost:11434").is_ok());
    assert!(validate_ollama_list_models_endpoint("http://[::1]:11434").is_ok());
    assert!(validate_ollama_list_models_endpoint("https://ollama.example.com").is_ok());

    // Non-loopback http:// and private/internal/metadata https:// rejected
    assert!(validate_ollama_list_models_endpoint("http://192.168.1.50:11434").is_err());
    assert!(validate_ollama_list_models_endpoint("http://ollama.example.com:11434").is_err());
    assert!(validate_ollama_list_models_endpoint("https://10.0.0.5:11434").is_err());
    assert!(validate_ollama_list_models_endpoint("https://169.254.169.254/latest").is_err());
    assert!(validate_ollama_list_models_endpoint("https://metadata.google.internal").is_err());

    // Credentials, query, fragment, and non-HTTP schemes rejected
    assert!(validate_ollama_list_models_endpoint("http://user:pass@localhost:11434").is_err());
    assert!(validate_ollama_list_models_endpoint("http://localhost:11434?x=1").is_err());
    assert!(validate_ollama_list_models_endpoint("http://localhost:11434#frag").is_err());
    assert!(validate_ollama_list_models_endpoint("file:///C:/Windows/win.ini").is_err());
}

#[test]
fn set_site_override_normalizes_host_before_merging_and_storing() {
    use super::super::ipc_security::parse_site_override_payload;
    use aether_core::models::SiteShieldOverride;

    let mut existing = SiteShieldOverride::for_host("example.com");
    existing.block_ads = false;

    let (norm_host, parsed) = parse_site_override_payload(
        "HTTPS://Example.COM./login?q=1",
        Some(&existing),
        Some(&json!({ "blockScripts": true })),
    )
    .expect("valid host should normalize and merge");

    assert_eq!(norm_host, "example.com");
    let ov = parsed.expect("override payload present");
    assert_eq!(ov.host, "example.com");
    assert!(!ov.block_ads);
    assert!(ov.block_scripts);

    let (del_host, del_ov) =
        parse_site_override_payload("https://Example.COM.", None, None).unwrap();
    assert_eq!(del_host, "example.com");
    assert!(del_ov.is_none());

    assert!(parse_site_override_payload("   ", None, None).is_err());
}

#[test]
fn vault_password_rotation_runs_off_lock_and_preserves_unlocked_state() {
    use super::super::ipc_vault::rotate_master_password_off_lock;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    let temp_dir = std::env::temp_dir().join(format!("aether-vault-rot-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let vault_path = temp_dir.join("vault.enc.json");

    let mut initial = aether_vault::PasswordVault::new(vault_path.clone());
    initial.setup("OldMasterPass!123").unwrap();
    assert!(initial.is_unlocked());

    let vault = Arc::new(Mutex::new(initial));
    let kdf_lock = Arc::new(Mutex::new(()));
    let write_gen = Arc::new(AtomicU64::new(0));
    let in_flight = Arc::new(AtomicBool::new(false));

    // Wrong current password fails cleanly and resets in_flight.
    let (bad_res, _) = rotate_master_password_off_lock(
        &vault,
        &kdf_lock,
        &write_gen,
        &in_flight,
        "WrongPassword!999",
        "NewMasterPass!456",
    );
    assert!(bad_res.is_err());
    assert!(!in_flight.load(Ordering::Acquire));
    assert_eq!(write_gen.load(Ordering::Acquire), 0);

    // Valid password rotation runs off vault.lock() and preserves unlocked state.
    let v_bg = Arc::clone(&vault);
    let k_bg = Arc::clone(&kdf_lock);
    let g_bg = Arc::clone(&write_gen);
    let f_bg = Arc::clone(&in_flight);
    let handle = std::thread::spawn(move || {
        rotate_master_password_off_lock(
            &v_bg,
            &k_bg,
            &g_bg,
            &f_bg,
            "OldMasterPass!123",
            "NewMasterPass!456",
        )
    });

    // While scrypt is running, vault.lock() must remain acquirable by readers/UI.
    let mut unlocked_read_succeeded = false;
    for _ in 0..50 {
        if let Ok(guard) = vault.try_lock() {
            let _ = guard.status();
            unlocked_read_succeeded = true;
            if in_flight.load(Ordering::Acquire) {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let (ok_res, status) = handle.join().expect("rotation worker finished");
    assert!(ok_res.is_ok(), "rotation should succeed: {ok_res:?}");
    assert!(unlocked_read_succeeded);
    assert!(
        status.unlocked,
        "unlocked vault must remain unlocked after rotation"
    );
    assert!(!in_flight.load(Ordering::Acquire));
    assert_eq!(write_gen.load(Ordering::Acquire), 1);

    // Fresh instance loaded from disk unlocks with new password and rejects old password.
    let mut reopened = aether_vault::PasswordVault::new(vault_path);
    assert!(!reopened.unlock("OldMasterPass!123").unwrap());
    assert!(reopened.unlock("NewMasterPass!456").unwrap());

    let _ = std::fs::remove_dir_all(&temp_dir);
}
