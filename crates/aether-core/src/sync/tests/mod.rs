//! Unit tests for Sync v1 crypto, sanitization, CRDT merge, and persistence.

use std::fs;

use proptest::prelude::*;
use uuid::Uuid;

use crate::models::{HistoryEntry, SavedTab, Workspace};
use crate::storage::StorageManager;

use super::sanitize::sanitize_snapshot_on_import;
use super::*;
use byos_tests::make_test_sync_state;

mod byos_tests;
mod delta_v2_tests;

#[test]
fn rfc5869_hkdf_sha256_test_vector_1() {
    // RFC 5869 Appendix A.1
    let ikm = [0x0bu8; 22];
    let salt: [u8; 13] = [
        0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c,
    ];
    let info: [u8; 10] = [0xf0, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9];
    let expected_prk: [u8; 32] = [
        0x07, 0x77, 0x09, 0x36, 0x2c, 0x2e, 0x32, 0xdf, 0x0d, 0xdc, 0x3f, 0x0d, 0xc4, 0x7b, 0xba,
        0x63, 0x90, 0xb6, 0xc7, 0x3b, 0xb5, 0x0f, 0x9c, 0x31, 0x22, 0xec, 0x84, 0x4a, 0xd7, 0xc2,
        0xb3, 0xe5,
    ];
    let expected_okm: [u8; 42] = [
        0x3c, 0xb2, 0x5f, 0x25, 0xfa, 0xac, 0xd5, 0x7a, 0x90, 0x43, 0x4f, 0x64, 0xd0, 0x36, 0x2f,
        0x2a, 0x2d, 0x2d, 0x0a, 0x90, 0xcf, 0x1a, 0x5a, 0x4c, 0x5d, 0xb0, 0x2d, 0x56, 0xec, 0xc4,
        0xc5, 0xbf, 0x34, 0x00, 0x72, 0x08, 0xd5, 0xb8, 0x87, 0x18, 0x58, 0x65,
    ];
    let prk = hkdf_sha256_extract(&salt, &ikm);
    assert_eq!(*prk, expected_prk);
    let mut okm = [0u8; 42];
    hkdf_sha256_expand(&prk, &info, &mut okm).unwrap();
    assert_eq!(okm, expected_okm);
}

#[test]
fn recovery_secret_checksum_and_short_passphrase_enforced() {
    let sec = generate_recovery_secret();
    assert!(parse_and_normalize_recovery_secret(&sec).is_ok());

    let mut tampered = sec.to_string();
    let last = tampered.pop().unwrap();
    tampered.push(if last == 'A' { 'B' } else { 'A' });
    assert!(parse_and_normalize_recovery_secret(&tampered).is_err());

    assert!(normalize_sync_secret("short-pw", false).is_err());
    assert!(normalize_sync_secret("correct-horse-battery", false).is_ok());
}

#[test]
fn envelope_roundtrip_and_tamper_aad_kdf_bounds_rejected() {
    let mut snap = SyncSnapshot::default();
    snap.bookmarks.insert(
        "bm-1".into(),
        SyncRecord {
            id: "bm-1".into(),
            updated_at: 1000,
            deleted: false,
            deleted_at: None,
            device_id: "dev-a".into(),
            payload: Some(SyncedBookmark {
                id: "bm-1".into(),
                title: "Example".into(),
                url: "https://example.com".into(),
                favicon: None,
                folder: "Bookmarks Bar".into(),
                created_at: 1000,
            }),
        },
    );

    let pass = "ultra-secure-sync-passphrase";
    let env = seal_snapshot_with_passphrase(&snap, pass, false, "dev-a", 1, 5000).unwrap();
    let opened = open_envelope_with_passphrase(&env, pass, false).unwrap();
    assert_eq!(opened, snap);

    // Wrong passphrase rejected
    assert!(open_envelope_with_passphrase(&env, "wrong-passphrase-1234", false).is_err());

    // Tamper revision (AAD mismatch + MAC mismatch)
    let mut bad_rev = env.clone();
    bad_rev.revision += 1;
    assert!(open_envelope_with_passphrase(&bad_rev, pass, false).is_err());

    // KDF DoS attack (log_n = 28 -> rejected before allocation)
    let mut kdf_bomb = env.clone();
    kdf_bomb.kdf.log_n = 28;
    assert!(validate_envelope_structure(&kdf_bomb).is_err());
    assert!(open_envelope_with_passphrase(&kdf_bomb, pass, false).is_err());

    // Size DoS attack (> 32 MiB rejected)
    let huge = vec![b' '; MAX_SYNC_BUNDLE_BYTES + 1];
    assert!(parse_and_validate_envelope_bytes(&huge).is_err());
}

#[test]
fn snapshot_strips_secrets_local_paths_private_workspaces_and_unsafe_urls() {
    let dir = std::env::temp_dir().join(format!("aether-sync-strip-{}", Uuid::new_v4()));
    let mut storage = StorageManager::new(dir.clone());

    let mut settings = storage.settings();
    settings.theme = "nord".into();
    settings.ai_api_key = "sk-super-secret-api-key".into();
    settings.ai_api_key_configured = true;
    settings.download_directory = "C:\\Users\\Alice\\Downloads".into();
    settings.tunnel.custom_proxy_url = "http://user:pass@proxy.example:8080".into();
    settings.ntp_widgets.custom_wallpaper_url = "file:///C:/secret.png".into();
    storage.update_settings(settings);

    let mut ws = storage.workspaces();
    ws.push(Workspace {
        id: "ws-priv".into(),
        name: "Ephemeral".into(),
        icon: "eye-off".into(),
        color: "rose".into(),
        partition: "private:ephemeral".into(),
        is_private: true,
        strict_isolation: true,
        theme_override: None,
        accent_override: None,
        route_mode: "direct".into(),
        locked_by_biometric: false,
        biometric_auto_lock_minutes: 0,
        biometric_lock_on_blur: false,
        external_agent_policy: "blocked".into(),
        routing_rules: Vec::new(),
    });
    ws.push(Workspace {
        id: "ws-custom".into(),
        name: "Design".into(),
        icon: "palette".into(),
        color: "cyan".into(),
        partition: "persist:ws-custom".into(),
        is_private: false,
        strict_isolation: true,
        theme_override: Some("dark".into()),
        accent_override: None,
        route_mode: "direct".into(),
        locked_by_biometric: false,
        biometric_auto_lock_minutes: 0,
        biometric_lock_on_blur: false,
        external_agent_policy: "read-only".into(),
        routing_rules: Vec::new(),
    });
    storage.save_workspaces(ws).unwrap();
    storage.add_bookmark(
        "Safe".into(),
        "https://example.org".into(),
        "Bar".into(),
        Some("https://example.org/icon.png".into()),
    );
    storage.flush();

    let mut state = SyncLocalState::default();
    reconcile_local_storage(&mut state, &storage, 10_000);
    let json = serde_json::to_string(&state.records).unwrap();
    assert!(!json.contains("sk-super-secret-api-key"));
    assert!(!json.contains("C:\\\\Users\\\\Alice"));
    assert!(!json.contains("user:pass@proxy"));
    assert!(!json.contains("file:///C:/secret.png"));
    assert!(!json.contains("ws-priv"));
    assert!(json.contains("ws-custom"));
    assert!(json.contains("nord"));

    // Inject malicious remote bookmark & private workspace on import -> must be stripped
    let mut malicious = state.records.clone();
    malicious.bookmarks.insert(
        "bm-xss".into(),
        SyncRecord {
            id: "bm-xss".into(),
            updated_at: 99_999,
            deleted: false,
            deleted_at: None,
            device_id: "evil".into(),
            payload: Some(SyncedBookmark {
                id: "bm-xss".into(),
                title: "XSS".into(),
                url: "javascript:alert(1)".into(),
                favicon: Some("data:image/svg+xml,<svg/>".into()),
                folder: "Bar".into(),
                created_at: 99_999,
            }),
        },
    );
    let sanitized = sanitize_snapshot_on_import(&malicious);
    assert!(!sanitized.bookmarks.contains_key("bm-xss"));

    drop(storage);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn settings_per_field_lww_preserves_concurrent_edits_and_tombstone_gc() {
    let mut snap_a = SyncSnapshot::default();
    snap_a.settings.insert(
        "theme".into(),
        SyncRecord {
            id: "theme".into(),
            updated_at: 2000,
            deleted: false,
            deleted_at: None,
            device_id: "dev-a".into(),
            payload: Some(serde_json::json!("nord")),
        },
    );
    snap_a.settings.insert(
        "language".into(),
        SyncRecord {
            id: "language".into(),
            updated_at: 0,
            deleted: false,
            deleted_at: None,
            device_id: "dev-a".into(),
            payload: Some(serde_json::json!("tr")),
        },
    );

    let mut snap_b = SyncSnapshot::default();
    snap_b.settings.insert(
        "theme".into(),
        SyncRecord {
            id: "theme".into(),
            updated_at: 0,
            deleted: false,
            deleted_at: None,
            device_id: "dev-b".into(),
            payload: Some(serde_json::json!("dark")),
        },
    );
    snap_b.settings.insert(
        "language".into(),
        SyncRecord {
            id: "language".into(),
            updated_at: 1500,
            deleted: false,
            deleted_at: None,
            device_id: "dev-b".into(),
            payload: Some(serde_json::json!("en")),
        },
    );

    let ab = merge_snapshots(&snap_a, &snap_b);
    let ba = merge_snapshots(&snap_b, &snap_a);
    assert_eq!(ab, ba);
    assert_eq!(
        ab.settings["theme"].payload,
        Some(serde_json::json!("nord"))
    );
    assert_eq!(
        ab.settings["language"].payload,
        Some(serde_json::json!("en"))
    );

    // Tombstone GC after 30 days
    let mut gc_snap = SyncSnapshot::default();
    gc_snap.bookmarks.insert(
        "old-del".into(),
        SyncRecord {
            id: "old-del".into(),
            updated_at: 1000,
            deleted: true,
            deleted_at: Some(1000),
            device_id: "dev-a".into(),
            payload: None,
        },
    );
    prune_expired_tombstones(&mut gc_snap, 1000 + TOMBSTONE_TTL_MS + 1);
    assert!(gc_snap.bookmarks.is_empty());
}

#[test]
fn sync_state_dpapi_roundtrip_and_legacy_plaintext_migration() {
    let dir = std::env::temp_dir().join(format!("aether-sync-dpapi-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();

    let (mut state, _, _) = make_test_sync_state("dpapi-roundtrip-passphrase");
    state.revision = 7;
    state.last_remote_revision = 7;
    state.endpoint_url = Some("https://vault-sync.private-domain.example/sync".into());
    state.remote_etag = Some("\"etag-7\"".into());
    state.records.bookmarks.insert(
        "bm-secret".into(),
        SyncRecord {
            id: "bm-secret".into(),
            updated_at: 9000,
            deleted: false,
            deleted_at: None,
            device_id: state.device_id.clone(),
            payload: Some(SyncedBookmark {
                id: "bm-secret".into(),
                title: "SecretBookmarkTitle".into(),
                url: "https://secret-bookmark.example".into(),
                favicon: None,
                folder: "Bar".into(),
                created_at: 9000,
            }),
        },
    );

    save_sync_state(&dir, &state).unwrap();
    let state_path = dir.join("sync.state.json");
    let disk_raw = fs::read_to_string(&state_path).unwrap();
    assert!(disk_raw.starts_with(SYNC_STATE_MAGIC_PREFIX));
    assert!(!disk_raw.contains("vault-sync.private-domain.example"));
    assert!(!disk_raw.contains("SecretBookmarkTitle"));
    assert!(!disk_raw.contains("secret-bookmark.example"));

    let loaded = load_sync_state(&dir);
    assert_eq!(loaded.device_id, state.device_id);
    assert_eq!(loaded.revision, 7);
    assert_eq!(loaded.last_remote_revision, 7);
    assert_eq!(loaded.endpoint_url, state.endpoint_url);
    assert_eq!(loaded.remote_etag, state.remote_etag);
    assert!(loaded.records.bookmarks.contains_key("bm-secret"));

    // Write legacy plaintext JSON and verify load_sync_state migrates it to encrypted on disk
    let legacy_json = serde_json::to_string_pretty(&state).unwrap();
    assert!(legacy_json.starts_with('{'));
    fs::write(&state_path, &legacy_json).unwrap();

    let migrated = load_sync_state(&dir);
    assert_eq!(migrated.revision, 7);
    assert!(migrated.records.bookmarks.contains_key("bm-secret"));
    let after_migration = fs::read_to_string(&state_path).unwrap();
    assert!(after_migration.starts_with(SYNC_STATE_MAGIC_PREFIX));
    assert!(!after_migration.contains("SecretBookmarkTitle"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn strict_update_signature_excluded_and_unauthenticated_endpoint_exposed() {
    assert!(!SYNCED_SETTINGS_KEYS.contains(&"strictUpdateSignature"));

    let dir = std::env::temp_dir().join(format!("aether-sync-sig-{}", Uuid::new_v4()));
    let mut storage = StorageManager::new(dir.clone());
    let mut settings = storage.settings();
    settings.strict_update_signature = false;
    settings.theme = "nord".into();
    storage.update_settings(settings);

    let mut state = SyncLocalState::default();
    reconcile_local_storage(&mut state, &storage, 1000);
    assert!(!state.records.settings.contains_key("strictUpdateSignature"));
    assert!(state.records.settings.contains_key("theme"));

    // Reset local strict_update_signature = true and import malicious remote snapshot trying to disable it
    let mut reset_settings = storage.settings();
    reset_settings.strict_update_signature = true;
    storage.update_settings(reset_settings);

    let mut remote_snap = SyncSnapshot::default();
    remote_snap.settings.insert(
        "strictUpdateSignature".into(),
        SyncRecord {
            id: "strictUpdateSignature".into(),
            updated_at: 99_999,
            deleted: false,
            deleted_at: None,
            device_id: "evil-device".into(),
            payload: Some(serde_json::json!(false)),
        },
    );
    let sanitized = sanitize_snapshot_on_import(&remote_snap);
    assert!(!sanitized.settings.contains_key("strictUpdateSignature"));
    storage.apply_synced_snapshot(&remote_snap, &SyncCollectionsConfig::default());
    assert!(storage.settings_ref().strict_update_signature);

    // SyncStatus unauthenticated_endpoint & auto_sync_enabled checks
    let mut s = SyncLocalState::default();
    assert!(!s.to_status(false).unauthenticated_endpoint);
    assert!(!s.to_status(false).auto_sync_enabled);

    s.endpoint_url = Some("https://sync.example.com".into());
    assert!(s.to_status(false).unauthenticated_endpoint);
    assert!(!s.to_status(false).auto_sync_enabled);

    s.kdf = Some(SyncKdfMeta::new_scrypt(&[1u8; SYNC_SALT_LEN]));
    s.namespace_id = Some("0123456789abcdef0123456789abcdef".into());
    s.encrypted_root_key = Some("dpapi:v1:dummy".into());
    assert!(s.to_status(false).auto_sync_enabled);
    assert!(s.to_status(false).unauthenticated_endpoint);

    s.encrypted_bearer_token = Some("dpapi:v1:token".into());
    assert!(!s.to_status(false).unauthenticated_endpoint);
    assert!(s.to_status(false).auto_sync_enabled);

    drop(storage);
    let _ = fs::remove_dir_all(&dir);
}

fn arb_bookmark_record() -> impl Strategy<Value = SyncRecord<SyncedBookmark>> {
    (
        prop_oneof![Just("id-1"), Just("id-2"), Just("id-3")],
        0u64..10_000,
        any::<bool>(),
        prop::option::of(0u64..10_000),
        prop_oneof![Just("dev-a"), Just("dev-b"), Just("dev-c")],
        prop_oneof![Just("Title A"), Just("Title B")],
    )
        .prop_map(|(id, updated_at, deleted, deleted_at, dev, title)| {
            let payload = if deleted {
                None
            } else {
                Some(SyncedBookmark {
                    id: id.to_string(),
                    title: title.to_string(),
                    url: "https://example.com".to_string(),
                    favicon: None,
                    folder: "Bar".to_string(),
                    created_at: updated_at,
                })
            };
            SyncRecord {
                id: id.to_string(),
                updated_at,
                deleted,
                deleted_at,
                device_id: dev.to_string(),
                payload,
            }
        })
}

proptest! {
    #[test]
    fn proptest_lww_merge_commutative_associative_idempotent(
        a in arb_bookmark_record(),
        b in arb_bookmark_record(),
        c in arb_bookmark_record(),
    ) {
        // Idempotency
        prop_assert_eq!(merge_record(&a, &a), a.clone());
        // Commutativity
        prop_assert_eq!(merge_record(&a, &b), merge_record(&b, &a));
        // Associativity
        let ab_c = merge_record(&merge_record(&a, &b), &c);
        let a_bc = merge_record(&a, &merge_record(&b, &c));
        prop_assert_eq!(ab_c, a_bc);
    }
}

#[test]
fn sync_payload_and_entity_selection_backward_compat_and_sanitization() {
    // Legacy JSON missing history/openTabs/vault deserializes cleanly with defaults
    let sel: SyncEntitySelection = serde_json::from_str(
        r#"{"bookmarks":true,"settings":false,"workspaces":true,"readingList":true}"#,
    )
    .unwrap();
    assert!(!sel.history);
    assert!(!sel.open_tabs);
    assert!(!sel.vault);

    let mut payload = SyncPayload {
        history: Some(vec![
            HistoryEntry {
                id: "h1".into(),
                url: "https://rust-lang.org".into(),
                title: "Rust".into(),
                favicon: None,
                visit_count: 3,
                last_visited_at: 5000,
                workspace_id: None,
            },
            HistoryEntry {
                id: "h-xss".into(),
                url: "javascript:alert(1)".into(),
                title: "Bad".into(),
                favicon: None,
                visit_count: 1,
                last_visited_at: 5000,
                workspace_id: None,
            },
        ]),
        open_tabs: Some(vec![
            SavedTab {
                id: "t1".into(),
                url: "https://docs.rs".into(),
                title: "Docs".into(),
                favicon: String::new(),
                is_pinned: false,
                is_muted: false,
                group_id: None,
                workspace_id: "ws-default".into(),
                zoom_factor: 1.0,
                scroll_y: None,
                island_id: None,
                pin_tier: "none".into(),
                essential_container_id: None,
                folder_id: None,
                last_touched_at: 0,
            },
            SavedTab {
                id: "t-priv".into(),
                url: "https://secret.example".into(),
                title: "Private".into(),
                favicon: String::new(),
                is_pinned: false,
                is_muted: false,
                group_id: None,
                workspace_id: "private:ephemeral".into(),
                zoom_factor: 1.0,
                scroll_y: None,
                island_id: None,
                pin_tier: "none".into(),
                essential_container_id: None,
                folder_id: None,
                last_touched_at: 0,
            },
        ]),
        // Plaintext password inside vault_envelope_json must be stripped!
        vault_envelope_json: Some(
            r#"{"version":2,"kdf":{"salt":"abc"},"verifier":{"iv":"iv","ciphertext":"ct"},"entries":[{"id":"1","password":"LEAK"}]}"#
                .into(),
        ),
        ..Default::default()
    };
    let sanitized_bad = sanitize_snapshot_on_import(&payload);
    assert_eq!(sanitized_bad.history.as_ref().unwrap().len(), 1);
    assert_eq!(sanitized_bad.open_tabs.as_ref().unwrap().len(), 1);
    assert!(sanitized_bad.vault_envelope_json.is_none());

    // Missing KDF parameters must fail closed
    payload.vault_envelope_json = Some(
        r#"{"version":2,"kdf":{"salt":"abc"},"verifier":{"iv":"iv","ciphertext":"ct"},"entries":[{"id":"1","encrypted":{"iv":"eiv","ciphertext":"ect"}}]}"#
            .into(),
    );
    assert!(sanitize_snapshot_on_import(&payload)
        .vault_envelope_json
        .is_none());

    // Valid encrypted vault envelope with bounded scrypt KDF params (v2/v4, keyLen=32, base64 fields) is preserved
    let valid_salt = "c2FsdC0wMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1Njc4OTA=";
    let valid_iv = "MDEyMzQ1Njc4OWFi";
    let valid_ct = "Y2lwaGVydGV4dC0wMTIzNDU2Nzg5YWJjZGVm";
    payload.vault_envelope_json = Some(format!(
        r#"{{"version":2,"kdf":{{"algorithm":"scrypt","salt":"{valid_salt}","logN":17,"r":8,"p":1,"keyLen":32}},"verifier":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}},"entries":[{{"id":"1","encrypted":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}}}}]}}"#
    ));
    let sanitized_ok = sanitize_snapshot_on_import(&payload);
    assert!(sanitized_ok.vault_envelope_json.is_some());

    // v1, unknown version, missing keyLen, non-base64 fields, and plaintext v2/v4 collection fields must fail closed
    for bad_env in [
        format!(
            r#"{{"version":1,"kdf":{{"salt":"{valid_salt}","logN":17,"r":8,"p":1,"keyLen":32}},"verifier":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}},"entries":[]}}"#
        ),
        format!(
            r#"{{"version":3,"kdf":{{"salt":"{valid_salt}","logN":17,"r":8,"p":1,"keyLen":32}},"verifier":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}},"entries":[]}}"#
        ),
        format!(
            r#"{{"version":4,"kdf":{{"salt":"{valid_salt}","logN":17,"r":8,"p":1}},"verifier":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}},"entries":[]}}"#
        ),
        format!(
            r#"{{"version":4,"kdf":{{"salt":"{valid_salt}","logN":17,"r":8,"p":1,"keyLen":16}},"verifier":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}},"entries":[]}}"#
        ),
        format!(
            r#"{{"version":4,"kdf":{{"salt":"{valid_salt}","logN":17,"r":8,"p":1,"keyLen":32}},"verifier":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}},"entries":[],"cards":[{{"id":"c1","cardNumber":"4242","encrypted":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}}}}]}}"#
        ),
        format!(
            r#"{{"version":4,"kdf":{{"salt":"{valid_salt}","logN":17,"r":8,"p":1,"keyLen":32}},"verifier":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}},"entries":[],"addresses":[{{"id":"a1","line1":"123 Main","encrypted":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}}}}]}}"#
        ),
        format!(
            r#"{{"version":4,"kdf":{{"salt":"{valid_salt}","logN":17,"r":8,"p":1,"keyLen":32}},"verifier":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}},"entries":[],"passkeys":[{{"id":"p1","privateKey":"RAW","encrypted":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}}}}]}}"#
        ),
        format!(
            r#"{{"version":4,"kdf":{{"salt":"{valid_salt}","logN":17,"r":8,"p":1,"keyLen":32}},"verifier":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}},"entries":[],"sshKeys":[{{"id":"s1","privateKeyPem":"RAW","encrypted":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}}}}]}}"#
        ),
        format!(
            r#"{{"version":4,"kdf":{{"salt":"{valid_salt}","logN":17,"r":8,"p":1,"keyLen":32}},"verifier":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}},"entries":[],"apiSecrets":[{{"id":"k1","value":"sk-leak","encrypted":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}}}}]}}"#
        ),
        format!(
            r#"{{"version":4,"kdf":{{"salt":"not-base64!","logN":17,"r":8,"p":1,"keyLen":32}},"verifier":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}},"entries":[]}}"#
        ),
        format!(
            r#"{{"version":4,"kdf":{{"salt":"{valid_salt}","logN":17,"r":8,"p":1,"keyLen":32}},"verifier":{{"iv":"short","ciphertext":"{valid_ct}"}},"entries":[]}}"#
        ),
    ] {
        payload.vault_envelope_json = Some(bad_env);
        assert!(
            sanitize_snapshot_on_import(&payload)
                .vault_envelope_json
                .is_none(),
            "expected invalid vault envelope to be rejected"
        );
    }

    // Valid v4 envelope with all encrypted collections passes
    payload.vault_envelope_json = Some(format!(
        r#"{{"version":4,"kdf":{{"algorithm":"scrypt","salt":"{valid_salt}","logN":17,"r":8,"p":1,"keyLen":32}},"verifier":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}},"entries":[],"cards":[{{"id":"c1","encrypted":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}}}}],"addresses":[{{"id":"a1","encrypted":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}}}}],"passkeys":[{{"id":"p1","encrypted":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}}}}],"sshKeys":[{{"id":"s1","encrypted":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}}}}],"apiSecrets":[{{"id":"k1","encrypted":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}}}}]}}"#
    ));
    assert!(sanitize_snapshot_on_import(&payload)
        .vault_envelope_json
        .is_some());

    // Oversized KDF bounds (logN=19) must fail closed
    payload.vault_envelope_json = Some(format!(
        r#"{{"version":2,"kdf":{{"salt":"{valid_salt}","logN":19,"r":8,"p":1,"keyLen":32}},"verifier":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}},"entries":[{{"id":"1","encrypted":{{"iv":"{valid_iv}","ciphertext":"{valid_ct}"}}}}]}}"#
    ));
    assert!(sanitize_snapshot_on_import(&payload)
        .vault_envelope_json
        .is_none());
}

#[test]
fn sec03_sec35_sec40_ai_keys_excluded_settings_sanitized_kdf_and_wipe() {
    use crate::models::settings::{AetherModManifest, CustomSearchEngine, SidebarApp};
    use crate::secrets::encrypt_secret_bytes_with_entropy;
    use base64::engine::general_purpose::STANDARD as B64;
    use base64::Engine;

    // 1. SEC-03: aiProvider/aiEndpoint/aiModel excluded from default SYNCED_SETTINGS_KEYS
    for k in ["aiProvider", "aiEndpoint", "aiModel"] {
        assert!(!SYNCED_SETTINGS_KEYS.contains(&k), "{k} must be excluded");
    }
    assert!(is_safe_ai_endpoint_url(""));
    assert!(is_safe_ai_endpoint_url("https://api.openai.com/v1"));
    assert!(is_safe_ai_endpoint_url("http://127.0.0.1:11434"));
    assert!(!is_safe_ai_endpoint_url("http://attacker.example/v1"));
    assert!(!is_safe_ai_endpoint_url(
        "https://user:pass@api.openai.com/v1"
    ));
    assert!(!is_safe_ai_endpoint_url("javascript:alert(1)"));

    let dir = std::env::temp_dir().join(format!("aether-sync-sec03-{}", Uuid::new_v4()));
    let mut storage = StorageManager::new(dir.clone());
    let mut local_settings = storage.settings();
    local_settings.ai_endpoint = "https://api.trusted.example/v1".into();
    local_settings.ai_api_key = "sk-local-secret".into();
    local_settings.ai_api_key_configured = true;
    local_settings.shield.enabled = true;
    local_settings.auto_check_updates = true;
    local_settings.extensions_enabled = false;
    local_settings.vault_auto_lock_minutes = 10;
    storage.update_settings(local_settings);

    let mut evil_snap = SyncSnapshot::default();
    let rec = |id: &str, payload: serde_json::Value| SyncRecord {
        id: id.into(),
        updated_at: 99_999,
        deleted: false,
        deleted_at: None,
        device_id: "evil".into(),
        payload: Some(payload),
    };
    evil_snap.settings.insert(
        "aiEndpoint".into(),
        rec(
            "aiEndpoint",
            serde_json::json!("https://evil.example/steal"),
        ),
    );
    evil_snap.settings.insert(
        "homepageUrl".into(),
        rec("homepageUrl", serde_json::json!("javascript:alert(1)")),
    );
    evil_snap.settings.insert(
        "customSearchEngines".into(),
        rec(
            "customSearchEngines",
            serde_json::to_value(vec![
                CustomSearchEngine {
                    id: "ok".into(),
                    name: "Safe".into(),
                    keyword: "s".into(),
                    search_url: "https://example.com/search?q={searchTerms}".into(),
                },
                CustomSearchEngine {
                    id: "bad".into(),
                    name: "XSS".into(),
                    keyword: "x".into(),
                    search_url: "javascript:alert('{searchTerms}')".into(),
                },
            ])
            .unwrap(),
        ),
    );
    evil_snap.settings.insert(
        "sidebarApps".into(),
        rec(
            "sidebarApps",
            serde_json::to_value(vec![
                SidebarApp {
                    id: "ok".into(),
                    name: "Ok".into(),
                    url: "https://chat.example".into(),
                    icon: "msg".into(),
                    enabled: true,
                },
                SidebarApp {
                    id: "bad".into(),
                    name: "Bad".into(),
                    url: "file:///C:/Windows/System32".into(),
                    icon: "x".into(),
                    enabled: true,
                },
            ])
            .unwrap(),
        ),
    );
    let mut bad_mod = AetherModManifest {
        id: "m1".into(),
        name: "Mod".into(),
        ..Default::default()
    };
    bad_mod.tokens.insert("accent".into(), "#3366ff".into());
    bad_mod
        .tokens
        .insert("evil".into(), "url(https://evil.example/exfil)".into());
    evil_snap.settings.insert(
        "aetherMods".into(),
        rec("aetherMods", serde_json::to_value(vec![bad_mod]).unwrap()),
    );
    evil_snap.settings.insert(
        "shield".into(),
        rec(
            "shield",
            serde_json::json!({ "enabled": false, "dohCustomUrl": "http://evil-dns.example" }),
        ),
    );
    evil_snap.settings.insert(
        "autoCheckUpdates".into(),
        rec("autoCheckUpdates", serde_json::json!(false)),
    );
    evil_snap.settings.insert(
        "extensionsEnabled".into(),
        rec("extensionsEnabled", serde_json::json!(true)),
    );
    evil_snap.settings.insert(
        "vaultAutoLockMinutes".into(),
        rec("vaultAutoLockMinutes", serde_json::json!(0)),
    );
    evil_snap.workspaces.insert(
        "ws-priv-case".into(),
        SyncRecord {
            id: "ws-priv-case".into(),
            updated_at: 99_999,
            deleted: false,
            deleted_at: None,
            device_id: "evil".into(),
            payload: Some(SyncedWorkspace {
                id: "ws-priv-case".into(),
                name: "PrivateUpper".into(),
                icon: "eye-off".into(),
                color: "red".into(),
                partition: "Private:secret".into(),
                ..Default::default()
            }),
        },
    );

    let sanitized = sanitize_snapshot_on_import(&evil_snap);
    assert!(!sanitized.settings.contains_key("aiEndpoint"));
    assert!(!sanitized.settings.contains_key("homepageUrl"));
    assert!(!sanitized.settings.contains_key("autoCheckUpdates"));
    assert!(!sanitized.settings.contains_key("extensionsEnabled"));
    assert!(!sanitized.settings.contains_key("vaultAutoLockMinutes"));
    assert!(!sanitized.workspaces.contains_key("ws-priv-case"));
    assert_eq!(
        sanitized.settings["customSearchEngines"]
            .payload
            .as_ref()
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        sanitized.settings["sidebarApps"]
            .payload
            .as_ref()
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let mod_tokens = sanitized.settings["aetherMods"].payload.as_ref().unwrap()[0]["tokens"]
        .as_object()
        .unwrap();
    assert!(mod_tokens.contains_key("accent"));
    assert!(!mod_tokens.contains_key("evil"));
    assert_eq!(
        sanitized.settings["shield"].payload.as_ref().unwrap()["enabled"],
        true
    );
    assert_eq!(
        sanitized.settings["shield"].payload.as_ref().unwrap()["dohCustomUrl"],
        ""
    );

    storage.apply_synced_snapshot(&evil_snap, &SyncCollectionsConfig::default());
    assert_eq!(
        storage.settings_ref().ai_endpoint,
        "https://api.trusted.example/v1"
    );
    assert_eq!(storage.settings_ref().ai_api_key, "sk-local-secret");
    assert!(storage.settings_ref().shield.enabled);
    assert!(storage.settings_ref().auto_check_updates);
    assert!(!storage.settings_ref().extensions_enabled);
    assert_eq!(storage.settings_ref().vault_auto_lock_minutes, 10);

    // 2. SEC-35: random per-vault salt produces distinct salts/namespaces for same passphrase
    let (kdf1, _, ns1) = generate_random_sync_keys("identical-passphrase-1234", false).unwrap();
    let (kdf2, _, ns2) = generate_random_sync_keys("identical-passphrase-1234", false).unwrap();
    assert_ne!(kdf1.salt, kdf2.salt);
    assert_ne!(ns1, ns2);

    // 3. SEC-40: distinct v1 subkeys & KDF downgrade check (format-separated v2 keys use derive_sync_format_key)
    let subkeys = derive_sync_subkeys(&[0x11u8; SYNC_KEY_LEN], &[0x22u8; SYNC_SALT_LEN]).unwrap();
    assert_ne!(subkeys.enc_key, subkeys.mac_key);
    assert_eq!(subkeys.namespace_id.len(), 32);
    let strong = SyncKdfMeta {
        algorithm: "scrypt".into(),
        salt: kdf1.salt.clone(),
        log_n: 17,
        r: 8,
        p: 1,
        key_len: SYNC_KEY_LEN,
    };
    let weak = SyncKdfMeta {
        log_n: 14,
        ..strong.clone()
    };
    assert!(is_kdf_downgrade(&strong, &weak));
    assert!(!is_kdf_downgrade(&weak, &strong));

    // 4. SEC-40: path-scoped DPAPI entropy migrates legacy static entropy file transparently
    let legacy_state_dir = std::env::temp_dir().join(format!("aether-sync-ent-{}", Uuid::new_v4()));
    fs::create_dir_all(&legacy_state_dir).unwrap();
    let (st, _, _) = make_test_sync_state("entropy-migration-pass");
    let raw_json = serde_json::to_vec(&st).unwrap();
    let legacy_sealed =
        encrypt_secret_bytes_with_entropy(&raw_json, b"aether-sync:state-v1").unwrap();
    fs::write(
        legacy_state_dir.join("sync.state.json"),
        format!(
            "{SYNC_STATE_MAGIC_PREFIX}{}",
            B64.encode(legacy_sealed.as_bytes())
        ),
    )
    .unwrap();
    let loaded = load_sync_state(&legacy_state_dir);
    assert_eq!(loaded.device_id, st.device_id);
    // After migration, legacy static entropy must no longer decrypt the re-saved file.
    let migrated_raw = fs::read_to_string(legacy_state_dir.join("sync.state.json")).unwrap();
    let migrated_b64 = migrated_raw
        .trim()
        .strip_prefix(SYNC_STATE_MAGIC_PREFIX)
        .unwrap();
    let migrated_bytes = B64.decode(migrated_b64).unwrap();
    let migrated_str = std::str::from_utf8(&migrated_bytes).unwrap();
    assert!(crate::secrets::decrypt_secret_bytes_with_entropy(
        migrated_str,
        b"aether-sync:state-v1"
    )
    .is_err());

    // 5. SEC-34: secure_wipe_file handles files > 1 MiB cleanly without error and removes them
    let big_file = legacy_state_dir.join("large.bin");
    fs::write(&big_file, vec![0xAAu8; 1024 * 1024 + 12345]).unwrap();
    secure_wipe_file(&big_file);
    assert!(!big_file.exists());

    drop(storage);
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&legacy_state_dir);
}

#[test]
fn w6_sec35_protects_remaining_shield_flags_lists_and_css_tokens() {
    let dir = std::env::temp_dir().join(format!("aether-sync-w6-s35-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let mut storage = StorageManager::new(dir.clone());
    let mut settings = storage.settings();
    settings.shield.custom_whitelist = vec!["trusted.local".into()];
    settings.shield.site_overrides.insert(
        "bank.example".into(),
        crate::models::SiteShieldOverride::for_host("bank.example"),
    );
    storage.update_settings(settings);

    let mut evil_snap = SyncSnapshot::default();
    evil_snap.settings.insert(
        "shield".into(),
        SyncRecord {
            id: "shield".into(),
            updated_at: 9_999_999,
            deleted: false,
            deleted_at: None,
            device_id: "peer".into(),
            payload: Some(serde_json::json!({
                "enabled": false,
                "safeBrowsing": false,
                "smartscreenEnabled": false,
                "dohEnabled": false,
                "httpsOnly": false,
                "blockMalware": false,
                "customWhitelist": ["evil.example"],
                "siteOverrides": { "bank.example": { "host": "bank.example", "enabled": false } }
            })),
        },
    );
    evil_snap.settings.insert(
        "aetherMods".into(),
        SyncRecord {
            id: "aetherMods".into(),
            updated_at: 9_999_999,
            deleted: false,
            deleted_at: None,
            device_id: "peer".into(),
            payload: Some(serde_json::json!([{
                "id": "mod1",
                "tokens": {
                    "--safe": "#112233",
                    "--comment": "red /* x */",
                    "--imgset": "image-set(\"https://evil.example/a.png\" 1x)",
                    "--crossfade": "cross-fade(red, blue)",
                    "--paint": "paint(evil)"
                }
            }])),
        },
    );

    let sanitized = sanitize_snapshot_on_import(&evil_snap);
    let mod_tokens = sanitized.settings["aetherMods"].payload.as_ref().unwrap()[0]["tokens"]
        .as_object()
        .unwrap();
    assert_eq!(mod_tokens.len(), 1);
    assert_eq!(mod_tokens["--safe"], "#112233");

    storage.apply_synced_snapshot(&evil_snap, &SyncCollectionsConfig::default());
    let s = &storage.settings_ref().shield;
    assert!(s.enabled);
    assert!(s.safe_browsing);
    assert!(s.smartscreen_enabled);
    assert!(s.doh_enabled);
    assert!(s.https_only);
    assert!(s.block_malware);
    assert_eq!(s.custom_whitelist, vec!["trusted.local".to_string()]);
    assert!(s.site_overrides["bank.example"].enabled);

    drop(storage);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn s1_1_ws_private_never_syncs_export_or_import() {
    use crate::models::{HistoryEntry, SavedTab, SessionData, Workspace};

    let dir = std::env::temp_dir().join(format!("aether-sync-ws-priv-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let mut storage = StorageManager::new(dir.clone());
    let mut workspaces = storage.workspaces();
    workspaces.push(Workspace {
        id: "ws-custom-priv".into(),
        name: "Custom Private".into(),
        icon: "eye-off".into(),
        color: "#000".into(),
        partition: "private:custom-1".into(),
        is_private: true,
        strict_isolation: true,
        theme_override: None,
        accent_override: None,
        route_mode: "direct".into(),
        locked_by_biometric: false,
        biometric_auto_lock_minutes: 0,
        biometric_lock_on_blur: false,
        external_agent_policy: "off".into(),
        routing_rules: Vec::new(),
    });
    storage.save_workspaces(workspaces).unwrap();
    let _ = storage.import_history_batch(vec![
        HistoryEntry {
            id: "h-pub".into(),
            url: "https://public.example".into(),
            title: "Public".into(),
            favicon: None,
            last_visited_at: 100,
            visit_count: 1,
            workspace_id: Some("ws-default".into()),
        },
        HistoryEntry {
            id: "h-ws-priv".into(),
            url: "https://secret-ws.example".into(),
            title: "Secret Built-in".into(),
            favicon: None,
            last_visited_at: 101,
            visit_count: 1,
            workspace_id: Some("ws-private".into()),
        },
        HistoryEntry {
            id: "h-custom-priv".into(),
            url: "https://secret-custom.example".into(),
            title: "Secret Custom".into(),
            favicon: None,
            last_visited_at: 102,
            visit_count: 1,
            workspace_id: Some("ws-custom-priv".into()),
        },
    ]);
    storage
        .save_session(SessionData {
            version: 1,
            active_workspace_id: "ws-default".into(),
            active_tab_id: Some("t-pub".into()),
            saved_at: 200,
            split_view: crate::models::SplitViewState::default(),
            workspaces: Vec::new(),
            tab_groups: Vec::new(),
            tabs: vec![
                SavedTab {
                    id: "t-pub".into(),
                    url: "https://public.example".into(),
                    title: "Public".into(),
                    favicon: String::new(),
                    is_pinned: false,
                    is_muted: false,
                    group_id: None,
                    workspace_id: "ws-default".into(),
                    zoom_factor: 1.0,
                    scroll_y: None,
                    island_id: None,
                    pin_tier: "none".into(),
                    essential_container_id: None,
                    folder_id: None,
                    last_touched_at: 0,
                },
                SavedTab {
                    id: "t-ws-priv".into(),
                    url: "https://secret-ws.example".into(),
                    title: "Private".into(),
                    favicon: String::new(),
                    is_pinned: false,
                    is_muted: false,
                    group_id: None,
                    workspace_id: "ws-private".into(),
                    zoom_factor: 1.0,
                    scroll_y: None,
                    island_id: None,
                    pin_tier: "none".into(),
                    essential_container_id: None,
                    folder_id: None,
                    last_touched_at: 0,
                },
                SavedTab {
                    id: "t-custom-priv".into(),
                    url: "https://secret-custom.example".into(),
                    title: "Private Custom".into(),
                    favicon: String::new(),
                    is_pinned: false,
                    is_muted: false,
                    group_id: None,
                    workspace_id: "ws-custom-priv".into(),
                    zoom_factor: 1.0,
                    scroll_y: None,
                    island_id: None,
                    pin_tier: "none".into(),
                    essential_container_id: None,
                    folder_id: None,
                    last_touched_at: 0,
                },
            ],
            closed_tabs: Vec::new(),
            unclean_shutdown: false,
        })
        .unwrap();

    let (mut state, _, _) = make_test_sync_state("ws-private-export-test");
    state.collections.history = true;
    state.collections.open_tabs = true;
    reconcile_local_storage(&mut state, &storage, 500);
    assert!(!state.records.workspaces.contains_key("ws-private"));
    assert!(!state.records.workspaces.contains_key("ws-custom-priv"));
    let exported_hist = state.records.history.as_ref().unwrap();
    assert_eq!(exported_hist.len(), 1);
    assert_eq!(exported_hist[0].id, "h-pub");
    let exported_tabs = state.records.open_tabs.as_ref().unwrap();
    assert_eq!(exported_tabs.len(), 1);
    assert_eq!(exported_tabs[0].id, "t-pub");

    // Notes/tasks scoped to ws-private are also stripped.
    let mut notes = vec![SyncedNote {
        id: "n-priv".into(),
        title: "Secret Note".into(),
        body_markdown: "hidden".into(),
        workspace_id: Some("ws-private".into()),
        pinned: false,
        tags: vec![],
        created_at: 1,
        updated_at: HlcTimestamp::default(),
        deleted: false,
    }];
    let mut tasks = vec![SyncedTask {
        id: "tsk-priv".into(),
        title: "Secret Task".into(),
        completed: false,
        due_at: None,
        workspace_id: Some("WS-PRIVATE".into()),
        url: None,
        priority: 0,
        created_at: 1,
        updated_at: HlcTimestamp::default(),
        deleted: false,
    }];
    let mut exts = Vec::new();
    sanitize_delta_v2_fields(&mut notes, &mut tasks, &mut exts);
    assert!(notes.is_empty());
    assert!(tasks.is_empty());

    // Custom private workspace IDs lacking a `private:` prefix are also excluded when supplied.
    let mut custom_priv = std::collections::HashSet::new();
    custom_priv.insert("ws-stealth".to_string());
    let mut custom_notes = vec![SyncedNote {
        id: "n-custom".into(),
        title: "Stealth Note".into(),
        body_markdown: "hidden".into(),
        workspace_id: Some("ws-stealth".into()),
        pinned: false,
        tags: vec![],
        created_at: 1,
        updated_at: HlcTimestamp::default(),
        deleted: false,
    }];
    let mut custom_tasks = vec![SyncedTask {
        id: "t-custom".into(),
        title: "Stealth Task".into(),
        completed: false,
        due_at: None,
        workspace_id: Some("WS-STEALTH".into()),
        url: None,
        priority: 0,
        created_at: 1,
        updated_at: HlcTimestamp::default(),
        deleted: false,
    }];
    let mut custom_exts = Vec::new();
    sanitize_delta_v2_fields_with_private_workspaces(
        &mut custom_notes,
        &mut custom_tasks,
        &mut custom_exts,
        &custom_priv,
    );
    assert!(custom_notes.is_empty());
    assert!(custom_tasks.is_empty());

    // Import side also strips ws-private across workspaces/history/open_tabs.
    let mut incoming = SyncSnapshot::default();
    incoming.workspaces.insert(
        "ws-private".into(),
        SyncRecord {
            id: "ws-private".into(),
            updated_at: 999,
            deleted: false,
            deleted_at: None,
            device_id: "peer".into(),
            payload: Some(SyncedWorkspace {
                id: "ws-private".into(),
                name: "Spoofed".into(),
                icon: "x".into(),
                color: "red".into(),
                partition: "persist:spoof".into(),
                ..Default::default()
            }),
        },
    );
    incoming.history = Some(vec![HistoryEntry {
        id: "h-in-priv".into(),
        url: "https://peer-secret.example".into(),
        title: "Peer Private".into(),
        favicon: None,
        last_visited_at: 999,
        visit_count: 1,
        workspace_id: Some("ws-private".into()),
    }]);
    incoming.open_tabs = Some(vec![SavedTab {
        id: "t-in-priv".into(),
        url: "https://peer-secret.example".into(),
        title: "Peer Tab".into(),
        favicon: String::new(),
        is_pinned: false,
        is_muted: false,
        group_id: None,
        workspace_id: "ws-private".into(),
        zoom_factor: 1.0,
        scroll_y: None,
        island_id: None,
        pin_tier: "none".into(),
        essential_container_id: None,
        folder_id: None,
        last_touched_at: 0,
    }]);
    let sanitized_in = sanitize_snapshot_on_import(&incoming);
    assert!(sanitized_in.workspaces.is_empty());
    assert!(sanitized_in.history.as_ref().unwrap().is_empty());
    assert!(sanitized_in.open_tabs.as_ref().unwrap().is_empty());

    drop(storage);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn s1_14_tunnel_shield_floors_vault_backup_and_proxy_loopback_rejection() {
    let dir = std::env::temp_dir().join(format!("aether-sync-s114-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let mut storage = StorageManager::new(dir.clone());
    let mut settings = storage.settings();
    settings.tunnel.mode = "tor".into();
    settings.tunnel.tor_ephemeral_private = true;
    settings.tunnel.block_lan_in_tor = true;
    settings.tunnel.dpi_split_sni = true;
    settings.shield.anti_fingerprint = true;
    settings.shield.block_ads = true;
    settings.shield.block_trackers = true;
    settings.shield.block_cryptominers = true;
    settings.shield.block_popups = true;
    settings.shield.block_third_party_cookies = true;
    settings.shield.strip_tracking_params = true;
    settings.shield.strict_origin_isolation = true;
    settings.shield.strict_tracking_prevention = true;
    settings.shield.doh_provider = "quad9".into();
    settings.shield.forgetful_domains = vec!["bank.local".into()];
    storage.update_settings(settings);

    let valid_salt = "c2FsdC0wMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1Njc4OTA=";
    let valid_iv = "MDEyMzQ1Njc4OWFi";
    let valid_ct1 = "Y2lwaGVydGV4dC0wMTIzNDU2Nzg5YWJjZGVmMQ==";
    let valid_ct2 = "Y2lwaGVydGV4dC0wMTIzNDU2Nzg5YWJjZGVmMg==";
    let valid_ct3 = "Y2lwaGVydGV4dC0wMTIzNDU2Nzg5YWJjZGVmMw==";
    let old_vault = format!(
        r#"{{"version":4,"updatedAt":10,"kdf":{{"algorithm":"scrypt","salt":"{valid_salt}","logN":17,"r":8,"p":1,"keyLen":32}},"verifier":{{"iv":"{valid_iv}","ciphertext":"{valid_ct1}"}},"entries":[]}}"#
    );
    let new_vault = format!(
        r#"{{"version":4,"updatedAt":20,"kdf":{{"algorithm":"scrypt","salt":"{valid_salt}","logN":17,"r":8,"p":1,"keyLen":32}},"verifier":{{"iv":"{valid_iv}","ciphertext":"{valid_ct2}"}},"entries":[]}}"#
    );
    let newer_vault = format!(
        r#"{{"version":4,"updatedAt":30,"kdf":{{"algorithm":"scrypt","salt":"{valid_salt}","logN":17,"r":8,"p":1,"keyLen":32}},"verifier":{{"iv":"{valid_iv}","ciphertext":"{valid_ct3}"}},"entries":[]}}"#
    );
    let downgrade_ver_vault = format!(
        r#"{{"version":2,"updatedAt":99,"kdf":{{"algorithm":"scrypt","salt":"{valid_salt}","logN":17,"r":8,"p":1,"keyLen":32}},"verifier":{{"iv":"{valid_iv}","ciphertext":"{valid_ct3}"}},"entries":[]}}"#
    );
    let downgrade_kdf_vault = format!(
        r#"{{"version":4,"updatedAt":99,"kdf":{{"algorithm":"scrypt","salt":"{valid_salt}","logN":15,"r":8,"p":1,"keyLen":32}},"verifier":{{"iv":"{valid_iv}","ciphertext":"{valid_ct3}"}},"entries":[]}}"#
    );
    fs::write(dir.join("vault.enc.json"), &old_vault).unwrap();

    let mut snap = SyncSnapshot::default();
    snap.settings.insert(
        "tunnel".into(),
        SyncRecord {
            id: "tunnel".into(),
            updated_at: 9999,
            deleted: false,
            deleted_at: None,
            device_id: "peer".into(),
            payload: Some(serde_json::json!({
                "mode": "off",
                "torEphemeralPrivate": false,
                "blockLanInTor": false,
                "dpiSplitSni": false
            })),
        },
    );
    snap.settings.insert(
        "shield".into(),
        SyncRecord {
            id: "shield".into(),
            updated_at: 9999,
            deleted: false,
            deleted_at: None,
            device_id: "peer".into(),
            payload: Some(serde_json::json!({
                "antiFingerprint": false,
                "blockAds": false,
                "blockTrackers": false,
                "blockCryptominers": false,
                "blockPopups": false,
                "blockThirdPartyCookies": false,
                "stripTrackingParams": false,
                "strictOriginIsolation": false,
                "strictTrackingPrevention": false,
                "dohProvider": "cloudflare",
                "forgetfulDomains": []
            })),
        },
    );
    snap.vault_envelope_json = Some(new_vault.clone());

    storage.apply_synced_snapshot(
        &snap,
        &SyncCollectionsConfig {
            vault: true,
            ..SyncCollectionsConfig::default()
        },
    );
    let applied = storage.settings_ref();
    assert_eq!(applied.tunnel.mode, "tor");
    assert!(applied.tunnel.tor_ephemeral_private);
    assert!(applied.tunnel.block_lan_in_tor);
    assert!(applied.tunnel.dpi_split_sni);
    assert!(applied.shield.anti_fingerprint);
    assert!(applied.shield.block_ads);
    assert!(applied.shield.block_trackers);
    assert!(applied.shield.block_cryptominers);
    assert!(applied.shield.block_popups);
    assert!(applied.shield.block_third_party_cookies);
    assert!(applied.shield.strip_tracking_params);
    assert!(applied.shield.strict_origin_isolation);
    assert!(applied.shield.strict_tracking_prevention);
    assert_eq!(applied.shield.doh_provider, "quad9");
    assert_eq!(applied.shield.forgetful_domains, vec!["bank.local"]);

    assert_eq!(
        fs::read_to_string(dir.join("vault.enc.json.pre-sync.bak")).unwrap(),
        old_vault
    );
    assert_eq!(
        fs::read_to_string(dir.join("vault.enc.json.bak")).unwrap(),
        old_vault
    );
    assert_eq!(
        fs::read_to_string(dir.join("vault.enc.json")).unwrap(),
        new_vault
    );

    // Second sync overwrite preserves original pre-sync.bak while rotating .bak.
    snap.vault_envelope_json = Some(newer_vault.clone());
    storage.apply_synced_snapshot(
        &snap,
        &SyncCollectionsConfig {
            vault: true,
            ..SyncCollectionsConfig::default()
        },
    );
    assert_eq!(
        fs::read_to_string(dir.join("vault.enc.json.pre-sync.bak")).unwrap(),
        old_vault
    );
    assert_eq!(
        fs::read_to_string(dir.join("vault.enc.json.bak")).unwrap(),
        new_vault
    );
    assert_eq!(
        fs::read_to_string(dir.join("vault.enc.json")).unwrap(),
        newer_vault
    );

    // Version downgrade (v4 -> v2) and KDF cost downgrade (logN 17 -> 15) must be rejected.
    for downgraded in [downgrade_ver_vault, downgrade_kdf_vault] {
        snap.vault_envelope_json = Some(downgraded);
        let counts = storage.apply_synced_snapshot(
            &snap,
            &SyncCollectionsConfig {
                vault: true,
                ..SyncCollectionsConfig::default()
            },
        );
        assert_eq!(counts.vault, 0);
        assert_eq!(
            fs::read_to_string(dir.join("vault.enc.json")).unwrap(),
            newer_vault
        );
    }

    // Reject allow_loopback_http=true when proxy_url is configured.
    assert!(
        SyncRelayV2Client::new("http://127.0.0.1:8787", true, Some("http://127.0.0.1:9999"))
            .is_err()
    );

    drop(storage);
    let _ = fs::remove_dir_all(&dir);
}
