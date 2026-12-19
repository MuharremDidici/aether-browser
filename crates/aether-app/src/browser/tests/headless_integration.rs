//! Headless engine bootstrap, IPC argument parsing, patch merging, and media/startup tests.

use super::helpers::{dummy_tab, make_headless_test_event_loop};
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[test]
fn screenshot_args_importer_args_and_session_fallback_parse_cleanly() {
    use super::super::ipc_data::{parse_importer_run_args, resolve_session_save_tabs};
    use super::super::ipc_tabs::parse_screenshot_request;

    let (id1, mode1, clip1) = parse_screenshot_request(
        &[
            json!("region"),
            json!({ "x": 5, "y": 10, "width": 100, "height": 50 }),
        ],
        Some("tab-active"),
    );
    assert_eq!(id1, "tab-active");
    assert_eq!(mode1, "region");
    assert_eq!(
        clip1.map(|c| (c.x, c.y, c.width, c.height)),
        Some((5, 10, 100, 50))
    );

    let (id2, mode2, clip2) = parse_screenshot_request(
        &[
            json!({ "tabId": "t2", "mode": "region", "clip": { "x": 1, "y": 2, "width": 3, "height": 4 } }),
        ],
        Some("tab-active"),
    );
    assert_eq!(id2, "t2");
    assert_eq!(mode2, "region");
    assert_eq!(clip2.map(|c| (c.width, c.height)), Some((3, 4)));

    let (bid, opts) = parse_importer_run_args(&[json!({
        "browserId": "chrome",
        "bookmarks": false,
        "history": true,
        "passwords": true,
        "passwordsCsv": "name,url,username,password\n"
    })]);
    assert_eq!(bid, "chrome");
    assert!(!opts.bookmarks);
    assert!(opts.history);
    assert!(opts.passwords);
    assert!(opts.passwords_csv.is_some());

    let fallback = json!([
        { "url": "aether://newtab", "title": "New Tab" },
        { "url": "https://rust-lang.org", "title": "Rust" },
        { "url": "https://secret.example", "title": "Private", "isPrivate": true }
    ]);
    let saved = resolve_session_save_tabs(&[], "ws-default", false, Some(&fallback));
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].url, "https://rust-lang.org");
    assert_eq!(saved[0].title, "Rust");

    // Private workspaces never persist tabs or accept fallback tabs.
    let priv_ws_saved = resolve_session_save_tabs(&[], "ws-private", true, Some(&fallback));
    assert!(priv_ws_saved.is_empty());

    // Live tabs filter strictly to active non-private workspace and exclude private tabs.
    let t_ws1 = dummy_tab("t1", "ws-default", false, 10);
    let mut t_priv = dummy_tab("t2", "ws-default", false, 20);
    t_priv.is_private = true;
    t_priv.url = "https://private.example".into();
    let mut t_other_ws = dummy_tab("t3", "ws-work", false, 30);
    t_other_ws.url = "https://work.example".into();
    let scoped = resolve_session_save_tabs(&[t_ws1, t_priv, t_other_ws], "ws-default", false, None);
    assert_eq!(scoped.len(), 1);
    assert_eq!(scoped[0].id, "t1");
}

#[test]
fn merge_json_object_patch_deep_merges_nested_objects() {
    let mut cur = json!({
        "theme": "dark",
        "shield": {
            "enabled": true,
            "adBlock": true,
            "httpsOnly": false,
            "customWhitelist": ["a.example"]
        },
        "eco": {
            "mode": "eco",
            "throttleBackgroundTabs": true
        }
    });
    let patch = json!({
        "shield": {
            "httpsOnly": true
        }
    });
    super::super::merge_json_object_patch(&mut cur, Some(&patch), "BrowserSettings").unwrap();
    assert_eq!(cur["theme"], json!("dark"));
    assert_eq!(cur["shield"]["enabled"], json!(true));
    assert_eq!(cur["shield"]["adBlock"], json!(true));
    assert_eq!(cur["shield"]["httpsOnly"], json!(true));
    assert_eq!(cur["shield"]["customWhitelist"], json!(["a.example"]));
    assert_eq!(cur["eco"]["mode"], json!("eco"));
}

#[test]
fn media_control_never_fabricates_paused_state_without_known_media() {
    use super::super::ipc_media_ai::should_update_media_paused;

    assert_eq!(should_update_media_paused(false, false, "pause"), None);
    assert_eq!(should_update_media_paused(false, false, "toggle"), None);
    assert_eq!(should_update_media_paused(false, false, "play"), None);

    assert_eq!(should_update_media_paused(true, false, "pause"), Some(true));
    assert_eq!(should_update_media_paused(true, true, "play"), Some(false));
    assert_eq!(
        should_update_media_paused(true, false, "toggle"),
        Some(true)
    );
    assert_eq!(
        should_update_media_paused(true, true, "toggle"),
        Some(false)
    );
    assert_eq!(should_update_media_paused(true, false, "unknown"), None);
}

#[test]
fn headless_snapshot_bootstrap_matches_individual_ipcs_and_inline_autofill() {
    use super::super::{BrowserEngine, IpcReply};
    use crate::app_runtime::AppRuntime;
    use crate::events::UserEvent;

    let temp_dir = std::env::temp_dir().join(format!("aether-headless-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let event_loop = make_headless_test_event_loop();
    let window = tao::window::WindowBuilder::new()
        .with_visible(false)
        .with_title("aether-headless-test")
        .build(&event_loop)
        .expect("headless hidden window");
    let window_id = window.id();
    let proxy = event_loop.create_proxy();
    let runtime = AppRuntime::initialize(temp_dir.clone(), proxy.clone(), false);
    let mut engine = BrowserEngine::new_with_runtime(
        Arc::clone(&runtime),
        proxy.clone(),
        false,
        Some(window_id),
    );

    // Seed non-empty storage state to verify exact parity between bootstrap & individual channels.
    {
        let mut st = runtime.storage.lock().unwrap();
        st.add_bookmark(
            "Rust".into(),
            "https://www.rust-lang.org".into(),
            "Bookmarks Bar".into(),
            None,
        );
    }

    let invoke = |eng: &mut BrowserEngine, id: &str, channel: &str, args: serde_json::Value| {
        let raw = json!({ "id": id, "channel": channel, "args": args }).to_string();
        match eng.handle_ipc_raw(&raw, &window) {
            Some(IpcReply::Immediate(rid, true, val)) => {
                assert_eq!(rid, id);
                val
            }
            other => panic!("expected Immediate Ok for {channel}, got {other:?}"),
        }
    };

    let snapshot = invoke(&mut engine, "snap-1", "app:get-snapshot", json!([]));
    let bootstrap = snapshot
        .get("bootstrap")
        .and_then(|v| v.as_object())
        .expect("app:get-snapshot must include bootstrap object");

    let expected_channels = [
        ("bookmarks", "bookmarks:list"),
        ("downloads", "downloads:list"),
        ("boosts", "boosts:list"),
        ("updater", "updater:get-state"),
        ("tunnel", "tunnel:get-status"),
        ("extensions", "extensions:list"),
        ("profiles", "profiles:list"),
        ("sidebar", "sidebar:get-state"),
        ("vaultStatus", "vault:get-status"),
    ];
    for (key, channel) in expected_channels {
        let individual = invoke(&mut engine, &format!("chk-{key}"), channel, json!([]));
        assert_eq!(
            bootstrap.get(key),
            Some(&individual),
            "bootstrap.{key} must match individual IPC channel {channel}"
        );
    }

    // Fast settings patch stays Immediate; blocklist-changing patch defers Shield recompile off-thread.
    let fast_raw = json!({
        "id": "set-fast",
        "channel": "settings:update",
        "args": [{ "showBookmarksBar": false }]
    })
    .to_string();
    assert!(matches!(
        engine.handle_ipc_raw(&fast_raw, &window),
        Some(IpcReply::Immediate(ref id, true, _)) if id == "set-fast"
    ));

    let blocklist_raw = json!({
        "id": "set-blocklist",
        "channel": "settings:update",
        "args": [{ "shield": { "customBlocklist": ["||tracker.example^"] } }]
    })
    .to_string();
    assert!(matches!(
        engine.handle_ipc_raw(&blocklist_raw, &window),
        Some(IpcReply::Deferred)
    ));

    // Exercise UserEvent::InlineAutofillRequested and BrowserEngine::on_inline_autofill_requested.
    let mut web_tab = dummy_tab("tab-login", "ws-default", false, 100);
    web_tab.url = "https://accounts.example/login".into();
    engine.tabs.push(web_tab);
    engine.tab_state.active_tab_id = Some("tab-login".into());

    let inline_ev = UserEvent::InlineAutofillRequested {
        window_id,
        tab_id: "tab-login".into(),
        origin: "https://accounts.example".into(),
        kind: "password".into(),
    };
    assert!(proxy.send_event(inline_ev).is_ok());

    // Locked vault path + unlocked vault path across password/card/address kinds.
    engine.on_inline_autofill_requested("tab-login", "https://accounts.example", "password");
    {
        let mut vault = runtime.vault.lock().unwrap();
        vault.setup("HeadlessVaultPass!42").unwrap();
        assert!(vault.is_unlocked());
    }
    engine.on_inline_autofill_requested("tab-login", "https://accounts.example", "password");
    engine.on_inline_autofill_requested("tab-login", "https://accounts.example", "card");
    engine.on_inline_autofill_requested("tab-login", "https://accounts.example", "address");
    // Origin mismatch must safely no-op.
    engine.on_inline_autofill_requested("tab-login", "https://evil.example", "password");

    let inline_fill = invoke(
        &mut engine,
        "fill-1",
        "vault:autofill-inline",
        json!([{ "tabId": "tab-login", "kind": "password", "itemId": "missing" }]),
    );
    assert_eq!(inline_fill["ok"], json!(false));

    if let Some(ref tunnel) = runtime.tunnel {
        tunnel.shutdown();
    }
    drop(engine);
    drop(runtime);
    drop(window);
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn startup_profiles_persist_and_coalesced_zoom_saver_avoid_hot_path_disk_writes() {
    use crate::app_runtime::{
        schedule_coalesced_origin_zoom_save, should_persist_profiles_on_startup,
    };
    use aether_core::models::ProfilesManifest;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    let mut manifest = ProfilesManifest::default();
    assert!(should_persist_profiles_on_startup(
        false, &manifest, "default"
    ));
    if let Some(p) = manifest.profiles.first_mut() {
        p.last_used_at = 1_700_000_000_000;
    }
    assert!(!should_persist_profiles_on_startup(
        true, &manifest, "default"
    ));
    assert!(should_persist_profiles_on_startup(true, &manifest, "work"));

    // Coalesce 10 rapid zoom updates into at most 1 background writer thread.
    let temp_dir = std::env::temp_dir().join(format!("aether-zoom-coalesce-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let zoom_path = temp_dir.join("zoom-levels.json");
    let zooms = Arc::new(Mutex::new(HashMap::new()));
    let save_lock = Arc::new(Mutex::new(()));
    let dirty = Arc::new(AtomicBool::new(false));
    let active = Arc::new(AtomicBool::new(false));

    let mut spawns = 0usize;
    for step in 1..=10 {
        let factor = 1.0 + (step as f64) * 0.1;
        zooms
            .lock()
            .unwrap()
            .insert("https://zoom.example".to_string(), factor);
        if schedule_coalesced_origin_zoom_save(
            Arc::clone(&zooms),
            Arc::clone(&save_lock),
            Arc::clone(&dirty),
            Arc::clone(&active),
            zoom_path.clone(),
            Duration::from_millis(35),
        ) {
            spawns += 1;
        }
    }
    assert_eq!(
        spawns, 1,
        "rapid zoom bursts must coalesce onto 1 worker thread"
    );

    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while (active.load(Ordering::Acquire) || !zoom_path.exists())
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    let raw = std::fs::read_to_string(&zoom_path).expect("zoom-levels.json should exist");
    let saved: HashMap<String, f64> = serde_json::from_str(&raw).unwrap();
    let saved_factor = *saved.get("https://zoom.example").unwrap();
    assert!((saved_factor - 2.0).abs() < 1e-6);

    let _ = std::fs::remove_dir_all(&temp_dir);
}
