use super::boot::{
    build_chrome_boot_script, resolve_boot_accent_hex, resolve_boot_accent_hex_for_polarity,
};
use super::{chrome_profile_dir, resolve_initial_window_theme, should_dispatch_chrome_ipc};
use crate::browser::DetachedLiveTab;
use aether_core::models::{
    default_workspaces, BrowserSettings, ChromeLayoutInsets, Tab, Workspace,
};

#[test]
fn initial_window_theme_prefers_detached_workspace_override_then_global() {
    let settings = BrowserSettings {
        theme: "dark".into(),
        theme_schedule_enabled: false,
        ..Default::default()
    };

    assert_eq!(resolve_initial_window_theme(&settings, None), "dark");

    let base_ws = default_workspaces().into_iter().next().unwrap();
    let ws = Workspace {
        id: "ws-work".into(),
        theme_override: Some("paper".into()),
        ..base_ws
    };
    let live = DetachedLiveTab {
        tab: Tab {
            id: "t1".into(),
            url: "https://example.com".into(),
            title: "Example".into(),
            favicon: String::new(),
            is_loading: false,
            can_go_back: false,
            can_go_forward: false,
            is_pinned: false,
            is_muted: false,
            is_audible: false,
            is_hibernated: false,
            is_suspended: false,
            group_id: None,
            workspace_id: "ws-work".into(),
            memory_kb: 0,
            cpu_percent: 0.0,
            last_active_at: 0,
            is_private: false,
            zoom_factor: 1.0,
            scroll_y: None,
            blocked_count: Some(0),
            parent_tab_id: None,
            island_id: None,
            media_paused: false,
            is_pip: false,
            thumbnail_url: None,
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: 0,
        },
        webview: None,
        certificate: None,
        media_state: None,
        has_password_form: false,
        proxy_port: 0,
        workspaces: vec![ws],
        insets: ChromeLayoutInsets::default(),
    };
    assert_eq!(
        resolve_initial_window_theme(&settings, Some(&live)),
        "paper"
    );

    let mut private_live = live;
    private_live.tab.is_private = true;
    assert_eq!(
        resolve_initial_window_theme(&settings, Some(&private_live)),
        "dark"
    );
}

#[test]
fn chrome_profile_dir_is_isolated_from_personal_and_workspace_profiles() {
    let root = std::path::PathBuf::from("aether-test-data");
    let chrome = chrome_profile_dir(&root);
    let personal = crate::browser::partition_profile_dir(&root, "persist:personal");
    let ws_default = crate::browser::partition_profile_dir(&root, "persist:ws-default");
    let ws_work = crate::browser::partition_profile_dir(&root, "persist:ws-work");

    assert_ne!(chrome, personal);
    assert_ne!(chrome, ws_default);
    assert_ne!(chrome, ws_work);
    assert_eq!(chrome, root.join("Profiles").join("persist_chrome"));
}

#[test]
fn chrome_ipc_uri_guard_allows_chrome_and_drops_untrusted_uris() {
    assert!(should_dispatch_chrome_ipc(
        "aether-chrome://localhost/index.html"
    ));
    assert!(should_dispatch_chrome_ipc(
        "https://aether-chrome.localhost/index.html"
    ));
    // SEC-19: legacy unintercepted schemes and plaintext HTTP are rejected.
    assert!(!should_dispatch_chrome_ipc(
        "http://aether-chrome.localhost/settings"
    ));
    assert!(!should_dispatch_chrome_ipc("aether://localhost/index.html"));
    assert!(!should_dispatch_chrome_ipc(
        "https://aether.localhost/index.html"
    ));

    assert!(!should_dispatch_chrome_ipc("https://evil.com/"));
    assert!(!should_dispatch_chrome_ipc(
        "https://aether-chrome.localhost.evil.com/index.html"
    ));
    assert!(!should_dispatch_chrome_ipc("http://localhost/index.html"));
    assert!(!should_dispatch_chrome_ipc("file:///C:/Windows/win.ini"));
    assert!(!should_dispatch_chrome_ipc("javascript:alert(1)"));
    assert!(!should_dispatch_chrome_ipc("about:blank"));
    assert!(!should_dispatch_chrome_ipc(""));
}

#[test]
fn chrome_boot_script_sets_theme_mica_modifiers_and_boot_payload() {
    let mut settings = BrowserSettings {
        theme: "nord".into(),
        accent_id: "emerald".into(),
        chrome_style: "spatial".into(),
        tab_layout: "horizontal".into(),
        high_contrast: true,
        ..Default::default()
    };
    settings.eco.mode = aether_core::models::EcoMode::UltraEco;

    let script = build_chrome_boot_script("nord", &settings, true, false);
    assert!(script.contains("window.__AETHER_BOOT__="));
    assert!(script.contains("\"theme\":\"nord\""));
    assert!(script.contains("\"accentColor\":\"#10b981\""));
    assert!(script.contains("\"micaBackdrop\":true"));
    assert!(script.contains("\"highContrast\":true"));
    assert!(script.contains("\"isPrivate\":false"));
    assert!(script.contains("\"ecoMode\":\"ultra-eco\""));
    assert!(script.contains("\"mode\":\"ultra-eco\""));
    assert!(script.contains("\"accentId\":\"emerald\""));
    assert!(script.contains("\"customAccentHex\":\"\""));
    assert!(script.contains("\"studioPalette\":{"));
    assert!(script.contains("\"language\":"));
    // Normalized when tabLayout is horizontal + chromeStyle is spatial
    assert!(script.contains("\"chromeStyle\":\"island\""));
    assert!(script.contains("setAttribute('data-theme',b.theme)"));
    assert!(script.contains("classList.add('aether-mica')"));
    assert!(script.contains("classList.add('high-contrast')"));
    assert!(script.contains("eco-reduced-motion"));

    // Private mode sets Graphite-Plum accent and aether-private-mode class
    let private_script =
        build_chrome_boot_script("light", &BrowserSettings::default(), false, true);
    assert!(private_script.contains("\"isPrivate\":true"));
    assert!(private_script.contains("\"accentColor\":\"#a78bfa\""));
    assert!(private_script.contains("aether-private-mode"));
}

#[test]
fn resolve_boot_accent_hex_defaults_to_cobalt_per_polarity_and_keeps_indigo_explicit() {
    assert_eq!(resolve_boot_accent_hex("cobalt", ""), "#5b8def");
    assert_eq!(resolve_boot_accent_hex("COBALT", ""), "#5b8def");
    assert_eq!(resolve_boot_accent_hex("", ""), "#5b8def");
    assert_eq!(resolve_boot_accent_hex("unknown", ""), "#5b8def");
    assert_eq!(resolve_boot_accent_hex("indigo", ""), "#818cf8");
    assert_eq!(resolve_boot_accent_hex("custom", "#AABBCC"), "#aabbcc");

    let expected_presets = [
        ("cobalt", "#5b8def", "#2563eb"),
        ("indigo", "#818cf8", "#4338ca"),
        ("emerald", "#10b981", "#047857"),
        ("cyan", "#06b6d4", "#0e7490"),
        ("violet", "#a78bfa", "#6d28d9"),
        ("rose", "#f43f5e", "#be123c"),
        ("amber", "#f59e0b", "#b45309"),
        ("sky", "#0ea5e9", "#0369a1"),
        ("teal", "#14b8a6", "#0f766e"),
    ];
    for (id, dark_hex, light_hex) in expected_presets {
        assert_eq!(
            resolve_boot_accent_hex_for_polarity(id, "", true),
            dark_hex,
            "dark mismatch for {id}"
        );
        assert_eq!(
            resolve_boot_accent_hex_for_polarity(id, "", false),
            light_hex,
            "light mismatch for {id}"
        );
    }

    let dark_settings = BrowserSettings {
        theme: "dark".into(),
        accent_id: "cobalt".into(),
        ..Default::default()
    };
    let dark_script = build_chrome_boot_script("dark", &dark_settings, false, false);
    assert!(dark_script.contains("\"accentColor\":\"#5b8def\""));

    let light_settings = BrowserSettings {
        theme: "light".into(),
        accent_id: "cobalt".into(),
        ..Default::default()
    };
    let light_script = build_chrome_boot_script("light", &light_settings, false, false);
    assert!(light_script.contains("\"accentColor\":\"#2563eb\""));
}
