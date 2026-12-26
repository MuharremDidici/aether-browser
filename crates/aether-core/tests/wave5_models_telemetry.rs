use std::fs;
use uuid::Uuid;

use aether_core::models::{
    BrowserProfile, BrowserSettings, EcoMode, ExtensionPermission, ExtensionsManifest,
    GpuTelemetry, InstalledExtension, ProfilesManifest, SystemMetrics, Tab, TunnelConfig,
};
use aether_core::storage::{
    load_extensions_manifest, load_profiles_manifest, save_extensions_manifest,
    save_profiles_manifest, StorageManager,
};
use aether_core::telemetry::TelemetryCollector;

#[test]
fn system_metrics_and_gpu_telemetry_deserialize_legacy_and_roundtrip_new_fields() {
    let legacy = r#"{
        "timestamp": 100,
        "totalCpuPercent": 4.5,
        "totalMemoryMB": 512,
        "gpuMemoryMB": 64,
        "gpuCpuPercent": 1.2,
        "activeTabCount": 2,
        "hibernatedTabCount": 1,
        "estimatedMemorySavedMB": 90,
        "estimatedCpuSavedPercent": 2.0,
        "ecoMode": "eco",
        "processes": []
    }"#;
    let parsed: SystemMetrics = serde_json::from_str(legacy).unwrap();
    assert_eq!(parsed.gpu_vram_mb, 0.0);
    assert_eq!(parsed.gpu_usage_pct, 0.0);
    assert_eq!(parsed.gpu_adapter_name, None);
    assert_eq!(
        parsed.gpu_telemetry(),
        GpuTelemetry {
            gpu_memory_mb: 64.0,
            gpu_usage_pct: 0.0,
            gpu_adapter_name: None,
        }
    );

    let full = SystemMetrics {
        timestamp: 200,
        total_cpu_percent: 12.0,
        total_memory_mb: 1024,
        gpu_memory_mb: 128,
        gpu_cpu_percent: 3.4,
        gpu_vram_mb: 128.5,
        gpu_usage_pct: 17.5,
        gpu_adapter_name: Some("NVIDIA GeForce RTX".into()),
        active_tab_count: 3,
        hibernated_tab_count: 2,
        estimated_memory_saved_mb: 120,
        estimated_cpu_saved_percent: 4.5,
        eco_mode: EcoMode::Balanced,
        processes: Vec::new(),
    };
    let json = serde_json::to_string(&full).unwrap();
    let val: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(val["gpuVramMB"], 128.5);
    assert_eq!(val["gpuUsagePct"], 17.5);
    assert_eq!(val["gpuAdapterName"], "NVIDIA GeForce RTX");
    assert_eq!(val["gpuMemoryMB"], 128);

    let gpu_roundtrip: GpuTelemetry =
        serde_json::from_str(&serde_json::to_string(&full.gpu_telemetry()).unwrap()).unwrap();
    assert_eq!(
        gpu_roundtrip,
        GpuTelemetry {
            gpu_memory_mb: 128.5,
            gpu_usage_pct: 17.5,
            gpu_adapter_name: Some("NVIDIA GeForce RTX".into()),
        }
    );

    let clean_json = r#"{
        "timestamp": 200,
        "totalCpuPercent": 12.0,
        "totalMemoryMB": 1024,
        "gpuMemoryMB": 128,
        "gpuCpuPercent": 3.4,
        "gpuVramMB": 128.5,
        "gpuUsagePct": 17.5,
        "gpuAdapterName": "NVIDIA GeForce RTX",
        "activeTabCount": 3,
        "hibernatedTabCount": 2,
        "estimatedMemorySavedMB": 120,
        "estimatedCpuSavedPercent": 4.5,
        "ecoMode": "balanced",
        "processes": []
    }"#;
    let roundtrip: SystemMetrics = serde_json::from_str(clean_json).unwrap();
    assert_eq!(roundtrip.gpu_vram_mb, 128.5);
    assert_eq!(roundtrip.gpu_usage_pct, 17.5);
    assert_eq!(
        roundtrip.gpu_adapter_name.as_deref(),
        Some("NVIDIA GeForce RTX")
    );
    assert_eq!(
        roundtrip.gpu_telemetry(),
        GpuTelemetry {
            gpu_memory_mb: 128.5,
            gpu_usage_pct: 17.5,
            gpu_adapter_name: Some("NVIDIA GeForce RTX".into()),
        }
    );

    let mut collector = TelemetryCollector::new();
    let collected = collector.collect(EcoMode::Eco, 1, 0, 0, 0.0);
    assert!(collected.gpu_vram_mb.is_finite() && collected.gpu_vram_mb >= 0.0);
    assert!(collected.gpu_usage_pct.is_finite() && collected.gpu_usage_pct >= 0.0);
}

#[test]
fn profiles_manifest_persistence_and_helpers_work_atomically() {
    let dir = std::env::temp_dir().join(format!("aether-profiles-test-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();

    // Missing profiles.json returns valid default manifest
    let initial = load_profiles_manifest(&dir);
    assert_eq!(initial.active_profile_id, "default");
    assert_eq!(initial.profiles.len(), 1);

    let mut manifest = initial;
    manifest.upsert_profile(BrowserProfile {
        id: "work".into(),
        name: "Work".into(),
        avatar_color: "#10b981".into(),
        avatar_emoji: "💼".into(),
        created_at: 1000,
        last_used_at: 2000,
    });
    assert!(manifest.set_active_profile("work"));
    assert!(!manifest.set_active_profile("nonexistent"));
    assert_eq!(manifest.active_profile().unwrap().name, "Work");

    save_profiles_manifest(&dir, &manifest).unwrap();
    let reloaded = load_profiles_manifest(&dir);
    assert_eq!(reloaded, manifest);

    let mut store = StorageManager::new(dir.clone());
    assert_eq!(store.profiles(), manifest);
    let mut updated = store.profiles();
    assert!(updated.remove_profile("work"));
    assert!(!updated.remove_profile("default")); // cannot remove last profile
    assert_eq!(updated.active_profile_id, "default");
    store.save_profiles(updated.clone()).unwrap();
    drop(store);

    let store2 = StorageManager::new(dir.clone());
    assert_eq!(store2.profiles(), updated);
    drop(store2);

    // Partial legacy JSON deserializes cleanly with serde(default)
    let partial: ProfilesManifest = serde_json::from_str(r#"{"profiles":[{"id":"p1"}]}"#).unwrap();
    assert_eq!(partial.active_profile_id, "default");
    assert_eq!(partial.profiles[0].name, "Default");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn extensions_manifest_and_permissions_roundtrip_and_persist() {
    let dir = std::env::temp_dir().join(format!("aether-ext-test-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();

    let empty = load_extensions_manifest(&dir);
    assert!(empty.extensions.is_empty());

    let mut manifest = ExtensionsManifest::default();
    manifest.upsert(InstalledExtension {
        id: "ext-dark-reader".into(),
        name: "Dark Reader".into(),
        version: "4.9.0".into(),
        description: "Dark mode for websites".into(),
        enabled: true,
        manifest_version: 3,
        permissions: vec![
            ExtensionPermission::Tabs,
            ExtensionPermission::Storage,
            ExtensionPermission::AllUrls,
            ExtensionPermission::Custom("https://*.example.com/*".into()),
        ],
        install_path: "extensions/ext-dark-reader".into(),
        installed_at: 1_700_000_000,
        icon_url: Some("aether-ext://ext-dark-reader/icon.png".into()),
        ..Default::default()
    });
    assert!(manifest.set_enabled("ext-dark-reader", false));
    assert!(!manifest.set_enabled("missing", true));

    save_extensions_manifest(&dir, &manifest).unwrap();
    let loaded = load_extensions_manifest(&dir);
    assert_eq!(loaded, manifest);
    assert_eq!(
        loaded.get("ext-dark-reader").unwrap().permissions[2].as_str(),
        "<all_urls>"
    );

    let mut store = StorageManager::new(dir.clone());
    assert_eq!(store.extensions(), manifest);
    let mut next = store.extensions();
    assert!(next.remove("ext-dark-reader"));
    store.save_extensions(next.clone()).unwrap();
    drop(store);

    let store2 = StorageManager::new(dir.clone());
    assert!(store2.extensions().extensions.is_empty());
    drop(store2);

    // Partial extension JSON defaults enabled=true, manifestVersion=3
    let partial: InstalledExtension =
        serde_json::from_str(r#"{"id":"minimal","name":"Minimal"}"#).unwrap();
    assert!(partial.enabled);
    assert_eq!(partial.manifest_version, 3);
    assert!(partial.icon_url.is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wave5_settings_tunnel_and_tab_fields_preserve_backward_compat() {
    let legacy_settings: BrowserSettings = serde_json::from_str(r#"{"theme":"nord"}"#).unwrap();
    assert!(legacy_settings.mica_backdrop);
    assert!(legacy_settings.extensions_enabled);

    let mica_off_settings: BrowserSettings =
        serde_json::from_str(r#"{"micaBackdrop":false}"#).unwrap();
    assert!(!mica_off_settings.mica_backdrop);

    // Users who previously saved `"shellEngine": "native-d2d"` in settings.json must
    // still deserialize cleanly into the unified single-shell BrowserSettings without error.
    let wave5_settings: BrowserSettings = serde_json::from_str(
        r#"{
            "micaBackdrop": true,
            "shellEngine": "native-d2d",
            "extensionsEnabled": false
        }"#,
    )
    .unwrap();
    assert!(wave5_settings.mica_backdrop);
    assert!(!wave5_settings.extensions_enabled);
    let serialized = serde_json::to_string(&wave5_settings).unwrap();
    assert!(!serialized.contains("shellEngine"));

    let legacy_tunnel: TunnelConfig = serde_json::from_str(r#"{"mode":"tor"}"#).unwrap();
    assert!(legacy_tunnel.tor_bridges.is_empty());
    assert!(legacy_tunnel.tor_ephemeral_private);

    let sanitized_tunnel = serde_json::from_str::<TunnelConfig>(
        r#"{
            "mode": "tor",
            "torBridges": ["  obfs4 1.2.3.4:443 ABCD  ", "", "bad\nline", "meek_lite 0.0.2.0:2"],
            "torEphemeralPrivate": true
        }"#,
    )
    .unwrap()
    .sanitized();
    assert_eq!(
        sanitized_tunnel.tor_bridges,
        vec![
            "obfs4 1.2.3.4:443 ABCD".to_string(),
            "meek_lite 0.0.2.0:2".to_string()
        ]
    );
    assert!(sanitized_tunnel.tor_ephemeral_private);

    let legacy_tab: Tab = serde_json::from_str(
        r#"{
            "id": "t1",
            "url": "https://example.com",
            "title": "Ex",
            "favicon": "",
            "isLoading": false,
            "canGoBack": false,
            "canGoForward": false,
            "isPinned": false,
            "isMuted": false,
            "isAudible": false,
            "isHibernated": false,
            "groupId": null,
            "workspaceId": "ws-default",
            "memoryKB": 1024,
            "cpuPercent": 0.0,
            "lastActiveAt": 1000,
            "isPrivate": false,
            "zoomFactor": 1.0
        }"#,
    )
    .unwrap();
    assert_eq!(legacy_tab.thumbnail_url, None);

    let mut thumb_tab = legacy_tab;
    thumb_tab.thumbnail_url = Some("data:image/png;base64,AAAA".into());
    let thumb_json = serde_json::to_string(&thumb_tab).unwrap();
    assert!(thumb_json.contains("\"thumbnailUrl\":\"data:image/png;base64,AAAA\""));
}
