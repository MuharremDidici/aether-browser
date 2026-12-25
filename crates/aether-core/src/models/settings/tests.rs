use super::{
    detect_os_language, effective_global_theme, is_rtl_locale,
    map_win32_lang_id_to_supported_locale, normalize_locale, parse_time_minutes,
    resolve_scheduled_theme_at, AiPosture, BrowserSettings, FeatureCapabilities, PersonaPreset,
    SiteBoostConfig, StudioPaletteConfig, SUPPORTED_LOCALES,
};
use crate::models::EcoMode;

#[test]
fn site_boost_config_supports_both_custom_css_and_css_without_duplicate_error() {
    let dual_json = r#"{
        "host": "https://news.ycombinator.com",
        "enabled": true,
        "forceDark": true,
        "fontScale": 110,
        "sepiaTint": true,
        "grayscale": true,
        "hideImages": true,
        "readerTint": "sepia",
        "customCss": "body { font-family: serif; }",
        "css": "html { filter: invert(0.92); }"
    }"#;
    let mut cfg: SiteBoostConfig = serde_json::from_str(dual_json).unwrap();
    cfg.normalize_legacy_css(true);
    assert!(cfg.force_dark);
    assert!(cfg.sepia_tint);
    assert!(cfg.grayscale);
    assert!(cfg.hide_images);
    assert_eq!(cfg.custom_css, "body { font-family: serif; }");
    assert_eq!(cfg.css.as_deref(), Some("html { filter: invert(0.92); }"));

    let legacy_json = r#"{"css": "body { color: teal; }"}"#;
    let mut legacy: SiteBoostConfig = serde_json::from_str(legacy_json).unwrap();
    legacy.normalize_legacy_css(false);
    assert_eq!(legacy.custom_css, "body { color: teal; }");
    assert_eq!(legacy.font_scale, 100.0);
    assert_eq!(SiteBoostConfig::default().font_scale, 100.0);

    let migrated_scale: SiteBoostConfig = serde_json::from_str(r#"{"fontScale": 1.15}"#).unwrap();
    assert_eq!(migrated_scale.font_scale, 115.0);

    let migrated_one: SiteBoostConfig = serde_json::from_str(r#"{"fontScale": 1.0}"#).unwrap();
    assert_eq!(migrated_one.font_scale, 100.0);

    let kept_pct: SiteBoostConfig = serde_json::from_str(r#"{"fontScale": 125}"#).unwrap();
    assert_eq!(kept_pct.font_scale, 125.0);
}

#[test]
fn browser_settings_partial_and_legacy_json_preserves_existing_and_defaults() {
    let partial_json = r##"{
        "theme": "nord",
        "accentId": "emerald",
        "customAccentHex": "#10b981",
        "compactMode": true,
        "eco": { "mode": "ultra-eco" },
        "shield": { "enabled": false }
    }"##;
    let parsed: BrowserSettings = serde_json::from_str(partial_json).unwrap();
    assert_eq!(parsed.theme, "nord");
    assert_eq!(parsed.accent_id, "emerald");
    assert_eq!(parsed.custom_accent_hex, "#10b981");
    assert!(parsed.compact_mode);
    assert_eq!(parsed.tab_layout, "horizontal");
    assert_eq!(parsed.chrome_style, "island");
    assert!(parsed.framed_canvas);
    assert_eq!(parsed.default_search_engine_id, "duckduckgo");
    assert!(parsed.restore_session_on_startup);
    assert_eq!(parsed.eco.mode, EcoMode::UltraEco);
    assert!(!parsed.shield.enabled);
    assert!(parsed.shield.block_ads);
    assert_eq!(parsed.vault_auto_lock_minutes, 15);
    assert!(parsed.shortcut_overrides.is_empty());
    assert_eq!(parsed.tunnel.mode, "off");
    assert!(!parsed.tunnel.auto_connect_on_start);
    assert!(parsed.tunnel.dpi_split_sni);
    assert_eq!(parsed.tunnel.dpi_chunk_size, 2);
    assert!(parsed.tunnel.block_lan_in_tor);

    let minimal: BrowserSettings = serde_json::from_str(r#"{"showBookmarksBar": true}"#).unwrap();
    assert!(minimal.show_bookmarks_bar);
    assert_eq!(minimal.chrome_style, "island");
    assert!(minimal.framed_canvas);
    assert_eq!(minimal.theme, "dark");
    assert_eq!(minimal.accent_id, "cobalt");
    assert_eq!(minimal.custom_accent_hex, "");
    assert!(!minimal.high_contrast);
    assert!(!minimal.theme_schedule_enabled);
    assert_eq!(minimal.theme_schedule_light_start, "07:00");
    assert_eq!(minimal.theme_schedule_dark_start, "20:00");
    assert_eq!(minimal.theme_schedule_light_theme, "light");
    assert_eq!(minimal.theme_schedule_dark_theme, "dark");
    assert!(minimal.strict_update_signature);
    assert_eq!(minimal.vault_auto_lock_minutes, 15);
    assert!(minimal.shortcut_overrides.is_empty());

    let scheduled_json = r#"{
        "chromeStyle": "spatial",
        "framedCanvas": false,
        "highContrast": true,
        "themeScheduleEnabled": true,
        "themeScheduleLightStart": "06:30",
        "themeScheduleDarkStart": "21:15",
        "themeScheduleLightTheme": "paper",
        "themeScheduleDarkTheme": "midnight",
        "strictUpdateSignature": false,
        "vaultAutoLockMinutes": 0,
        "shortcutOverrides": { "tab.new": "Ctrl+Shift+N" }
    }"#;
    let scheduled: BrowserSettings = serde_json::from_str(scheduled_json).unwrap();
    assert_eq!(scheduled.chrome_style, "spatial");
    assert!(!scheduled.framed_canvas);
    assert!(scheduled.high_contrast);
    assert!(scheduled.theme_schedule_enabled);
    assert_eq!(scheduled.theme_schedule_light_start, "06:30");
    assert_eq!(scheduled.theme_schedule_dark_start, "21:15");
    assert_eq!(scheduled.theme_schedule_light_theme, "paper");
    assert_eq!(scheduled.theme_schedule_dark_theme, "midnight");
    assert!(!scheduled.strict_update_signature);
    assert_eq!(scheduled.vault_auto_lock_minutes, 0);
    assert_eq!(
        scheduled
            .shortcut_overrides
            .get("tab.new")
            .map(String::as_str),
        Some("Ctrl+Shift+N")
    );
}

#[test]
fn parse_time_minutes_parses_clamps_and_falls_back() {
    assert_eq!(parse_time_minutes("07:00", 999), 420);
    assert_eq!(parse_time_minutes(" 20:15 ", 999), 1215);
    assert_eq!(parse_time_minutes("0:05", 999), 5);
    assert_eq!(parse_time_minutes("25:75", 999), 23 * 60 + 59);
    assert_eq!(parse_time_minutes("24:00", 999), 23 * 60);
    assert_eq!(parse_time_minutes("", 420), 420);
    assert_eq!(parse_time_minutes("invalid", 420), 420);
    assert_eq!(parse_time_minutes("12", 420), 420);
    assert_eq!(parse_time_minutes("-1:30", 420), 420);
    assert_eq!(parse_time_minutes("+1:30", 420), 420);
}

#[test]
fn resolve_scheduled_theme_handles_disabled_normal_boundary_and_overnight() {
    let mut settings = BrowserSettings {
        theme: "nord".into(),
        theme_schedule_enabled: false,
        theme_schedule_light_start: "07:00".into(),
        theme_schedule_dark_start: "20:00".into(),
        theme_schedule_light_theme: "paper".into(),
        theme_schedule_dark_theme: "midnight".into(),
        ..BrowserSettings::default()
    };

    assert_eq!(resolve_scheduled_theme_at(&settings, 12 * 60), "nord");
    assert_eq!(effective_global_theme(&settings), "nord");

    settings.theme_schedule_enabled = true;
    assert_eq!(
        resolve_scheduled_theme_at(&settings, 6 * 60 + 59),
        "midnight"
    );
    assert_eq!(resolve_scheduled_theme_at(&settings, 7 * 60), "paper");
    assert_eq!(resolve_scheduled_theme_at(&settings, 12 * 60), "paper");
    assert_eq!(resolve_scheduled_theme_at(&settings, 19 * 60 + 59), "paper");
    assert_eq!(resolve_scheduled_theme_at(&settings, 20 * 60), "midnight");
    assert_eq!(
        resolve_scheduled_theme_at(&settings, 23 * 60 + 59),
        "midnight"
    );
    assert_eq!(resolve_scheduled_theme_at(&settings, 0), "midnight");

    settings.theme_schedule_light_start = "21:00".into();
    settings.theme_schedule_dark_start = "06:00".into();
    assert_eq!(
        resolve_scheduled_theme_at(&settings, 20 * 60 + 59),
        "midnight"
    );
    assert_eq!(resolve_scheduled_theme_at(&settings, 21 * 60), "paper");
    assert_eq!(resolve_scheduled_theme_at(&settings, 23 * 60 + 59), "paper");
    assert_eq!(resolve_scheduled_theme_at(&settings, 0), "paper");
    assert_eq!(resolve_scheduled_theme_at(&settings, 5 * 60 + 59), "paper");
    assert_eq!(resolve_scheduled_theme_at(&settings, 6 * 60), "midnight");
    assert_eq!(resolve_scheduled_theme_at(&settings, 14 * 60), "midnight");

    settings.theme_schedule_light_start = "08:00".into();
    settings.theme_schedule_dark_start = "08:00".into();
    settings.theme_schedule_light_theme = "  ".into();
    settings.theme_schedule_dark_theme = "".into();
    assert_eq!(resolve_scheduled_theme_at(&settings, 10 * 60), "light");

    settings.theme_schedule_light_start = "07:00".into();
    settings.theme_schedule_dark_start = "20:00".into();
    assert_eq!(resolve_scheduled_theme_at(&settings, 22 * 60), "dark");

    let active = effective_global_theme(&settings);
    assert!(active == "light" || active == "dark");
}

#[test]
fn redacted_for_ipc_strips_ai_key_and_embedded_proxy_credentials() {
    let mut settings = BrowserSettings {
        ai_api_key: "sk-live-secret".into(),
        ..Default::default()
    };
    settings.tunnel.custom_proxy_url = "socks5://alice:supersecret@proxy.example.com:1080".into();

    let safe = settings.redacted_for_ipc();
    assert!(safe.ai_api_key.is_empty());
    assert!(safe.ai_api_key_configured);
    assert_eq!(
        safe.tunnel.custom_proxy_url,
        "socks5://***:***@proxy.example.com:1080"
    );
    assert!(!safe.tunnel.custom_proxy_url.contains("alice"));
    assert!(!safe.tunnel.custom_proxy_url.contains("supersecret"));

    // Username-only or password-only URLs are also redacted
    settings.tunnel.custom_proxy_url = "http://secret-token@proxy.example.com:8080".into();
    let token_only = settings.redacted_for_ipc();
    assert!(!token_only.tunnel.custom_proxy_url.contains("secret-token"));
    assert!(token_only.tunnel.custom_proxy_url.contains("***@"));

    settings.tunnel.custom_proxy_url = "socks5://:onlypass@proxy.example.com:1080".into();
    let pass_only = settings.redacted_for_ipc();
    assert!(!pass_only.tunnel.custom_proxy_url.contains("onlypass"));
    assert!(pass_only.tunnel.custom_proxy_url.contains(":***@"));

    // Credential-free proxy URLs remain intact
    settings.tunnel.custom_proxy_url = "socks5://127.0.0.1:1080".into();
    assert_eq!(
        settings.redacted_for_ipc().tunnel.custom_proxy_url,
        "socks5://127.0.0.1:1080"
    );

    // Un-decrypted DPAPI blob is never leaked over IPC
    settings.tunnel.custom_proxy_url = "dpapi:v1:opaque".into();
    assert_eq!(settings.redacted_for_ipc().tunnel.custom_proxy_url, "");
}

#[test]
fn win32_lang_id_mapping_and_os_locale_detection_work() {
    assert_eq!(map_win32_lang_id_to_supported_locale(0x0401), "ar");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x040D), "he");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x0429), "fa");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x0411), "ja");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x0804), "zh-CN");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x0404), "zh-TW");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x0412), "ko");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x0419), "ru");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x0422), "uk");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x0415), "pl");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x041F), "tr");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x0407), "de");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x040C), "fr");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x0C0A), "es");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x0409), "en");

    let detected = detect_os_language();
    assert!(
        SUPPORTED_LOCALES.contains(&detected.as_str()),
        "detected locale '{detected}' must be in SUPPORTED_LOCALES"
    );
    assert!(!BrowserSettings::default().onboarding_completed);
    assert_eq!(StudioPaletteConfig::default().grain_intensity, 35);
    let legacy_palette: StudioPaletteConfig =
        serde_json::from_str(r#"{"customOklch":true}"#).unwrap();
    assert_eq!(legacy_palette.grain_intensity, 35);
    let clamped_palette: StudioPaletteConfig =
        serde_json::from_str(r#"{"grainIntensity":250}"#).unwrap();
    assert_eq!(clamped_palette.grain_intensity, 100);
}

#[test]
fn legacy_shell_engine_native_d2d_json_deserializes_cleanly_without_error() {
    let legacy_native_d2d_json = r#"{
        "theme": "nord",
        "micaBackdrop": true,
        "shellEngine": "native-d2d",
        "extensionsEnabled": false
    }"#;
    let parsed: BrowserSettings = serde_json::from_str(legacy_native_d2d_json)
        .expect("settings.json with legacy shellEngine=native-d2d must deserialize cleanly");
    assert_eq!(parsed.theme, "nord");
    assert!(parsed.mica_backdrop);
    assert!(!parsed.extensions_enabled);

    let reserialized = serde_json::to_string(&parsed).unwrap();
    assert!(
        !reserialized.contains("shellEngine"),
        "removed shellEngine key should not be re-emitted on save"
    );
}

#[test]
fn persona_capabilities_rtl_locales_and_v4_settings_defaults() {
    let min = FeatureCapabilities::for_preset("minimal");
    assert_eq!(min.persona, PersonaPreset::Minimal);
    assert_eq!(min.ai_posture, AiPosture::Pure);
    assert!(!min.spaces_enabled);

    let spa = FeatureCapabilities::for_preset("spatial");
    assert_eq!(spa.persona, PersonaPreset::Spatial);
    assert_eq!(spa.ai_posture, AiPosture::Assist);
    assert_eq!(spa.split_max_panes, 4);
    assert!(spa.space_router_enabled);

    let priv_cap = FeatureCapabilities::for_preset("privacy");
    assert_eq!(priv_cap.ai_posture, AiPosture::Pure);
    assert!(priv_cap.tunnel_ui_enabled);
    assert!(priv_cap.aggressive_shield_default);

    let perf = FeatureCapabilities::for_preset("performance");
    assert_eq!(perf.persona, PersonaPreset::Gamer);
    assert_eq!(perf.ai_posture, AiPosture::Pure);
    assert!(perf.eco_hud_enabled);
    assert!(perf.game_detection_enabled);

    let res = FeatureCapabilities::for_preset("research");
    assert_eq!(res.persona, PersonaPreset::AiStudio);
    assert_eq!(res.ai_posture, AiPosture::Pilot);
    assert!(res.work_canvas_enabled);

    let custom = FeatureCapabilities::for_preset("custom");
    assert_eq!(custom.persona, PersonaPreset::Custom);
    assert_eq!(custom.ai_posture, AiPosture::Assist);
    assert!(custom.tunnel_ui_enabled);
    assert!(custom.work_canvas_enabled);
    assert!(custom.eco_hud_enabled);
    assert!(!custom.game_detection_enabled);

    // Serde matches TS union strings and preserves backward-compat aliases.
    assert_eq!(
        serde_json::to_string(&PersonaPreset::Gamer).unwrap(),
        "\"gamer\""
    );
    assert_eq!(
        serde_json::to_string(&PersonaPreset::AiStudio).unwrap(),
        "\"ai-studio\""
    );
    assert_eq!(
        serde_json::to_string(&PersonaPreset::Custom).unwrap(),
        "\"custom\""
    );
    assert_eq!(
        serde_json::from_str::<PersonaPreset>("\"performance\"").unwrap(),
        PersonaPreset::Gamer
    );
    assert_eq!(
        serde_json::from_str::<PersonaPreset>("\"research\"").unwrap(),
        PersonaPreset::AiStudio
    );
    assert_eq!(
        serde_json::from_str::<PersonaPreset>("\"ai-studio\"").unwrap(),
        PersonaPreset::AiStudio
    );
    assert_eq!(
        serde_json::from_str::<PersonaPreset>("\"custom\"").unwrap(),
        PersonaPreset::Custom
    );
    assert_eq!(PersonaPreset::Gamer.as_str(), "gamer");
    assert_eq!(PersonaPreset::AiStudio.as_str(), "ai-studio");
    assert_eq!(PersonaPreset::Custom.as_str(), "custom");

    assert!(is_rtl_locale("ar"));
    assert!(is_rtl_locale("ar-SA"));
    assert!(is_rtl_locale("he"));
    assert!(is_rtl_locale("fa-IR"));
    assert!(!is_rtl_locale("en"));
    assert!(!is_rtl_locale("ja"));
    assert!(!is_rtl_locale("zh-CN"));

    assert_eq!(SUPPORTED_LOCALES.len(), 15);
    assert_eq!(normalize_locale("zh_TW"), "zh-TW");
    assert_eq!(normalize_locale("zh-Hans-CN"), "zh-CN");
    assert_eq!(normalize_locale("uk-UA"), "uk");
    assert_eq!(normalize_locale("pl"), "pl");
    assert_eq!(normalize_locale("ko-KR"), "ko");
    assert_eq!(normalize_locale("ru-RU"), "ru");

    assert_eq!(map_win32_lang_id_to_supported_locale(0x0411), "ja");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x0804), "zh-CN");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x0404), "zh-TW");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x0401), "ar");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x040D), "he");
    assert_eq!(map_win32_lang_id_to_supported_locale(0x0429), "fa");

    let boost_v2: SiteBoostConfig = serde_json::from_str(
        r#"{"host":"example.com","hiddenSelectors":[".ad-banner"],"fontFamily":"Space Grotesk"}"#,
    )
    .unwrap();
    assert_eq!(boost_v2.hidden_selectors, vec![".ad-banner"]);
    assert_eq!(boost_v2.font_family.as_deref(), Some("Space Grotesk"));
}

#[test]
fn safe_mode_and_feature_capabilities_override_round_trip_camel_case() {
    let default_settings = BrowserSettings::default();
    assert!(!default_settings.safe_mode);
    assert!(default_settings.feature_capabilities_override.is_none());
    let default_json = serde_json::to_value(&default_settings).unwrap();
    assert_eq!(default_json["safeMode"], false);
    assert!(default_json.get("featureCapabilitiesOverride").is_none());

    let patched_json = r#"{
        "personaPreset": "ai-studio",
        "safeMode": true,
        "featureCapabilitiesOverride": {
            "glanceEnabled": false,
            "splitMaxPanes": 3
        }
    }"#;
    let parsed: BrowserSettings = serde_json::from_str(patched_json).unwrap();
    assert_eq!(parsed.persona_preset, PersonaPreset::AiStudio);
    assert!(parsed.safe_mode);
    let ov = parsed
        .feature_capabilities_override
        .as_ref()
        .expect("override should deserialize");
    assert_eq!(ov["glanceEnabled"], false);
    assert_eq!(ov["splitMaxPanes"], 3);

    let round_trip = serde_json::to_value(&parsed).unwrap();
    assert_eq!(round_trip["personaPreset"], "ai-studio");
    assert_eq!(round_trip["safeMode"], true);
    assert_eq!(
        round_trip["featureCapabilitiesOverride"]["glanceEnabled"],
        false
    );
    assert_eq!(
        round_trip["featureCapabilitiesOverride"]["splitMaxPanes"],
        3
    );
}

#[test]
fn legacy_settings_json_with_removed_dead_keys_still_deserializes() {
    let legacy = r#"{
        "theme": "nord",
        "unifiedGroupBySpace": false,
        "compactTopBarAutoHide": true,
        "littleAetherEnabled": false,
        "toolbarSlots": ["back", "forward", "reload"]
    }"#;
    let parsed: BrowserSettings =
        serde_json::from_str(legacy).expect("legacy settings.json must deserialize cleanly");
    assert_eq!(parsed.theme, "nord");

    let reserialized = serde_json::to_string(&parsed).unwrap();
    for removed in [
        "unifiedGroupBySpace",
        "compactTopBarAutoHide",
        "littleAetherEnabled",
        "toolbarSlots",
    ] {
        assert!(
            !reserialized.contains(removed),
            "removed key {removed} should not be re-emitted on save"
        );
    }
}
