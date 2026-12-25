//! Unit tests for the sync scheduler, pairing material, vault reload, open-tab merge, and BYOC CRDT sync.

use super::byoc::run_byoc_folder_sync_core;
use super::byos::{
    derive_deterministic_pairing_material, merge_synced_open_tabs_into_tabs,
    reload_vault_after_sync,
};
use super::handlers_sync::parse_collections_patch;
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
    let cols = parse_collections_patch(&json!({
        "bookmarks": true,
        "history": true,
        "openTabs": true,
        "vault": true
    }))
    .unwrap();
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
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: 0,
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
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: 0,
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
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: 0,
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
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: 0,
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

#[test]
fn offline_pairing_requires_256bit_secret_or_12char_passphrase_and_guards_existing_key() {
    use super::handlers_deferred::{create_pairing_core, join_pairing_core_with_wait};
    use aether_core::sync::{
        load_sync_state, parse_and_normalize_recovery_secret, validate_sync_kdf_meta,
    };

    let dir_a = std::env::temp_dir().join(format!("aether-pair-off-a-{}", Uuid::new_v4()));
    let dir_b = std::env::temp_dir().join(format!("aether-pair-off-b-{}", Uuid::new_v4()));
    let shared_folder = std::env::temp_dir().join(format!("aether-pair-off-f-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();
    std::fs::create_dir_all(&shared_folder).unwrap();

    // Create offline generates a full 256-bit recovery secret (NEVER a 6-char 30-bit code).
    let created = create_pairing_core(&dir_a, None, None, None, None).unwrap();
    assert_eq!(created["ok"], true);
    assert_eq!(created["mode"], "offline-recovery-secret");
    assert!(created.get("pairingCode").is_none());
    let recovery = created["recoverySecret"].as_str().unwrap().to_string();
    assert!(parse_and_normalize_recovery_secret(&recovery).is_ok());

    // Calling offline create again when a key already exists MUST error (never return fresh code with unrelated ns!).
    assert!(create_pairing_core(&dir_a, None, None, None, None).is_err());

    // Short 6-char codes and <12-char passphrases are strictly rejected offline.
    let wait = std::time::Duration::from_secs(20);
    assert!(join_pairing_core_with_wait(&dir_b, "AE7H9R", None, None, None, None, None, wait).is_err());
    assert!(join_pairing_core_with_wait(&dir_b, "short-pw", None, None, None, None, None, wait).is_err());

    let joined =
        join_pairing_core_with_wait(&dir_b, &recovery, None, None, None, None, None, wait).unwrap();
    assert_eq!(joined["ok"], true);
    assert_eq!(joined["mode"], "offline-recovery-secret");

    let st_a = load_sync_state(&dir_a);
    let st_b = load_sync_state(&dir_b);
    assert!(st_a.has_key_configured());
    assert!(st_b.has_key_configured());
    assert_eq!(st_a.namespace_id, st_b.namespace_id);

    let kdf_a = st_a.kdf.as_ref().unwrap();
    let kdf_b = st_b.kdf.as_ref().unwrap();
    assert_eq!(kdf_a.algorithm, "scrypt");
    assert_eq!(kdf_b.algorithm, "scrypt");
    assert!(validate_sync_kdf_meta(kdf_a).is_ok());
    assert!(validate_sync_kdf_meta(kdf_b).is_ok());

    // Prove paired offline key works end-to-end with BYOC folder sync!
    let storage_a = Arc::new(Mutex::new(StorageManager::new(dir_a.clone())));
    storage_a.lock().unwrap().add_bookmark(
        "Paired".into(),
        "https://paired.example/".into(),
        "Sync".into(),
        None,
    );
    let storage_b = Arc::new(Mutex::new(StorageManager::new(dir_b.clone())));
    let folder = shared_folder.to_string_lossy().into_owned();
    let push = run_byoc_folder_sync_core(&dir_a, &storage_a, Some(&folder)).unwrap();
    assert!(push.report.delta_pushed.is_some());
    let pull = run_byoc_folder_sync_core(&dir_b, &storage_b, Some(&folder)).unwrap();
    assert_eq!(pull.report.deltas_pulled, 1);
    assert_eq!(storage_b.lock().unwrap().list_bookmarks().len(), 1);

    let _ = std::fs::remove_dir_all(&dir_a);
    let _ = std::fs::remove_dir_all(&dir_b);
    let _ = std::fs::remove_dir_all(&shared_folder);
}

#[test]
fn relay_v2_pairing_sync_and_send_tab_roundtrip_and_webdav_tier_config_guards() {
    use super::byoc::{
        enrich_sync_status_json, run_byoc_sync_core, run_relay_v2_sync_core, save_sync_tier_config,
        SyncTierConfig,
    };
    use super::handlers_deferred::{
        complete_pairing_initiator_core, create_pairing_core, join_pairing_core_with_wait,
        poll_sent_tabs_relay_core, send_tab_relay_core,
    };
    use aether_core::sync::{
        load_sync_state, random_sync_root_key, seal_bearer_token_dpapi, validate_sync_kdf_meta,
    };
    use base64::engine::general_purpose::STANDARD as B64;
    use base64::Engine;
    use std::collections::BTreeMap;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    #[derive(Default)]
    struct State {
        rooms: BTreeMap<String, (String, Vec<serde_json::Value>)>,
        deltas: BTreeMap<String, Vec<(u64, Vec<u8>)>>,
        checkpoint: BTreeMap<String, (String, u64, Vec<u8>)>,
        send_tabs: BTreeMap<String, Vec<serde_json::Value>>,
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let srv_state = Arc::new(Mutex::new(State::default()));
    let srv_state_bg = Arc::clone(&srv_state);

    let srv = std::thread::spawn(move || {
        while !stop_srv.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut req_line = String::new();
                    if reader.read_line(&mut req_line).is_err() || req_line.is_empty() {
                        continue;
                    }
                    let mut parts = req_line.split_whitespace();
                    let method = parts.next().unwrap_or("");
                    let target = parts.next().unwrap_or("/");
                    let (path, query) = target.split_once('?').unwrap_or((target, ""));
                    let mut len = 0usize;
                    let mut hdrs = BTreeMap::<String, String>::new();
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).is_err() {
                            break;
                        }
                        let t = line.trim_end_matches(['\r', '\n']);
                        if t.is_empty() {
                            break;
                        }
                        if let Some((k, v)) = t.split_once(':') {
                            let kl = k.trim().to_ascii_lowercase();
                            if kl == "content-length" {
                                len = v.trim().parse().unwrap_or(0);
                            }
                            hdrs.insert(kl, v.trim().to_string());
                        }
                    }
                    let mut body = vec![0u8; len];
                    if len > 0 {
                        let _ = std::io::Read::read_exact(&mut reader, &mut body);
                    }
                    let mut st = srv_state_bg.lock().unwrap();
                    let (code, extra, resp_body): (u16, Vec<(&str, String)>, Vec<u8>) =
                        if method == "POST" && path == "/v2/pair/create" {
                            let tok_bytes = random_sync_root_key();
                            let tok: String =
                                tok_bytes.iter().map(|b| format!("{b:02x}")).collect();
                            let room = "roomabcdef0123456789".to_string();
                            st.rooms.insert(room.clone(), (tok.clone(), Vec::new()));
                            (
                                201,
                                vec![],
                                serde_json::to_vec(&json!({
                                    "roomId": room,
                                    "roomToken": tok,
                                    "ttlSecs": 180,
                                    "expiresAtMs": 9999999999999u64,
                                    "maxAttempts": 3
                                }))
                                .unwrap(),
                            )
                        } else if let Some(rest) = path.strip_prefix("/v2/pair/") {
                            let is_msg = rest.ends_with("/msg");
                            let room = rest.trim_end_matches("/msg");
                            let supplied =
                                hdrs.get("x-pairing-token").cloned().unwrap_or_default();
                            if !is_msg && method == "DELETE" {
                                match st.rooms.get(room) {
                                    Some((want, _)) if want == &supplied => {
                                        st.rooms.remove(room);
                                        (
                                            200,
                                            vec![],
                                            serde_json::to_vec(&json!({
                                                "deleted": true,
                                                "roomId": room
                                            }))
                                            .unwrap(),
                                        )
                                    }
                                    _ => (403, vec![], br#"{"error":"invalid token"}"#.to_vec()),
                                }
                            } else {
                                match st.rooms.get_mut(room) {
                                    Some((want, msgs)) if want == &supplied => {
                                        if method == "POST" {
                                            let v: serde_json::Value =
                                                serde_json::from_slice(&body).unwrap();
                                            let seq = msgs.len() as u64 + 1;
                                            msgs.push(json!({
                                                "seq": seq,
                                                "senderRole": v["senderRole"],
                                                "payloadB64": v["payloadB64"],
                                                "createdAtMs": 1000 + seq
                                            }));
                                            (
                                                201,
                                                vec![],
                                                serde_json::to_vec(&json!({
                                                    "roomId": room,
                                                    "seq": seq,
                                                    "expiresAtMs": 9999999999999u64
                                                }))
                                                .unwrap(),
                                            )
                                        } else {
                                            (
                                                200,
                                                vec![],
                                                serde_json::to_vec(&json!({
                                                    "roomId": room,
                                                    "expiresAtMs": 9999999999999u64,
                                                    "messages": msgs
                                                }))
                                                .unwrap(),
                                            )
                                        }
                                    }
                                    _ => (403, vec![], br#"{"error":"invalid token"}"#.to_vec()),
                                }
                            }
                        } else if let Some(rest) = path.strip_prefix("/v2/ns/") {
                            let (ns, res) = rest.split_once('/').unwrap_or((rest, ""));
                            match (res, method) {
                                ("deltas", "POST") => {
                                    let list = st.deltas.entry(ns.into()).or_default();
                                    let seq = list.len() as u64 + 1;
                                    list.push((seq, body.clone()));
                                    (
                                        201,
                                        vec![],
                                        serde_json::to_vec(&json!({
                                            "namespaceId": ns,
                                            "seq": seq,
                                            "bytes": body.len(),
                                            "sha256": "00",
                                            "createdAtMs": 2000 + seq
                                        }))
                                        .unwrap(),
                                    )
                                }
                                ("deltas", "GET") => {
                                    let since = query
                                        .split('&')
                                        .find_map(|p| p.strip_prefix("since_seq="))
                                        .and_then(|s| s.parse::<u64>().ok())
                                        .unwrap_or(0);
                                    let list = st.deltas.get(ns).cloned().unwrap_or_default();
                                    let head = list.last().map_or(0, |(s, _)| *s);
                                    let ds: Vec<_> = list
                                        .into_iter()
                                        .filter(|(s, _)| *s > since)
                                        .map(|(s, b)| {
                                            json!({
                                                "seq": s,
                                                "bytes": b.len(),
                                                "sha256": "00",
                                                "createdAtMs": 2000 + s,
                                                "payloadB64": B64.encode(b)
                                            })
                                        })
                                        .collect();
                                    (
                                        200,
                                        vec![],
                                        serde_json::to_vec(&json!({
                                            "namespaceId": ns,
                                            "sinceSeq": since,
                                            "headSeq": head,
                                            "compactedBeforeSeq": 0,
                                            "deltas": ds
                                        }))
                                        .unwrap(),
                                    )
                                }
                                ("checkpoint", "GET") => match st.checkpoint.get(ns) {
                                    Some((etag, seq, data)) => (
                                        200,
                                        vec![
                                            ("ETag", etag.clone()),
                                            ("X-Checkpoint-Seq", seq.to_string()),
                                        ],
                                        data.clone(),
                                    ),
                                    None => (404, vec![], br#"{"error":"none"}"#.to_vec()),
                                },
                                ("checkpoint", "PUT") => {
                                    let etag = format!("\"ckpt-{}\"", body.len());
                                    st.checkpoint
                                        .insert(ns.into(), (etag.clone(), 1, body.clone()));
                                    (
                                        200,
                                        vec![("ETag", etag.clone())],
                                        serde_json::to_vec(&json!({
                                            "namespaceId": ns,
                                            "etag": etag,
                                            "compactedThroughSeq": 1,
                                            "prunedDeltas": 0,
                                            "bytes": body.len()
                                        }))
                                        .unwrap(),
                                    )
                                }
                                ("send-tab", "POST") => {
                                    let v: serde_json::Value =
                                        serde_json::from_slice(&body).unwrap();
                                    let list = st.send_tabs.entry(ns.into()).or_default();
                                    let seq = list.len() as u64 + 1;
                                    let id = v["id"].as_str().unwrap_or("x").to_string();
                                    list.push(json!({
                                        "seq": seq,
                                        "id": id,
                                        "targetDeviceId": v.get("targetDeviceId"),
                                        "payload": v,
                                        "createdAtMs": 3000 + seq
                                    }));
                                    (
                                        201,
                                        vec![],
                                        serde_json::to_vec(&json!({
                                            "namespaceId": ns,
                                            "id": id,
                                            "seq": seq,
                                            "createdAtMs": 3000 + seq
                                        }))
                                        .unwrap(),
                                    )
                                }
                                ("send-tab", "GET") => {
                                    let list = st.send_tabs.get(ns).cloned().unwrap_or_default();
                                    (
                                        200,
                                        vec![],
                                        serde_json::to_vec(&json!({
                                            "namespaceId": ns,
                                            "headSeq": list.len(),
                                            "items": list
                                        }))
                                        .unwrap(),
                                    )
                                }
                                _ => (404, vec![], b"{}".to_vec()),
                            }
                        } else {
                            (404, vec![], b"{}".to_vec())
                        };

                    let mut hdr = format!(
                        "HTTP/1.1 {code} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                        resp_body.len()
                    );
                    for (k, v) in extra {
                        hdr.push_str(&format!("{k}: {v}\r\n"));
                    }
                    hdr.push_str("\r\n");
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(&resp_body);
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let relay_url = format!("http://{addr}");
    let dir_a = std::env::temp_dir().join(format!("aether-relay-a-{}", Uuid::new_v4()));
    let dir_b = std::env::temp_dir().join(format!("aether-relay-b-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();

    // Device A creates zero-knowledge X25519 pairing room; Device B joins and completes DH.
    let created =
        create_pairing_core(&dir_a, Some(&relay_url), Some(true), Some(120), None).unwrap();
    assert_eq!(created["ok"], true);
    assert_eq!(created["mode"], "relay-x25519-e2ee");
    let pairing_secret = created["pairingSecret"].as_str().unwrap().to_string();
    let room_id = created["roomId"].as_str().unwrap().to_string();
    let room_token = created["roomToken"].as_str().unwrap().to_string();

    // Drive initiator responder in background thread just like the IPC handler does.
    let dir_a_bg = dir_a.clone();
    let room_id_bg = room_id.clone();
    let init_task = std::thread::spawn(move || {
        for _ in 0..40 {
            if complete_pairing_initiator_core(&dir_a_bg, Some(&room_id_bg), None).unwrap_or(false) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    });

    let joined = join_pairing_core_with_wait(
        &dir_b,
        &pairing_secret,
        Some(&room_id),
        Some(&room_token),
        Some(&relay_url),
        Some(true),
        None,
        Duration::from_secs(5),
    )
    .unwrap();
    assert!(init_task.join().unwrap(), "initiator must complete X25519 handshake");
    assert_eq!(joined["ok"], true);
    assert_eq!(joined["mode"], "relay-x25519-e2ee");

    // Verify room was consumed/deleted by Device B.
    assert!(srv_state.lock().unwrap().rooms.is_empty());

    let st_a = load_sync_state(&dir_a);
    let st_b = load_sync_state(&dir_b);
    assert_eq!(st_a.namespace_id, st_b.namespace_id);
    assert!(validate_sync_kdf_meta(st_b.kdf.as_ref().unwrap()).is_ok());

    // Verify sync_v2_byoc.json is DPAPI-sealed on disk (not plaintext JSON) after sync,
    // and wipe_sync_state overwrites & deletes sync.state.json, sync_tier.json, AND sync_v2_byoc.json!
    let storage_a = Arc::new(Mutex::new(StorageManager::new(dir_a.clone())));
    storage_a.lock().unwrap().add_bookmark(
        "Relay BM".into(),
        "https://relay.example.org/".into(),
        "Work".into(),
        None,
    );
    let storage_b = Arc::new(Mutex::new(StorageManager::new(dir_b.clone())));
    let pushed = run_relay_v2_sync_core(&dir_a, &storage_a, None).unwrap();
    assert!(pushed.report.delta_pushed.is_some());
    let byoc_disk = std::fs::read_to_string(dir_a.join("sync_v2_byoc.json")).unwrap();
    assert!(byoc_disk.starts_with("AETHERSYNCBYOC1:"));
    assert!(!byoc_disk.contains("relay.example.org"));

    let pulled = run_relay_v2_sync_core(&dir_b, &storage_b, None).unwrap();
    assert!(pulled.report.checkpoint_applied.is_some() || pulled.report.deltas_pulled == 1);
    assert_eq!(storage_b.lock().unwrap().list_bookmarks().len(), 1);

    // Send-Tab from A -> poll on B
    let sent = send_tab_relay_core(
        &dir_a,
        "https://docs.rs/aether",
        "Aether Docs",
        Some(&st_b.device_id),
        None,
        None,
    )
    .unwrap();
    assert_eq!(sent["ok"], true);
    let polled = poll_sent_tabs_relay_core(&dir_b, Some(0), false, false, None).unwrap();
    assert_eq!(polled["items"].as_array().unwrap().len(), 1);
    assert_eq!(polled["items"][0]["url"], "https://docs.rs/aether");

    // Verify WebDAV config redacts encrypted secrets in enriched status and rejects HTTP SSRF URLs.
    let dav_cfg = SyncTierConfig {
        tier: "tier2-byoc".into(),
        byoc_provider: Some("webdav".into()),
        webdav_url: Some("http://insecure.example.com/dav".into()),
        webdav_username: Some("alice".into()),
        encrypted_webdav_password: Some(seal_bearer_token_dpapi("super-secret-pw").unwrap()),
        ..Default::default()
    };
    save_sync_tier_config(&dir_a, &dav_cfg).unwrap();
    let enriched = enrich_sync_status_json(&dir_a, &st_a.to_status(false));
    assert_eq!(enriched["hasWebdavPassword"], true);
    assert_eq!(enriched["hasWebdavToken"], false);
    assert!(enriched.get("encryptedWebdavPassword").is_none());
    assert!(run_byoc_sync_core(&dir_a, &storage_a, None, None).is_err());

    // SYNC-05: wipe_sync_state removes all three files
    super::scheduler::wipe_sync_state(&dir_a);
    assert!(!dir_a.join("sync.state.json").exists());
    assert!(!dir_a.join("sync_tier.json").exists());
    assert!(!dir_a.join("sync_v2_byoc.json").exists());

    stop.store(true, Ordering::Relaxed);
    srv.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir_a);
    let _ = std::fs::remove_dir_all(&dir_b);
}

#[test]
fn sync04_workspace_security_preserved_and_byoc_multi_collection_and_dpapi_migration() {
    use super::byoc::{load_or_init_byoc_replica, run_byoc_folder_sync_core};
    use aether_core::models::Workspace;
    use aether_core::sync::{
        load_sync_state, reconcile_local_storage, save_sync_state, SyncLocalState, SyncRecord,
        SyncSnapshot, SyncedWorkspace,
    };

    // 1. Reconcile workspace merge preserves local security fields & local is_private workspace
    let ws_dir = std::env::temp_dir().join(format!("aether-sync04-ws-{}", Uuid::new_v4()));
    let mut storage = StorageManager::new(ws_dir.clone());
    let mut local_ws = storage.workspaces();
    if let Some(w) = local_ws.iter_mut().find(|w| w.id == "ws-default") {
        w.route_mode = "tor".into();
        w.locked_by_biometric = true;
        w.biometric_auto_lock_minutes = 5;
        w.biometric_lock_on_blur = true;
        w.external_agent_policy = "blocked".into();
    }
    local_ws.push(Workspace {
        id: "ws-private".into(),
        name: "Private".into(),
        icon: "eye-off".into(),
        color: "rose".into(),
        partition: "private:ephemeral".into(),
        is_private: true,
        strict_isolation: true,
        theme_override: None,
        accent_override: None,
        route_mode: "tor".into(),
        locked_by_biometric: false,
        biometric_auto_lock_minutes: 0,
        biometric_lock_on_blur: false,
        external_agent_policy: "blocked".into(),
        routing_rules: Vec::new(),
    });
    storage.save_workspaces(local_ws).unwrap();

    let mut remote_snap = SyncSnapshot::default();
    remote_snap.workspaces.insert(
        "ws-default".into(),
        SyncRecord {
            id: "ws-default".into(),
            updated_at: 99_999,
            deleted: false,
            deleted_at: None,
            device_id: "dev-remote".into(),
            payload: Some(SyncedWorkspace {
                id: "ws-default".into(),
                name: "Renamed Home".into(),
                icon: "home".into(),
                color: "blue".into(),
                partition: "persist:default".into(),
                strict_isolation: true,
                theme_override: Some("nord".into()),
                accent_override: None,
            }),
        },
    );
    remote_snap.settings.insert(
        "sidebarAutoHide".into(),
        SyncRecord {
            id: "sidebarAutoHide".into(),
            updated_at: 99_999,
            deleted: false,
            deleted_at: None,
            device_id: "dev-remote".into(),
            payload: Some(json!(true)),
        },
    );
    storage.apply_synced_snapshot(&remote_snap, &SyncCollectionsConfig::default());
    let after_ws = storage.workspaces();
    let default_after = after_ws.iter().find(|w| w.id == "ws-default").unwrap();
    assert_eq!(default_after.name, "Renamed Home");
    assert_eq!(default_after.route_mode, "tor");
    assert!(default_after.locked_by_biometric);
    assert_eq!(default_after.biometric_auto_lock_minutes, 5);
    assert!(default_after.biometric_lock_on_blur);
    assert_eq!(default_after.external_agent_policy, "blocked");
    assert!(after_ws.iter().any(|w| w.id == "ws-private" && w.is_private));
    assert!(storage.settings_ref().sidebar_auto_hide);

    // 2. Legacy plaintext sync_v2_byoc.json migrates transparently to DPAPI-sealed file
    let mig_dir = std::env::temp_dir().join(format!("aether-sync05-mig-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&mig_dir).unwrap();
    let legacy_replica =
        aether_core::byoc_sync::SyncV2ReplicaState::new("ns_mig_0001", "dev-local").unwrap();
    let legacy_path = mig_dir.join("sync_v2_byoc.json");
    std::fs::write(&legacy_path, serde_json::to_vec(&legacy_replica).unwrap()).unwrap();
    let _loaded = load_or_init_byoc_replica(&mig_dir, "ns_mig_0001", "dev-local").unwrap();
    let on_disk = std::fs::read_to_string(&legacy_path).unwrap();
    assert!(on_disk.starts_with("AETHERSYNCBYOC1:"));

    // 3. BYOC multi-collection sync gates on state.collections (settings syncs even when bookmarks=false)
    let dir_a = std::env::temp_dir().join(format!("aether-byoc-mc-a-{}", Uuid::new_v4()));
    let dir_b = std::env::temp_dir().join(format!("aether-byoc-mc-b-{}", Uuid::new_v4()));
    let shared = std::env::temp_dir().join(format!("aether-byoc-mc-s-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();
    std::fs::create_dir_all(&shared).unwrap();
    let (kdf, root_key, ns) =
        derive_deterministic_pairing_material("multi-collection-byoc-passphrase").unwrap();
    let sealed_rk = seal_root_key_dpapi(&root_key).unwrap();
    for (dir, dev) in [(&dir_a, "dev-mc-a"), (&dir_b, "dev-mc-b")] {
        let st = SyncLocalState {
            device_id: dev.into(),
            namespace_id: Some(ns.clone()),
            kdf: Some(kdf.clone()),
            encrypted_root_key: Some(sealed_rk.clone()),
            collections: SyncCollectionsConfig {
                bookmarks: false,
                settings: true,
                workspaces: false,
                reading_list: false,
                history: false,
                open_tabs: false,
                vault: false,
            },
            ..Default::default()
        };
        save_sync_state(dir, &st).unwrap();
    }
    let st_a = Arc::new(Mutex::new(StorageManager::new(dir_a.clone())));
    {
        let mut s = st_a.lock().unwrap();
        s.add_bookmark("LocalOnly".into(), "https://localonly.example/".into(), "".into(), None);
        let mut cfg = s.settings();
        cfg.compact_mode = true;
        cfg.sidebar_auto_hide = true;
        s.update_settings(cfg);
    }
    let st_b = Arc::new(Mutex::new(StorageManager::new(dir_b.clone())));
    let folder = shared.to_string_lossy().into_owned();
    let _ = run_byoc_folder_sync_core(&dir_a, &st_a, Some(&folder)).unwrap();
    let pull_b = run_byoc_folder_sync_core(&dir_b, &st_b, Some(&folder)).unwrap();
    assert_eq!(pull_b.report.deltas_pulled, 1);
    assert!(st_b.lock().unwrap().list_bookmarks().is_empty(), "bookmarks=false must not sync bookmarks");
    assert!(st_b.lock().unwrap().settings_ref().compact_mode, "settings=true must sync over BYOC");
    assert!(st_b.lock().unwrap().settings_ref().sidebar_auto_hide, "v4 setting must sync over BYOC");
    let _ = (load_sync_state(&dir_b), reconcile_local_storage);

    drop(storage);
    let _ = std::fs::remove_dir_all(&ws_dir);
    let _ = std::fs::remove_dir_all(&mig_dir);
    let _ = std::fs::remove_dir_all(&dir_a);
    let _ = std::fs::remove_dir_all(&dir_b);
    let _ = std::fs::remove_dir_all(&shared);
}

#[test]
fn qa02_live_sync_server_e2e_pairing_pagination_race_compaction_auth_and_broadcast_send_tab() {
    use super::byoc::{load_sync_tier_config, run_relay_v2_sync_core, save_sync_tier_config, SyncTierConfig};
    use super::handlers_deferred::{
        complete_pairing_initiator_core, create_pairing_core, join_pairing_core_with_wait,
        poll_sent_tabs_relay_core, send_tab_relay_core,
    };
    use aether_core::byoc_sync::seal_checkpoint_v2;
    use aether_core::sync::{
        build_joiner_hello, derive_sync_subkeys, load_sync_state, open_initiator_bundle,
        save_sync_state, seal_bearer_token_dpapi, seal_delta_v2, unseal_root_key_dpapi,
        validate_sync_kdf_meta, BookmarkNode, BookmarkNodeKind, HlcTimestamp, PutCheckpointOutcome,
        SyncDeltaV2, SyncLocalState, SyncRelayV2Client, SYNC_DELTA_V2_VERSION,
    };
    use aether_sync_server::{derive_capability_token, spawn_server, SyncServerConfig};
    use base64::engine::general_purpose::STANDARD as B64;
    use base64::Engine;

    let srv_dir = std::env::temp_dir().join(format!("aether-qa02-srv-{}", Uuid::new_v4()));
    let dir_a = std::env::temp_dir().join(format!("aether-qa02-a-{}", Uuid::new_v4()));
    let dir_b = std::env::temp_dir().join(format!("aether-qa02-b-{}", Uuid::new_v4()));
    let dir_c = std::env::temp_dir().join(format!("aether-qa02-c-{}", Uuid::new_v4()));
    for d in [&srv_dir, &dir_a, &dir_b, &dir_c] {
        std::fs::create_dir_all(d).unwrap();
    }

    let cap_secret = b"qa02-closed-instance-capability-secret".to_vec();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    let mut cfg = SyncServerConfig::new("127.0.0.1:0".parse().unwrap(), &srv_dir);
    cfg.capability_secret = Some(cap_secret.clone());
    cfg.pair_ttl_secs = 180;
    cfg.pair_max_attempts = 3;

    let handle = rt.block_on(spawn_server(cfg)).unwrap();
    let addr = handle.local_addr();
    assert_eq!(addr.ip(), std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));
    let relay_url = format!("http://{addr}");

    // -------------------------------------------------------------------------
    // 1. Zero-knowledge X25519 pairing + transcript inspection on disk
    // -------------------------------------------------------------------------
    let created = create_pairing_core(&dir_a, Some(&relay_url), Some(true), Some(180), None).unwrap();
    assert_eq!(created["ok"], true);
    assert_eq!(created["mode"], "relay-x25519-e2ee");
    let pairing_secret = created["pairingSecret"].as_str().unwrap().to_string();
    let room_id = created["roomId"].as_str().unwrap().to_string();
    let room_token = created["roomToken"].as_str().unwrap().to_string();

    let st_a_init = load_sync_state(&dir_a);
    let root_key_a = unseal_root_key_dpapi(st_a_init.encrypted_root_key.as_deref().unwrap()).unwrap();
    let root_key_b64 = B64.encode(*root_key_a);

    let raw_client = SyncRelayV2Client::new(&relay_url, true, None).unwrap();
    let (kp_b, hello_b64) = build_joiner_hello(&pairing_secret, &room_id).unwrap();
    raw_client
        .pair_post_msg(&room_id, &room_token, "joiner_hello", &hello_b64)
        .unwrap();

    // Complete initiator handshake against real server and inspect persisted room JSON BEFORE delete.
    assert!(complete_pairing_initiator_core(&dir_a, Some(&room_id), None).unwrap());
    let pairing_file = srv_dir.join("pairing").join(format!("{room_id}.json"));
    assert!(pairing_file.exists(), "server pairing transcript must exist before consume");
    let transcript = std::fs::read_to_string(&pairing_file).unwrap();
    assert!(
        !transcript.contains(&pairing_secret),
        "server room transcript MUST NOT contain client-only pairing_secret"
    );
    assert!(
        !transcript.contains(&root_key_b64),
        "server room transcript MUST NOT contain plaintext root_key_b64"
    );
    assert!(
        !transcript.contains("root_key_b64"),
        "server room transcript MUST NOT expose bundle field names"
    );

    let fetched = raw_client.pair_get_msg(&room_id, &room_token, 0).unwrap();
    let bundle_msg = fetched
        .messages
        .iter()
        .find(|m| m.sender_role == "initiator_bundle")
        .expect("initiator_bundle must be posted");
    let opened_bundle =
        open_initiator_bundle(&bundle_msg.payload_b64, &kp_b.secret, &pairing_secret, &room_id)
            .unwrap();
    assert_eq!(opened_bundle.root_key_b64, root_key_b64);
    raw_client.pair_delete_room(&room_id, &room_token).unwrap();
    assert!(!pairing_file.exists(), "pairing room must be deleted after consume");

    // Also run full create -> join_pairing_core_with_wait -> initiator round-trip for Device B.
    let created2 =
        create_pairing_core(&dir_a, Some(&relay_url), Some(true), Some(180), None).unwrap();
    let ps2 = created2["pairingSecret"].as_str().unwrap().to_string();
    let rid2 = created2["roomId"].as_str().unwrap().to_string();
    let rtok2 = created2["roomToken"].as_str().unwrap().to_string();
    let dir_a_bg = dir_a.clone();
    let rid2_bg = rid2.clone();
    let init_thread = std::thread::spawn(move || {
        for _ in 0..50 {
            if complete_pairing_initiator_core(&dir_a_bg, Some(&rid2_bg), None).unwrap_or(false) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        false
    });
    let joined = join_pairing_core_with_wait(
        &dir_b,
        &ps2,
        Some(&rid2),
        Some(&rtok2),
        Some(&relay_url),
        Some(true),
        None,
        Duration::from_secs(5),
    )
    .unwrap();
    assert!(init_thread.join().unwrap(), "initiator must complete pairing");
    assert_eq!(joined["ok"], true);
    assert_eq!(joined["mode"], "relay-x25519-e2ee");
    assert!(!srv_dir.join("pairing").join(format!("{rid2}.json")).exists());

    let mut st_a = load_sync_state(&dir_a);
    let mut st_b = load_sync_state(&dir_b);
    assert_eq!(st_a.namespace_id, st_b.namespace_id);
    let ns = st_a.namespace_id.clone().unwrap();
    let kdf = st_a.kdf.clone().unwrap();
    let salt = validate_sync_kdf_meta(&kdf).unwrap();
    let subkeys = derive_sync_subkeys(&root_key_a, &salt).unwrap();

    // Provision closed-instance HMAC capability bearer token for Devices A, B, and C.
    let valid_bearer = derive_capability_token(&cap_secret, &ns);
    let sealed_bearer = seal_bearer_token_dpapi(&valid_bearer).unwrap();
    st_a.encrypted_bearer_token = Some(sealed_bearer.clone());
    st_b.encrypted_bearer_token = Some(sealed_bearer.clone());
    save_sync_state(&dir_a, &st_a).unwrap();
    save_sync_state(&dir_b, &st_b).unwrap();

    let st_c = SyncLocalState {
        device_id: "qa02-device-c".into(),
        namespace_id: Some(ns.clone()),
        kdf: Some(kdf.clone()),
        encrypted_root_key: st_a.encrypted_root_key.clone(),
        encrypted_bearer_token: Some(sealed_bearer.clone()),
        ..Default::default()
    };
    save_sync_state(&dir_c, &st_c).unwrap();
    save_sync_tier_config(
        &dir_c,
        &SyncTierConfig {
            tier: "tier1-spake2".into(),
            relay_url: Some(relay_url.clone()),
            relay_allow_loopback_http: Some(true),
            ..Default::default()
        },
    )
    .unwrap();

    // -------------------------------------------------------------------------
    // 4a. Bearer auth rejection (401 on missing token, 403 on wrong token)
    // -------------------------------------------------------------------------
    let no_auth_err = raw_client.pull_deltas(&ns, "", 0, Some(10)).unwrap_err();
    assert!(
        no_auth_err.contains("bearer token"),
        "empty bearer token must be rejected client-side, got: {no_auth_err}"
    );
    let raw_no_hdr = ureq::get(&format!("{relay_url}/v2/ns/{ns}/deltas?since_seq=0")).call();
    assert_eq!(raw_no_hdr.unwrap_err().into_response().unwrap().status(), 401);

    let wrong_auth_err = raw_client
        .pull_deltas(&ns, "deadbeef-wrong-token", 0, Some(10))
        .unwrap_err();
    assert!(
        wrong_auth_err.contains("403"),
        "wrong bearer must be rejected with 403, got: {wrong_auth_err}"
    );

    let ckpt_no_auth = ureq::put(&format!("{relay_url}/v2/ns/{ns}/checkpoint"))
        .set("Content-Type", "application/octet-stream")
        .send_bytes(b"unauth");
    assert_eq!(ckpt_no_auth.unwrap_err().into_response().unwrap().status(), 401);

    let ckpt_wrong_auth = ureq::put(&format!("{relay_url}/v2/ns/{ns}/checkpoint"))
        .set("Authorization", "Bearer deadbeef-wrong-token")
        .set("Content-Type", "application/octet-stream")
        .send_bytes(b"wrong");
    assert_eq!(ckpt_wrong_auth.unwrap_err().into_response().unwrap().status(), 403);

    // -------------------------------------------------------------------------
    // 2. Authenticated delta push/pull with >100 deltas pagination (125 deltas)
    // -------------------------------------------------------------------------
    for seq in 1..=125u64 {
        let delta = SyncDeltaV2 {
            version: SYNC_DELTA_V2_VERSION,
            namespace_id: ns.clone(),
            device_id: st_a.device_id.clone(),
            seq,
            hlc: HlcTimestamp::new(10_000 + seq, 0, &st_a.device_id),
            bookmark_nodes: vec![BookmarkNode {
                id: format!("qa02-bm-{seq:03}"),
                parent_id: None,
                kind: BookmarkNodeKind::Bookmark,
                title: format!("Bookmark {seq}"),
                url: Some(format!("https://page-{seq}.example.org/")),
                favicon: None,
                fractional_index: format!("{seq:04}"),
                created_at: 10_000 + seq,
                updated_at: HlcTimestamp::new(10_000 + seq, 0, &st_a.device_id),
                move_ts: HlcTimestamp::new(10_000 + seq, 0, &st_a.device_id),
                deleted: false,
            }],
            ..Default::default()
        };
        let sealed = seal_delta_v2(&delta, &subkeys.enc_key).unwrap();
        let pushed = raw_client.push_deltas(&ns, &valid_bearer, &sealed).unwrap();
        assert_eq!(pushed.seq, seq);
    }

    let storage_b = Arc::new(Mutex::new(StorageManager::new(dir_b.clone())));
    let pulled_b = run_relay_v2_sync_core(&dir_b, &storage_b, None).unwrap();
    assert_eq!(
        pulled_b.report.deltas_pulled, 125,
        "paginated pull must retrieve all 125 deltas across page boundary with zero drops"
    );
    assert_eq!(storage_b.lock().unwrap().list_bookmarks().len(), 125);
    let after_b_seq = load_sync_tier_config(&dir_b).relay_last_delta_seq.unwrap();
    let expected_b_seq = if pulled_b.report.delta_pushed.is_some() {
        126
    } else {
        125
    };
    assert_eq!(after_b_seq, expected_b_seq);

    // -------------------------------------------------------------------------
    // 3. Concurrent push race without pruning unpulled deltas (X-Compacted-Through-Seq)
    // -------------------------------------------------------------------------
    let race_b_seq = after_b_seq + 1;
    let race_a_seq = after_b_seq + 2;
    let race_b_delta = SyncDeltaV2 {
        version: SYNC_DELTA_V2_VERSION,
        namespace_id: ns.clone(),
        device_id: st_b.device_id.clone(),
        seq: race_b_seq,
        hlc: HlcTimestamp::new(20_000, 0, &st_b.device_id),
        bookmark_nodes: vec![BookmarkNode {
            id: "qa02-race-b".into(),
            parent_id: None,
            kind: BookmarkNodeKind::Bookmark,
            title: "Concurrent B".into(),
            url: Some("https://race-b.example.org/".into()),
            favicon: None,
            fractional_index: format!("{race_b_seq:04}"),
            created_at: 20_000,
            updated_at: HlcTimestamp::new(20_000, 0, &st_b.device_id),
            move_ts: HlcTimestamp::new(20_000, 0, &st_b.device_id),
            deleted: false,
        }],
        ..Default::default()
    };
    let race_b_push = raw_client
        .push_deltas(&ns, &valid_bearer, &seal_delta_v2(&race_b_delta, &subkeys.enc_key).unwrap())
        .unwrap();
    assert_eq!(race_b_push.seq, race_b_seq);

    // Replica A has NOT pulled race_b_seq yet, pushes race_a_seq, and compacts strictly through after_b_seq!
    let race_a_delta = SyncDeltaV2 {
        version: SYNC_DELTA_V2_VERSION,
        namespace_id: ns.clone(),
        device_id: st_a.device_id.clone(),
        seq: race_a_seq,
        hlc: HlcTimestamp::new(20_001, 0, &st_a.device_id),
        bookmark_nodes: vec![BookmarkNode {
            id: "qa02-race-a".into(),
            parent_id: None,
            kind: BookmarkNodeKind::Bookmark,
            title: "Concurrent A".into(),
            url: Some("https://race-a.example.org/".into()),
            favicon: None,
            fractional_index: format!("{race_a_seq:04}"),
            created_at: 20_001,
            updated_at: HlcTimestamp::new(20_001, 0, &st_a.device_id),
            move_ts: HlcTimestamp::new(20_001, 0, &st_a.device_id),
            deleted: false,
        }],
        ..Default::default()
    };
    let race_a_push = raw_client
        .push_deltas(&ns, &valid_bearer, &seal_delta_v2(&race_a_delta, &subkeys.enc_key).unwrap())
        .unwrap();
    assert_eq!(race_a_push.seq, race_a_seq);

    // -------------------------------------------------------------------------
    // 4b. Checkpoint compaction (X-Compacted-Through-Seq=after_b_seq keeps race_b_seq & race_a_seq!) & CAS conflict
    // -------------------------------------------------------------------------
    let mut replica_for_ckpt =
        aether_core::byoc_sync::SyncV2ReplicaState::new(&ns, &st_a.device_id).unwrap();
    let existing_ckpt = raw_client.get_checkpoint(&ns, &valid_bearer).unwrap();
    let mut cursor = 0u64;
    let mut current_etag: Option<String> = None;
    if let Some(ckpt) = existing_ckpt {
        assert_eq!(
            ckpt.checkpoint_seq, after_b_seq,
            "auto-compacted checkpoint must not exceed B's contiguous_seq"
        );
        let decoded =
            aether_core::byoc_sync::unseal_checkpoint_v2(&ckpt.bytes, &subkeys.enc_key).unwrap();
        replica_for_ckpt.apply_checkpoint(&decoded, 20_000).unwrap();
        cursor = ckpt.checkpoint_seq;
        current_etag = ckpt.etag;
    }
    while cursor < after_b_seq {
        let page = raw_client
            .pull_deltas(
                &ns,
                &valid_bearer,
                cursor,
                Some((after_b_seq - cursor).min(100) as usize),
            )
            .unwrap();
        assert!(!page.deltas.is_empty(), "missing delta before after_b_seq");
        for rec in page.deltas {
            if rec.seq <= after_b_seq {
                let d = aether_core::sync::unseal_delta_v2(
                    &B64.decode(rec.payload_b64).unwrap(),
                    &subkeys.enc_key,
                )
                .unwrap();
                replica_for_ckpt.apply_delta(&d, 20_000).unwrap();
                cursor = cursor.max(rec.seq);
            }
        }
    }
    let ckpt_bytes = seal_checkpoint_v2(&replica_for_ckpt.to_checkpoint(), &subkeys.enc_key).unwrap();
    let ckpt_etag = match raw_client
        .put_checkpoint(
            &ns,
            &valid_bearer,
            &ckpt_bytes,
            current_etag.as_deref(),
            Some(after_b_seq),
        )
        .unwrap()
    {
        PutCheckpointOutcome::Success(res) => {
            assert_eq!(res.compacted_through_seq, after_b_seq);
            res.etag
        }
        PutCheckpointOutcome::PreconditionFailed { .. } => {
            panic!("checkpoint PUT with matching ETag must succeed")
        }
    };

    // Stale ETag MUST conflict (412 Precondition Failed).
    match raw_client
        .put_checkpoint(
            &ns,
            &valid_bearer,
            &ckpt_bytes,
            Some("\"stale-etag\""),
            Some(after_b_seq),
        )
        .unwrap()
    {
        PutCheckpointOutcome::PreconditionFailed { .. } => {}
        PutCheckpointOutcome::Success(_) => panic!("stale If-Match ETag must return conflict"),
    }

    // Unpulled concurrent deltas race_b_seq & race_a_seq MUST remain intact!
    let survivors = raw_client
        .pull_deltas(&ns, &valid_bearer, after_b_seq, Some(100))
        .unwrap();
    let survivor_seqs: Vec<u64> = survivors.deltas.iter().map(|d| d.seq).collect();
    assert_eq!(survivor_seqs, vec![race_b_seq, race_a_seq]);

    // Replica C cold-syncs from checkpoint(after_b_seq) + survivors -> all 127 bookmarks!
    let storage_c = Arc::new(Mutex::new(StorageManager::new(dir_c.clone())));
    let sync_c = run_relay_v2_sync_core(&dir_c, &storage_c, None).unwrap();
    assert!(sync_c.report.checkpoint_applied.is_some());
    assert_eq!(sync_c.report.deltas_pulled, 2);
    assert_eq!(storage_c.lock().unwrap().list_bookmarks().len(), 127);
    let expected_c_seq = if sync_c.report.delta_pushed.is_some() {
        race_a_seq + 1
    } else {
        race_a_seq
    };
    assert_eq!(load_sync_tier_config(&dir_c).relay_last_delta_seq, Some(expected_c_seq));
    assert!(!ckpt_etag.is_empty());

    // -------------------------------------------------------------------------
    // 5. Multi-device broadcast Send-Tab NOT deleted by Device A's consume=true
    // -------------------------------------------------------------------------
    let bcast = send_tab_relay_core(
        &dir_c,
        "https://broadcast.example.org/release",
        "Broadcast Release",
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(bcast["ok"], true);

    let targeted = send_tab_relay_core(
        &dir_c,
        "https://targeted-a.example.org/private",
        "Only Device A",
        Some(&st_a.device_id),
        None,
        None,
    )
    .unwrap();
    assert_eq!(targeted["ok"], true);

    let a_first = poll_sent_tabs_relay_core(&dir_a, Some(0), true, false, None).unwrap();
    let a_urls: Vec<&str> = a_first["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["url"].as_str())
        .collect();
    assert!(a_urls.contains(&"https://broadcast.example.org/release"));
    assert!(a_urls.contains(&"https://targeted-a.example.org/private"));

    // Device B polls with consume=true and MUST still receive the broadcast tab (NOT the targeted one).
    let b_poll = poll_sent_tabs_relay_core(&dir_b, Some(0), true, false, None).unwrap();
    let b_urls: Vec<&str> = b_poll["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["url"].as_str())
        .collect();
    assert_eq!(b_urls, vec!["https://broadcast.example.org/release"]);

    // Device A re-polling from seq 0 sees broadcast still alive, targeted deleted by consume=true.
    let a_second = poll_sent_tabs_relay_core(&dir_a, Some(0), false, false, None).unwrap();
    let a_second_urls: Vec<&str> = a_second["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["url"].as_str())
        .collect();
    assert_eq!(a_second_urls, vec!["https://broadcast.example.org/release"]);

    rt.block_on(handle.shutdown());
    drop(rt);
    for d in [&srv_dir, &dir_a, &dir_b, &dir_c] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn sec34_sec40_byoc_path_guard_burn_generation_and_watcher_ttl_clamp() {
    use super::byoc::{is_unc_or_device_path, validate_byoc_folder_path, validate_safe_local_path};
    use super::handlers_deferred::MAX_PAIRING_WATCHER_TTL_MS;
    use super::scheduler::{current_burn_generation, wipe_sync_state};

    // UNC, device, and parent traversal paths rejected before any filesystem syscall
    assert!(is_unc_or_device_path(r"\\server\share\folder"));
    assert!(is_unc_or_device_path(r"\\?\GLOBALROOT\Device\Harddisk0"));
    assert!(is_unc_or_device_path(r"\\.\pipe\something"));
    assert!(is_unc_or_device_path("//server/share"));
    assert!(validate_safe_local_path(r"C:\tmp\..\secret").is_err());
    assert!(validate_byoc_folder_path(r"C:\nonexistent\..\escape").is_err());
    assert!(validate_byoc_folder_path(r"\\192.0.2.1\share\sync").is_err());

    // Monotonic per-profile burn generation advances on wipe_sync_state without affecting other dirs
    let dir = std::env::temp_dir().join(format!("aether-burn-gen-{}", Uuid::new_v4()));
    let other_dir = std::env::temp_dir().join(format!("aether-burn-other-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let before = current_burn_generation(&dir);
    let other_before = current_burn_generation(&other_dir);
    wipe_sync_state(&dir);
    assert!(current_burn_generation(&dir) > before);
    assert_eq!(current_burn_generation(&other_dir), other_before);
    assert_eq!(MAX_PAIRING_WATCHER_TTL_MS, 600_000);
    let _ = std::fs::remove_dir_all(&dir);
}
