use super::helpers::{
    acquire_shared_private_profile_in, active_http_proxy_url_for, load_shield_engine_from_disk,
    mount_partition_in, release_shared_private_profile_in, try_load_fresh_shield_snapshot,
    unmount_partition_in,
};
use super::{
    build_launch_profile_args, default_chrome_custom_schemes, sanitize_profile_id, AppRuntime,
    SharedShield,
};
use crate::browser::SHIELD_SNAPSHOT_FILE;
use crate::events::UserEvent;
use aether_core::models::{InstalledExtension, ShieldConfig};
use aether_core::storage::StorageManager;
use aether_shield::ShieldEngine;
use aether_tunnel::{TunnelManager, TunnelMode, TunnelRuntimeConfig};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Arc;
use uuid::Uuid;

#[test]
fn shield_engine_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<ShieldEngine>();
    assert_send_sync::<SharedShield>();
}

#[test]
fn shared_shield_supports_concurrent_reads_and_lock_alias() {
    let shared = Arc::new(SharedShield::new(ShieldEngine::new_empty(
        ShieldConfig::default(),
    )));
    std::thread::scope(|s| {
        for _ in 0..4 {
            let sh = Arc::clone(&shared);
            s.spawn(move || {
                let guard = sh.read().expect("read lock succeeds");
                assert!(guard.config().enabled);
            });
        }
    });
    let write_guard = shared
        .lock()
        .expect("legacy lock alias returns write guard");
    write_guard.record_https_upgrade();
    assert_eq!(write_guard.stats().https_upgrades, 1);
}

#[test]
fn async_shield_loader_builds_and_reuses_disk_snapshot() {
    let dir = std::env::temp_dir().join(format!("aether-shield-bg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let empty = ShieldEngine::new_empty(ShieldConfig::default());
    assert_eq!(empty.filter_lists_status().0, 0);

    let (compiled, count_first) = load_shield_engine_from_disk(ShieldConfig::default(), &dir);
    assert!(count_first > 0);
    assert_eq!(compiled.filter_lists_status().0, count_first);
    assert!(dir.join(SHIELD_SNAPSHOT_FILE).exists());

    let (from_snap, count_second) = load_shield_engine_from_disk(ShieldConfig::default(), &dir);
    assert_eq!(count_second, count_first);
    assert_eq!(from_snap.filter_lists_status().0, count_first);

    let (sync_snap, sync_count) = try_load_fresh_shield_snapshot(ShieldConfig::default(), &dir)
        .expect("fresh snapshot should load synchronously");
    assert_eq!(sync_count, count_first);
    assert_eq!(sync_snap.filter_lists_status().0, count_first);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn private_profile_dir_is_refcounted_and_cleaned_up_on_last_release() {
    let slot = std::sync::Mutex::new(None);
    let p1 = acquire_shared_private_profile_in(&slot);
    let p2 = acquire_shared_private_profile_in(&slot);
    assert_eq!(p1, p2);
    assert!(p1.exists());

    release_shared_private_profile_in(&slot, &p1, true);
    assert!(p1.exists(), "must stay alive while ref_count == 1");

    release_shared_private_profile_in(&slot, &p2, true);
    assert!(!p1.exists(), "must be deleted once ref_count reaches 0");
}

#[test]
fn active_http_proxy_url_embeds_per_session_basic_auth_credentials() {
    let dir = std::env::temp_dir().join(format!("aether-rt-proxy-{}", Uuid::new_v4()));
    let mgr = Arc::new(
        TunnelManager::start(
            &dir,
            TunnelMode::Doh,
            TunnelRuntimeConfig::default(),
            "cloudflare",
            "",
            Arc::new(|_| {}),
        )
        .unwrap(),
    );
    let port = AtomicU16::new(mgr.proxy_port());
    let tunnel = Some(Arc::clone(&mgr));
    let url = active_http_proxy_url_for(&tunnel, &port, "secret-uuid-pw")
        .expect("active proxy URL should be returned when mode != Off");
    assert_eq!(
        url,
        format!(
            "http://aether:secret-uuid-pw@127.0.0.1:{}",
            mgr.proxy_port()
        )
    );
    mgr.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn storage_manager_detects_profile_lock_conflict() {
    let dir = std::env::temp_dir().join(format!("aether-rt-lock-{}", Uuid::new_v4()));
    let first = StorageManager::try_new(dir.clone()).expect("first lock succeeds");
    assert!(first.is_profile_locked());

    let second = StorageManager::new(dir.clone());
    assert!(!second.is_profile_locked());

    drop(second);
    drop(first);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mounted_partitions_refcount_protects_sibling_windows() {
    let mut map = HashMap::new();
    mount_partition_in(&mut map, "persist:work");
    mount_partition_in(&mut map, "persist:work");
    assert_eq!(map.get("persist:work").copied(), Some(2));

    unmount_partition_in(&mut map, "persist:work");
    assert_eq!(map.get("persist:work").copied(), Some(1));

    unmount_partition_in(&mut map, "persist:work");
    assert!(!map.contains_key("persist:work"));
}

fn make_test_event_loop() -> tao::event_loop::EventLoop<UserEvent> {
    let mut builder = tao::event_loop::EventLoopBuilder::<UserEvent>::with_user_event();
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::EventLoopBuilderExtWindows;
        builder.with_any_thread(true);
    }
    builder.build()
}

#[test]
fn lazy_off_tunnel_uses_zero_threads_and_enables_quic() {
    let dir = std::env::temp_dir().join(format!("aether-rt-lazy-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let event_loop = make_test_event_loop();
    let proxy = event_loop.create_proxy();

    let runtime = AppRuntime::initialize(dir.clone(), proxy, false);
    assert!(runtime.profile_locked);
    assert_eq!(runtime.profile_id, "default");
    assert_eq!(runtime.effective_proxy_port.load(Ordering::Acquire), 0);
    assert!(
        !runtime.tab_args.contains("--proxy-server"),
        "lazy Off mode must not inject --proxy-server"
    );
    assert!(
        !runtime.tab_args.contains("--disable-quic"),
        "lazy Off mode must not disable HTTP/3 QUIC"
    );
    let tunnel = runtime.tunnel.as_ref().expect("tunnel manager created");
    assert!(
        !tunnel.is_runtime_active(),
        "lazy Off mode must spawn 0 Tokio/Tor/proxy threads until activated"
    );
    assert_eq!(tunnel.proxy_port(), 0);
    assert_eq!(tunnel.status().mode, TunnelMode::Off);

    // SharedTabEnvManager initializes lazily on demand
    assert!(!runtime.has_tab_env_manager());
    let env_mgr = runtime.get_or_init_tab_env_manager(0, None);
    assert!(runtime.has_tab_env_manager());
    let env_mgr2 = runtime.get_or_init_tab_env_manager(0, None);
    assert!(Arc::ptr_eq(&env_mgr, &env_mgr2));

    tunnel.shutdown();
    drop(runtime);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn profiles_and_extensions_crud_and_launch_args_work() {
    let dir = std::env::temp_dir().join(format!("aether-rt-prof-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let event_loop = make_test_event_loop();
    let proxy = event_loop.create_proxy();

    let runtime = AppRuntime::initialize(dir.clone(), proxy, false);
    let initial = runtime.get_profiles();
    assert_eq!(initial.active_profile_id, "default");
    assert_eq!(initial.profiles.len(), 1);

    let work = runtime
        .create_profile("Work Profile", Some("#10b981"), Some("💼"))
        .unwrap();
    assert_eq!(work.id, "work-profile");
    let updated = runtime
        .update_profile(&work.id, Some("Work 2"), None, Some("🚀"))
        .unwrap();
    assert_eq!(updated.name, "Work 2");
    assert_eq!(updated.avatar_emoji, "🚀");

    assert!(runtime.delete_profile("default").is_err());
    let after_del = runtime.delete_profile(&work.id).unwrap();
    assert_eq!(after_del.profiles.len(), 1);

    // Extensions CRUD
    let ext = InstalledExtension {
        id: "ext-1".into(),
        name: "Sample Ext".into(),
        version: "1.0.0".into(),
        ..Default::default()
    };
    let m1 = runtime.upsert_extension(ext).unwrap();
    assert_eq!(m1.extensions.len(), 1);
    let m2 = runtime.set_extension_enabled("ext-1", false).unwrap();
    assert!(!m2.get("ext-1").unwrap().enabled);
    let m3 = runtime.remove_extension("ext-1").unwrap();
    assert!(m3.extensions.is_empty());

    // Sanitization & launch args
    assert_eq!(sanitize_profile_id("../bad!id "), "badid");
    assert_eq!(sanitize_profile_id("!!!"), "default");
    let args = build_launch_profile_args(&dir, Path::new("C:\\Other"), "work-1");
    assert_eq!(args[0], "--profile=work-1");
    assert!(args[1].starts_with("--user-data-dir="));

    if let Some(ref t) = runtime.tunnel {
        t.shutdown();
    }
    drop(runtime);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn app_runtime_registers_aether_chrome_scheme_config_strictly() {
    let schemes = default_chrome_custom_schemes();
    assert_eq!(schemes.len(), 1);
    assert_eq!(schemes[0].scheme_name, "aether-chrome");
    assert!(schemes[0].treat_as_secure);
    assert!(schemes[0].has_authority_component);
    assert!(schemes[0].allowed_origins.is_empty());

    let dir = std::env::temp_dir().join(format!("aether-rt-scheme-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let event_loop = make_test_event_loop();
    let runtime = AppRuntime::initialize(dir.clone(), event_loop.create_proxy(), false);
    let snap = runtime.tab_env_config_snapshot();
    assert_eq!(snap.custom_schemes, schemes);
    if let Some(ref t) = runtime.tunnel {
        t.shutdown();
    }
    drop(runtime);
    let _ = std::fs::remove_dir_all(&dir);
}
