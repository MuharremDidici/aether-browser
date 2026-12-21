//! Unit tests for the sync scheduler, pairing material, vault reload, open-tab merge, and BYOC CRDT sync.

use super::byoc::run_byoc_folder_sync_core;
use super::byos::{
    derive_deterministic_pairing_material, merge_synced_open_tabs_into_tabs,
    reload_vault_after_sync,
};
use super::handlers_sync::SyncConfigPatch;
use super::scheduler::{AutoSyncReason, AutoSyncScheduler, AUTO_SYNC_STARTUP_DELAY};
use aether_core::models::{SavedTab, Tab};
use aether_core::storage::StorageManager;
use aether_core::sync::{
    generate_recovery_secret, normalize_sync_secret, save_sync_state, seal_root_key_dpapi,
    SyncCollectionsConfig, SyncLocalState,
};
use aether_vault::PasswordVault;
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use uuid::Uuid;

#[test]
fn auto_sync_scheduler_gates_unconfigured_and_private_windows_as_noop() {
    let t0 = Instant::now();
    let mut sched = AutoSyncScheduler::new(t0);
    let in_flight = AtomicBool::new(false);

    // Unconfigured -> no-op at startup delay, debounce, and periodic intervals
    sched.mark_dirty(t0 + Duration::from_secs(1));
    assert_eq!(
        sched.try_acquire_sync(t0 + Duration::from_secs(20), false, false, &in_flight),
        None
    );
    assert!(!in_flight.load(Ordering::Acquire));
    assert_eq!(
        sched.try_acquire_sync(t0 + Duration::from_secs(700), false, false, &in_flight),
        None
    );
    assert!(!in_flight.load(Ordering::Acquire));

    // Private window -> no-op even when configured and past startup/debounce/periodic timers
    sched.mark_dirty(t0 + Duration::from_secs(5));
    assert_eq!(
        sched.try_acquire_sync(t0 + Duration::from_secs(40), true, true, &in_flight),
        None
    );
    assert!(!in_flight.load(Ordering::Acquire));
    // Dirty flag is preserved until a non-private window ticks
    assert!(sched.dirty_last_mutation.is_some());
}

#[test]
fn auto_sync_scheduler_initial_debounce_and_periodic_windows() {
    let t0 = Instant::now();
    let mut sched = AutoSyncScheduler::new(t0);
    let in_flight = AtomicBool::new(false);

    // Before 15s startup delay -> no-op
    assert_eq!(
        sched.try_acquire_sync(t0 + Duration::from_secs(14), true, false, &in_flight),
        None
    );

    // At 15s -> triggers initial check
    assert_eq!(
        sched.try_acquire_sync(t0 + AUTO_SYNC_STARTUP_DELAY, true, false, &in_flight),
        Some(AutoSyncReason::StartupInitial)
    );
    assert!(in_flight.swap(false, Ordering::AcqRel));

    // Immediately afterwards -> no-op
    assert_eq!(
        sched.try_acquire_sync(t0 + Duration::from_secs(16), true, false, &in_flight),
        None
    );

    // Trailing debounce window (~30s after last mutation)
    sched.mark_dirty(t0 + Duration::from_secs(20));
    assert_eq!(
        sched.try_acquire_sync(t0 + Duration::from_secs(49), true, false, &in_flight),
        None
    );
    // Second mutation pushes debounce window out
    sched.mark_dirty(t0 + Duration::from_secs(40));
    assert_eq!(
        sched.try_acquire_sync(t0 + Duration::from_secs(69), true, false, &in_flight),
        None
    );
    assert_eq!(
        sched.try_acquire_sync(t0 + Duration::from_secs(70), true, false, &in_flight),
        Some(AutoSyncReason::DebouncedMutation)
    );
    assert!(in_flight.swap(false, Ordering::AcqRel));

    // Periodic tick every 600s since last sync attempt (t0 + 70s)
    assert_eq!(
        sched.try_acquire_sync(t0 + Duration::from_secs(669), true, false, &in_flight),
        None
    );
    assert_eq!(
        sched.try_acquire_sync(t0 + Duration::from_secs(670), true, false, &in_flight),
        Some(AutoSyncReason::Periodic)
    );
    assert!(in_flight.swap(false, Ordering::AcqRel));
}

#[test]
fn auto_sync_scheduler_single_flight_guard_prevents_overlap() {
    let t0 = Instant::now();
    let mut sched = AutoSyncScheduler::new(t0);
    let in_flight = AtomicBool::new(true);

    // While another sync is already in flight, scheduler must not trigger
    assert_eq!(
        sched.try_acquire_sync(t0 + Duration::from_secs(20), true, false, &in_flight),
        None
    );
    assert!(!sched.initial_check_done);

    // Once the in-flight sync finishes, scheduler acquires the single-flight flag
    in_flight.store(false, Ordering::Release);
    assert_eq!(
        sched.try_acquire_sync(t0 + Duration::from_secs(20), true, false, &in_flight),
        Some(AutoSyncReason::StartupInitial)
    );
    assert!(in_flight.load(Ordering::Acquire));

    // A concurrent tick while still true is blocked
    sched.mark_dirty(t0 + Duration::from_secs(20));
    assert_eq!(
        sched.try_acquire_sync(t0 + Duration::from_secs(60), true, false, &in_flight),
        None
    );
}

#[test]
fn deterministic_pairing_material_matches_across_devices_for_passphrase_and_recovery() {
    let pass = "multi-device-passphrase-2026";
    let (kdf1, rk1, ns1) = derive_deterministic_pairing_material(pass).unwrap();
    let (kdf2, rk2, ns2) = derive_deterministic_pairing_material(pass).unwrap();
    assert_eq!(kdf1, kdf2);
    assert_eq!(ns1, ns2);
    assert_eq!(*rk1, *rk2);

    let rec = generate_recovery_secret();
    let norm1 = normalize_sync_secret(&rec, true).unwrap();
    let rec_lower = rec.replace('-', "").to_ascii_lowercase();
    let norm2 = normalize_sync_secret(&rec_lower, true).unwrap();
    let (rkdf1, rkey1, rns1) = derive_deterministic_pairing_material(&norm1).unwrap();
    let (rkdf2, rkey2, rns2) = derive_deterministic_pairing_material(&norm2).unwrap();
    assert_eq!(rkdf1, rkdf2);
    assert_eq!(rns1, rns2);
    assert_eq!(*rkey1, *rkey2);
}

#[test]
fn sync_collections_patch_supports_optional_history_open_tabs_and_vault() {
    let patch: SyncConfigPatch = serde_json::from_value(json!({
        "collections": {
            "bookmarks": true,
            "history": true,
            "openTabs": true,
            "vault": true
        }
    }))
    .unwrap();
    let cols = patch.collections.unwrap();
    assert_eq!(cols.bookmarks, Some(true));
    assert_eq!(cols.history, Some(true));
    assert_eq!(cols.open_tabs, Some(true));
    assert_eq!(cols.vault, Some(true));
}

#[test]
fn merge_synced_open_tabs_adds_hibernated_safe_tabs_only() {
    let workspaces = aether_core::models::default_workspaces();
    let mut tabs = vec![Tab {
        id: "existing-1".into(),
        url: "https://already.example/".into(),
        title: "Existing".into(),
        favicon: String::new(),
        workspace_id: "ws-default".into(),
        group_id: None,
        island_id: None,
        is_pinned: false,
        is_private: false,
        is_loading: false,
        is_audible: false,
        is_muted: false,
        is_pip: false,
        is_hibernated: false,
        is_suspended: false,
        media_paused: false,
        can_go_back: false,
        can_go_forward: false,
        zoom_factor: 1.0,
        last_active_at: 0,
        memory_kb: 0,
        cpu_percent: 0.0,
        blocked_count: None,
        parent_tab_id: None,
        scroll_y: None,
        thumbnail_url: None,
        pin_tier: "none".into(),
        essential_container_id: None,
        folder_id: None,
        last_touched_at: 0,
    }];
    let synced = vec![
        SavedTab {
            id: "dup-url".into(),
            url: "https://already.example/".into(),
            title: "Dup".into(),
            favicon: String::new(),
            is_pinned: false,
            is_muted: false,
            group_id: None,
            workspace_id: "ws-default".into(),
            zoom_factor: 1.0,
            scroll_y: None,
            island_id: None,
        },
        SavedTab {
            id: "priv-1".into(),
            url: "https://secret.example/".into(),
            title: "Priv".into(),
            favicon: String::new(),
            is_pinned: false,
            is_muted: false,
            group_id: None,
            workspace_id: "private:ephemeral".into(),
            zoom_factor: 1.0,
            scroll_y: None,
            island_id: None,
        },
        SavedTab {
            id: "xss-1".into(),
            url: "javascript:alert(1)".into(),
            title: "Bad".into(),
            favicon: String::new(),
            is_pinned: false,
            is_muted: false,
            group_id: None,
            workspace_id: "ws-default".into(),
            zoom_factor: 1.0,
            scroll_y: None,
            island_id: None,
        },
        SavedTab {
            id: "remote-1".into(),
            url: "https://docs.rs/".into(),
            title: "Docs".into(),
            favicon: String::new(),
            is_pinned: true,
            is_muted: true,
            group_id: None,
            workspace_id: "ws-default".into(),
            zoom_factor: 1.25,
            scroll_y: Some(120),
            island_id: None,
        },
    ];
    let added = merge_synced_open_tabs_into_tabs(
        &mut tabs,
        &synced,
        &workspaces,
        "ws-default",
        &["bank.example".to_string()],
    );
    assert_eq!(added, 1);
    assert_eq!(tabs.len(), 2);
    assert!(tabs[1].is_hibernated);
    assert_eq!(tabs[1].url, "https://docs.rs/");
    assert!(tabs[1].is_pinned);
    assert!(tabs[1].is_muted);
}

#[test]
fn reload_vault_after_sync_locks_and_reloads_encrypted_vault_envelope() {
    let dir = std::env::temp_dir().join(format!("aether-sync-vault-reload-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let remote_dir =
        std::env::temp_dir().join(format!("aether-sync-vault-remote-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&remote_dir).unwrap();

    let mut remote_vault = PasswordVault::new(remote_dir.clone());
    assert!(remote_vault.setup("remote-master-pw-123").unwrap());
    remote_vault
        .save(aether_core::models::VaultEntry {
            id: "e1".into(),
            title: "Synced Login".into(),
            origin: "https://synced.example".into(),
            username: "alice".into(),
            password: "synced-secret-password".into(),
            notes: None,
            created_at: 100,
            updated_at: 200,
            last_used_at: None,
            totp_secret: None,
            password_updated_at: 200,
            favorite: false,
            tags: Vec::new(),
            category: None,
        })
        .unwrap();
    let raw_envelope = std::fs::read_to_string(remote_dir.join("vault.enc.json")).unwrap();
    assert!(!raw_envelope.contains("synced-secret-password"));

    let mut local_storage = StorageManager::new(dir.clone());
    let local_vault = Arc::new(Mutex::new(PasswordVault::new(dir.clone())));
    let write_gen = Arc::new(AtomicU64::new(0));

    let snap = aether_core::sync::SyncSnapshot {
        vault_envelope_json: Some(raw_envelope),
        ..Default::default()
    };
    let cols = SyncCollectionsConfig {
        vault: true,
        ..Default::default()
    };
    let counts = local_storage.apply_synced_snapshot(&snap, &cols);
    assert_eq!(counts.vault, 1);

    let status = reload_vault_after_sync(&dir, &local_vault, &write_gen);
    assert!(status.initialized);
    assert!(!status.unlocked);
    assert_eq!(status.entry_count, 1);
    assert_eq!(write_gen.load(Ordering::Acquire), 1);
    assert!(local_vault
        .lock()
        .unwrap()
        .unlock("remote-master-pw-123")
        .unwrap());

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&remote_dir);
}

#[test]
fn byoc_folder_sync_roundtrip_pushes_and_pulls_encrypted_crdt_deltas() {
    let root_a = std::env::temp_dir().join(format!("aether-byoc-a-{}", Uuid::new_v4()));
    let root_b = std::env::temp_dir().join(format!("aether-byoc-b-{}", Uuid::new_v4()));
    let shared_folder = std::env::temp_dir().join(format!("aether-byoc-folder-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&root_a).unwrap();
    std::fs::create_dir_all(&root_b).unwrap();
    std::fs::create_dir_all(&shared_folder).unwrap();

    let (kdf, root_key, namespace_id) =
        derive_deterministic_pairing_material("correct-horse-battery-staple-99").unwrap();
    let sealed_key = seal_root_key_dpapi(&root_key).unwrap();

    for (dir, dev) in [(&root_a, "device-alpha"), (&root_b, "device-beta")] {
        let mut st = SyncLocalState {
            device_id: dev.to_string(),
            namespace_id: Some(namespace_id.clone()),
            kdf: Some(kdf.clone()),
            encrypted_root_key: Some(sealed_key.clone()),
            ..Default::default()
        };
        st.last_error = None;
        save_sync_state(dir, &st).unwrap();
    }

    let storage_a = Arc::new(Mutex::new(StorageManager::new(root_a.clone())));
    storage_a.lock().unwrap().add_bookmark(
        "Rust Book".into(),
        "https://doc.rust-lang.org/book/".into(),
        "Dev".into(),
        None,
    );
    let storage_b = Arc::new(Mutex::new(StorageManager::new(root_b.clone())));

    let folder_str = shared_folder.to_string_lossy().into_owned();
    let push_out = run_byoc_folder_sync_core(&root_a, &storage_a, Some(&folder_str))
        .expect("device A BYOC sync succeeds");
    assert!(push_out.report.delta_pushed.is_some());
    assert_eq!(push_out.revision, 1);

    let delta_rel = push_out.report.delta_pushed.as_ref().unwrap();
    let delta_file = shared_folder.join(delta_rel);
    assert!(delta_file.exists(), "encrypted delta file must exist");
    let raw_bytes = std::fs::read(&delta_file).unwrap();
    assert!(
        !String::from_utf8_lossy(&raw_bytes).contains("doc.rust-lang.org"),
        "delta file must be encrypted and not leak plaintext URLs"
    );

    let pull_out = run_byoc_folder_sync_core(&root_b, &storage_b, Some(&folder_str))
        .expect("device B BYOC sync succeeds");
    assert_eq!(pull_out.report.deltas_pulled, 1);
    assert_eq!(pull_out.merged_counts.bookmarks, 1);

    let b_bookmarks = storage_b.lock().unwrap().list_bookmarks();
    assert_eq!(b_bookmarks.len(), 1);
    assert_eq!(b_bookmarks[0].url, "https://doc.rust-lang.org/book/");
    assert_eq!(b_bookmarks[0].title, "Rust Book");
    assert_eq!(b_bookmarks[0].folder, "Dev");

    let _ = std::fs::remove_dir_all(&root_a);
    let _ = std::fs::remove_dir_all(&root_b);
    let _ = std::fs::remove_dir_all(&shared_folder);
}
