//! Unit tests for Sync v2 HLC, MovableTree CRDT, passkeys, delta framing, and pairing codes.

use std::collections::BTreeMap;

use crate::models::Bookmark;

use super::super::*;

#[test]
fn sync_v2_hlc_movable_tree_cycle_free_and_migration() {
    let mut hlc = HlcTimestamp::new(1000, 0, "dev-a");
    assert_eq!(hlc.tick(1000).logical, 1);
    assert_eq!(hlc.tick(1005), HlcTimestamp::new(1005, 0, "dev-a"));
    let remote = HlcTimestamp::new(1005, 4, "dev-b");
    assert_eq!(
        hlc.receive(&remote, 1002),
        HlcTimestamp::new(1005, 5, "dev-a")
    );

    // Flat bookmark migration preserves folders and rejects unsafe URLs
    let flat = vec![
        Bookmark {
            id: "b1".into(),
            title: "Rust".into(),
            url: "https://rust-lang.org".into(),
            favicon: None,
            folder: "Engineering".into(),
            created_at: 100,
        },
        Bookmark {
            id: "b2".into(),
            title: "XSS".into(),
            url: "javascript:alert(1)".into(),
            favicon: None,
            folder: "Engineering".into(),
            created_at: 101,
        },
        Bookmark {
            id: "b3".into(),
            title: "Root".into(),
            url: "https://example.org".into(),
            favicon: None,
            folder: "".into(),
            created_at: 102,
        },
    ];
    let tree = migrate_flat_bookmarks_to_tree(&flat, "dev-a", 200);
    assert!(tree.contains_key("b1"));
    assert!(!tree.contains_key("b2"));
    assert!(tree.contains_key("b3"));
    assert!(!bookmark_tree_has_cycle(&tree));
    let eng_id = tree["b1"].parent_id.as_ref().expect("folder parent");
    assert_eq!(tree[eng_id].kind, BookmarkNodeKind::Folder);
    assert_eq!(tree[eng_id].title, "Engineering");

    // Concurrent opposing moves: Device A moves Folder A under Folder B; Device B moves Folder B under Folder A
    let mut tree_a = BTreeMap::new();
    tree_a.insert(
        "f-a".into(),
        BookmarkNode {
            id: "f-a".into(),
            parent_id: Some("f-b".into()),
            kind: BookmarkNodeKind::Folder,
            title: "A".into(),
            url: None,
            favicon: None,
            fractional_index: "00".into(),
            created_at: 10,
            updated_at: HlcTimestamp::new(100, 0, "dev-a"),
            move_ts: HlcTimestamp::new(200, 0, "dev-a"),
            deleted: false,
        },
    );
    tree_a.insert(
        "f-b".into(),
        BookmarkNode {
            id: "f-b".into(),
            parent_id: None,
            kind: BookmarkNodeKind::Folder,
            title: "B".into(),
            url: None,
            favicon: None,
            fractional_index: "01".into(),
            created_at: 10,
            updated_at: HlcTimestamp::new(100, 0, "dev-a"),
            move_ts: HlcTimestamp::new(100, 0, "dev-a"),
            deleted: false,
        },
    );

    let mut tree_b = tree_a.clone();
    tree_b.get_mut("f-a").unwrap().parent_id = None;
    tree_b.get_mut("f-a").unwrap().move_ts = HlcTimestamp::new(100, 0, "dev-b");
    tree_b.get_mut("f-b").unwrap().parent_id = Some("f-a".into());
    tree_b.get_mut("f-b").unwrap().move_ts = HlcTimestamp::new(300, 0, "dev-b");

    let ab = merge_bookmark_trees(&tree_a, &tree_b);
    let ba = merge_bookmark_trees(&tree_b, &tree_a);
    assert_eq!(ab, ba);
    assert!(!bookmark_tree_has_cycle(&ab));
}

#[test]
fn sync_v2_passkey_monotonic_counter_delta_seal_byoc_path_and_pairing_code() {
    let p_old = SyncedPasskeyEntry {
        credential_id: "cred-1".into(),
        rp_id: "github.com".into(),
        user_id_b64: "dXNlcjE=".into(),
        user_name: "alice".into(),
        encrypted_private_key_b64: "cGsx".into(),
        nonce_b64: "bm9uY2Ux".into(),
        sign_count: 42,
        transports: vec!["internal".into()],
        updated_at: HlcTimestamp::new(1000, 0, "dev-a"),
        deleted: false,
    };
    let p_new_stale_counter = SyncedPasskeyEntry {
        sign_count: 17,
        user_name: "alice@work".into(),
        updated_at: HlcTimestamp::new(2000, 0, "dev-b"),
        ..p_old.clone()
    };
    let merged = p_old.merge(&p_new_stale_counter);
    assert_eq!(merged.sign_count, 42);
    assert_eq!(merged.user_name, "alice@work");
    assert_eq!(p_new_stale_counter.merge(&p_old), merged);

    // BYOC delta path + zstd/AEAD seal/unseal
    let hlc = HlcTimestamp::new(1_700_000_000_123, 7, "dev-1");
    let rel = byoc_delta_rel_path("ns_abcdef01", "dev-1", 42, &hlc).unwrap();
    assert_eq!(
        rel,
        "namespaces/ns_abcdef01/deltas/dev-1/000000000042-1700000000123-000007.aetherdelta"
    );
    assert!(byoc_delta_rel_path("../etc", "dev-1", 1, &hlc).is_err());

    let delta = SyncDeltaV2 {
        version: SYNC_DELTA_V2_VERSION,
        namespace_id: "ns_abcdef01".into(),
        device_id: "dev-1".into(),
        seq: 42,
        hlc: hlc.clone(),
        notes: vec![SyncedNote {
            id: "n1".into(),
            title: "Plan".into(),
            body_markdown: "# Roadmap".into(),
            workspace_id: Some("ws-research".into()),
            pinned: true,
            tags: vec!["v4".into()],
            created_at: 100,
            updated_at: hlc.clone(),
            deleted: false,
        }],
        tasks: vec![SyncedTask {
            id: "task-1".into(),
            title: "Ship Sync v2".into(),
            completed: false,
            due_at: None,
            workspace_id: Some("ws-work".into()),
            url: None,
            priority: 1,
            created_at: 100,
            updated_at: hlc.clone(),
            deleted: false,
        }],
        send_tabs: vec![
            SendTabPayload {
                id: "st-1".into(),
                url: "https://example.org/doc".into(),
                title: "Doc".into(),
                sender_device_id: "dev-1".into(),
                target_device_id: Some("dev-2".into()),
                target_workspace_id: None,
                sent_at_ms: 999,
            },
            SendTabPayload {
                id: "st-xss".into(),
                url: "javascript:alert(1)".into(),
                title: "Bad".into(),
                sender_device_id: "dev-1".into(),
                target_device_id: None,
                target_workspace_id: None,
                sent_at_ms: 999,
            },
        ],
        ..Default::default()
    };

    let key = [0xABu8; SYNC_KEY_LEN];
    let mut sealed = seal_delta_v2(&delta, &key).unwrap();
    assert_eq!(&sealed[..4], SYNC_DELTA_V2_MAGIC);
    let unsealed = unseal_delta_v2(&sealed, &key).unwrap();
    assert_eq!(unsealed.notes, delta.notes);
    assert_eq!(unsealed.tasks, delta.tasks);
    assert_eq!(unsealed.send_tabs.len(), 1);
    assert_eq!(unsealed.send_tabs[0].id, "st-1");

    // Wrong key & tampered byte rejected
    assert!(unseal_delta_v2(&sealed, &[0xCDu8; SYNC_KEY_LEN]).is_err());
    let last = sealed.len() - 1;
    sealed[last] ^= 0xFF;
    assert!(unseal_delta_v2(&sealed, &key).is_err());

    // Pairing code generator & validator
    let code = generate_pairing_code();
    assert_eq!(code.len(), 6);
    assert_eq!(validate_pairing_code(&code).unwrap(), code);
    let formatted = format!("{}-{}", &code[..3], &code[3..]);
    assert_eq!(
        validate_pairing_code(&formatted.to_ascii_lowercase()).unwrap(),
        code
    );
    assert!(validate_pairing_code("AB3D9U").is_err()); // 'U' excluded in Crockford
    assert!(validate_pairing_code("AB3D9O").is_err()); // 'O' excluded
    assert!(validate_pairing_code("AB3D9").is_err()); // too short
}

#[test]
fn sec35_unseal_delta_v2_sanitizes_tasks_extensions_notes_and_private_workspaces() {
    let hlc = HlcTimestamp::new(1_700_000_000_123, 1, "dev-1");
    let delta = SyncDeltaV2 {
        version: SYNC_DELTA_V2_VERSION,
        namespace_id: "ns_sec35".into(),
        device_id: "dev-1".into(),
        seq: 1,
        hlc: hlc.clone(),
        notes: vec![
            SyncedNote {
                id: "n-ok".into(),
                title: "Hello\x07World".into(),
                body_markdown: "line1\n\tline2\x00".into(),
                workspace_id: Some("ws-work".into()),
                pinned: false,
                tags: vec![],
                created_at: 1,
                updated_at: hlc.clone(),
                deleted: false,
            },
            SyncedNote {
                id: "n-priv".into(),
                title: "Secret".into(),
                body_markdown: "nope".into(),
                workspace_id: Some("Private:hidden".into()),
                pinned: false,
                tags: vec![],
                created_at: 1,
                updated_at: hlc.clone(),
                deleted: false,
            },
        ],
        tasks: vec![SyncedTask {
            id: "t1".into(),
            title: "Task\x1b".into(),
            completed: false,
            due_at: None,
            workspace_id: None,
            url: Some("javascript:alert(1)".into()),
            priority: 1,
            created_at: 1,
            updated_at: hlc.clone(),
            deleted: false,
        }],
        extensions: vec![SyncedExtensionManifest {
            id: "ext-1".into(),
            chromium_id: None,
            name: "Ext".into(),
            version: "1.0".into(),
            enabled: true,
            pinned_to_toolbar: false,
            update_url: Some("http://insecure.example/update.xml".into()),
            updated_at: hlc,
            deleted: false,
        }],
        ..Default::default()
    };

    let key = [0x55u8; SYNC_KEY_LEN];
    let sealed = seal_delta_v2(&delta, &key).unwrap();
    let opened = unseal_delta_v2(&sealed, &key).unwrap();
    assert_eq!(opened.notes.len(), 1);
    assert_eq!(opened.notes[0].title, "HelloWorld");
    assert_eq!(opened.notes[0].body_markdown, "line1\n\tline2");
    assert_eq!(opened.tasks[0].url, None);
    assert_eq!(opened.tasks[0].title, "Task");
    assert_eq!(opened.extensions[0].update_url, None);
}
