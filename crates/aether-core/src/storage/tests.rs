use super::atomic_io::is_sensitive_filename;
use super::*;
use crate::models::{DownloadItem, EcoMode};
use uuid::Uuid;

#[test]
fn corrupt_json_is_preserved_as_corrupt_bak_and_settings_ref_works() {
    let dir = std::env::temp_dir().join(format!("aether-corrupt-bak-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let settings_path = dir.join("settings.json");
    let corrupt_payload = "{ not valid json !!!";
    fs::write(&settings_path, corrupt_payload).unwrap();

    let store = StorageManager::new(dir.clone());
    assert_eq!(store.settings_ref().theme, "dark");
    assert_eq!(store.settings_ref().accent_id, "cobalt");

    let bak_path = dir.join("settings.json.corrupt.bak");
    assert!(bak_path.is_file(), "expected settings.json.corrupt.bak");
    assert_eq!(fs::read_to_string(&bak_path).unwrap(), corrupt_payload);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn single_bad_setting_field_preserves_corrupt_bak_and_salvages_other_settings() {
    let dir = std::env::temp_dir().join(format!("aether-settings-salvage-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let settings_path = dir.join("settings.json");
    let payload = r#"{
        "theme": "nord",
        "accentId": "emerald",
        "tabLayout": "vertical",
        "chromeStyle": "spatial",
        "framedCanvas": false,
        "compactMode": true,
        "showBookmarksBar": true,
        "defaultZoomFactor": 1.25,
        "language": "ja",
        "aiApiKey": "dpapi:v1:opaque-blob",
        "eco": {
            "mode": "unknown-future-mode",
            "hibernateAfterMinutes": 12
        },
        "tunnel": {
            "mode": "proxy",
            "customProxyUrl": "dpapi:v1:opaque-proxy"
        },
        "onboardingCompleted": true
    }"#;
    fs::write(&settings_path, payload).unwrap();

    let saved = load_settings_single_parse(&settings_path, true);
    assert_eq!(saved.theme, "nord");
    assert_eq!(saved.accent_id, "emerald");
    assert_eq!(saved.tab_layout, "vertical");
    assert_eq!(saved.chrome_style, "spatial");
    assert!(!saved.framed_canvas);
    assert!(saved.compact_mode);
    assert!(saved.show_bookmarks_bar);
    assert_eq!(saved.default_zoom_factor, 1.25);
    assert_eq!(saved.language, "ja");
    assert_eq!(saved.ai_api_key, "dpapi:v1:opaque-blob");
    assert_eq!(saved.tunnel.custom_proxy_url, "dpapi:v1:opaque-proxy");
    assert_eq!(saved.eco.mode, EcoMode::Eco); // default replaces invalid enum variant
    assert_eq!(saved.eco.hibernate_after_minutes, 12); // sibling preserved!
    assert!(saved.onboarding_completed);

    let bak_path = dir.join("settings.json.corrupt.bak");
    assert!(bak_path.is_file(), "expected settings.json.corrupt.bak");
    assert_eq!(fs::read_to_string(&bak_path).unwrap(), payload);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn read_settings_readonly_and_locked_new_perform_zero_side_effects() {
    let dir = std::env::temp_dir().join(format!("aether-readonly-lock-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let settings_path = dir.join("settings.json");
    let bad_json = "{ broken json";
    fs::write(&settings_path, bad_json).unwrap();

    // Side-effect-free readonly call creates no lock, no bak, no ACL rewrite.
    let ro = read_settings_readonly(&dir);
    assert_eq!(ro.theme, "dark");
    assert!(!dir.join(PROFILE_LOCK_FILENAME).exists());
    assert!(!dir.join("settings.json.corrupt.bak").exists());
    assert!(!is_path_user_only_acl_hardened(&dir));

    // Lock held by first instance -> second `StorageManager::new` must not mutate ACLs,
    // spawn writer thread, back up corrupt files, or overwrite files.
    let first = StorageManager::try_new(dir.clone()).expect("first lock succeeds");
    assert!(first.is_profile_locked());
    assert!(first.writer.is_enabled());

    let unlocked_dir =
        std::env::temp_dir().join(format!("aether-locked-no-acl-{}", Uuid::new_v4()));
    fs::create_dir_all(&unlocked_dir).unwrap();
    fs::write(unlocked_dir.join("settings.json"), r#"{"theme":"nord"}"#).unwrap();
    let lock_file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(unlocked_dir.join(PROFILE_LOCK_FILENAME))
        .unwrap();
    lock_file.try_lock().unwrap();

    let mut second = StorageManager::new(unlocked_dir.clone());
    assert!(!second.is_profile_locked());
    assert!(!second.writer.is_enabled());
    assert!(!is_path_user_only_acl_hardened(&unlocked_dir));
    let err = second
        .save_notes("must-not-write".into())
        .expect_err("unlocked profile must refuse save_notes");
    assert_eq!(err.kind(), std::io::ErrorKind::WouldBlock);
    assert!(second.save_workspaces(Vec::new()).is_err());
    assert!(second.save_tab_groups(Vec::new()).is_err());
    assert!(second.save_downloads(Vec::new()).is_err());
    assert!(second
        .save_session_snapshot("s".into(), Vec::new())
        .is_err());
    assert!(second.try_update_settings(second.settings()).is_err());
    second.flush();
    assert!(!unlocked_dir.join("notes.json").exists());

    drop(second);
    drop(lock_file);
    drop(first);
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&unlocked_dir);
}

#[test]
fn sensitive_filenames_include_devicekey_and_sync_v2_files() {
    for name in [
        "vault.devicekey.json",
        "sync_tier.json",
        "sync_v2_byoc.json",
        "VAULT.DEVICEKEY.JSON",
        "vault.enc.json",
        "settings.json",
    ] {
        assert!(
            is_sensitive_filename(Path::new(name)),
            "expected {name} sensitive"
        );
    }
    assert!(!is_sensitive_filename(Path::new("history.json")));
}

#[test]
fn downloads_dirty_atomic_bool_flushes_and_resets_in_save_downloads() {
    let dir = std::env::temp_dir().join(format!("aether-dl-flush-{}", Uuid::new_v4()));
    let mut store = StorageManager::new(dir.clone());

    let mk = |received: u64| DownloadItem {
        id: "dl-1".into(),
        filename: "file.bin".into(),
        url: "https://example.com/file.bin".into(),
        save_path: "file.bin".into(),
        mime_type: "application/octet-stream".into(),
        total_bytes: 1000,
        received_bytes: received,
        speed_bytes_per_sec: 10,
        state: "progressing".into(),
        started_at: 1,
        completed_at: None,
        sha256: None,
        is_dangerous: false,
        danger_reason: None,
    };

    store.upsert_download(mk(10));
    assert!(!store.downloads_dirty.load(Ordering::Acquire));
    store.upsert_download(mk(250));
    assert!(store.downloads_dirty.load(Ordering::Acquire));

    store.flush();
    assert!(!store.downloads_dirty.load(Ordering::Acquire));

    store.upsert_download(mk(500));
    assert!(store.downloads_dirty.load(Ordering::Acquire));
    store.save_downloads(vec![mk(750)]).unwrap();
    assert!(!store.downloads_dirty.load(Ordering::Acquire));
    store.flush();

    let reloaded = StorageManager::new(dir.clone());
    assert_eq!(reloaded.list_downloads()[0].received_bytes, 750);
    drop(reloaded);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn write_bytes_atomic_writes_overwrites_and_handles_relative_paths() {
    let dir = std::env::temp_dir().join(format!("aether-atomic-write-{}", Uuid::new_v4()));
    let target = dir.join("nested").join("vault.json");
    write_bytes_atomic(&target, b"first-payload").unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"first-payload");

    write_bytes_atomic(&target, b"second-payload").unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"second-payload");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn profile_lock_prevents_concurrent_try_new_and_releases_on_drop() {
    let dir = std::env::temp_dir().join(format!("aether-prof-lock-{}", Uuid::new_v4()));
    let first = StorageManager::try_new(dir.clone()).expect("first lock should succeed");
    assert!(first.is_profile_locked());
    assert!(dir.join(PROFILE_LOCK_FILENAME).is_file());

    let second_err = match StorageManager::try_new(dir.clone()) {
        Ok(_) => panic!("second try_new must fail while first holds profile.lock"),
        Err(e) => e,
    };
    assert_eq!(second_err.kind(), std::io::ErrorKind::WouldBlock);

    // Backward-compatible `new` still returns without panicking, reporting lock not held.
    let compat = StorageManager::new(dir.clone());
    assert!(!compat.is_profile_locked());
    drop(compat);

    drop(first);
    let reacquired = StorageManager::try_new(dir.clone())
        .expect("lock should be released once first StorageManager drops");
    assert!(reacquired.is_profile_locked());
    drop(reacquired);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn onboarding_completed_defaults_false_on_fresh_and_true_on_upgrade_settings() {
    let fresh_dir = std::env::temp_dir().join(format!("aether-onboard-fresh-{}", Uuid::new_v4()));
    let fresh = StorageManager::new(fresh_dir.clone());
    assert!(!fresh.settings_ref().onboarding_completed);
    drop(fresh);

    let upgrade_dir =
        std::env::temp_dir().join(format!("aether-onboard-upgrade-{}", Uuid::new_v4()));
    fs::create_dir_all(&upgrade_dir).unwrap();
    fs::write(upgrade_dir.join("settings.json"), r#"{"theme":"nord"}"#).unwrap();
    let upgraded = StorageManager::new(upgrade_dir.clone());
    assert!(upgraded.settings_ref().onboarding_completed);
    assert_eq!(upgraded.settings_ref().theme, "nord");
    drop(upgraded);

    let explicit_dir =
        std::env::temp_dir().join(format!("aether-onboard-explicit-{}", Uuid::new_v4()));
    fs::create_dir_all(&explicit_dir).unwrap();
    fs::write(
        explicit_dir.join("settings.json"),
        r#"{"theme":"dark","onboardingCompleted":false}"#,
    )
    .unwrap();
    let explicit = StorageManager::new(explicit_dir.clone());
    assert!(!explicit.settings_ref().onboarding_completed);
    drop(explicit);

    let _ = fs::remove_dir_all(&fresh_dir);
    let _ = fs::remove_dir_all(&upgrade_dir);
    let _ = fs::remove_dir_all(&explicit_dir);
}

#[test]
fn startup_acl_hardens_data_dir_and_sensitive_files_without_touching_webview_profile() {
    let dir = std::env::temp_dir().join(format!("aether-startup-acl-{}", Uuid::new_v4()));
    let wv_dir = dir
        .join("WebView2Profile")
        .join("EBWebView")
        .join("Default");
    fs::create_dir_all(&wv_dir).unwrap();
    let wv_blob = wv_dir.join("Cache_Data.bin");
    fs::write(&wv_blob, b"chromium-cache-data").unwrap();
    let settings_path = dir.join("settings.json");
    fs::write(
        &settings_path,
        r#"{"theme":"dark","onboardingCompleted":true}"#,
    )
    .unwrap();
    let vault_path = dir.join("vault.enc.json");
    fs::write(&vault_path, b"{}").unwrap();

    let store = StorageManager::try_new(dir.clone()).expect("try_new must succeed");
    assert!(is_path_user_only_acl_hardened(&dir));
    assert!(is_path_user_only_acl_hardened(&settings_path));
    assert!(is_path_user_only_acl_hardened(&vault_path));
    assert!(
        !is_path_user_only_acl_hardened(&wv_dir),
        "WebView2Profile subdirectory must not be recursively hardened on startup"
    );
    assert!(
        !is_path_user_only_acl_hardened(&wv_blob),
        "WebView2Profile files must not be recursively hardened on startup"
    );
    drop(store);

    assert!(!harden_path_user_only_acl_if_needed(&dir).unwrap());
    assert!(!harden_path_user_only_acl_if_needed(&settings_path).unwrap());

    let _ = fs::remove_dir_all(&dir);
}
