//! Theme scheduling, boosts CSS sanitization, eco throttling, telemetry, and perf guard tests.

use super::super::ipc_data::theme_or_schedule_changed;
use super::super::ipc_workspaces::{
    resolve_effective_theme_for_workspace, resolve_effective_theme_for_workspace_at,
};
use super::super::{check_chrome_theme_transition, compile_boost_css, parse_site_boost_payload};
use super::helpers::dummy_tab;
use aether_core::models::{default_workspaces, BrowserSettings};
use serde_json::json;
use std::collections::HashMap;

#[test]
fn site_boost_dual_custom_css_and_css_preserves_all_fields() {
    let payload = json!({
        "forceDark": true,
        "fontScale": 115,
        "sepiaTint": true,
        "grayscale": false,
        "hideImages": true,
        "customCss": "article { max-width: 72ch; }",
        "css": "html { filter: invert(0.92); }\narticle { max-width: 72ch; }"
    });
    let cfg = parse_site_boost_payload("https://docs.example", &payload)
        .expect("dual customCss + css payload must succeed");
    assert_eq!(cfg.host, "https://docs.example");
    assert!(cfg.force_dark);
    assert!(cfg.sepia_tint);
    assert!(!cfg.grayscale);
    assert!(cfg.hide_images);
    assert_eq!(cfg.custom_css, "article { max-width: 72ch; }");
    assert!(cfg.css.is_some());

    let compiled = compile_boost_css(&cfg, None);
    assert!(compiled.contains("sepia(0.28)"));
    assert!(compiled.contains("opacity: 0.04"));
    assert!(compiled.contains("article { max-width: 72ch; }"));
}

#[test]
fn effective_theme_for_workspace_uses_scheduled_global_theme_when_not_overridden() {
    let mut workspaces = default_workspaces();
    if let Some(work_ws) = workspaces.iter_mut().find(|w| w.id == "ws-work") {
        work_ws.theme_override = Some("midnight".into());
    }
    let mut settings = BrowserSettings {
        theme: "nord".into(),
        theme_schedule_enabled: true,
        theme_schedule_light_start: "07:00".into(),
        theme_schedule_dark_start: "20:00".into(),
        theme_schedule_light_theme: "paper".into(),
        theme_schedule_dark_theme: "rose-pine".into(),
        ..Default::default()
    };

    // Daytime (12:00 = 720m) -> scheduled light theme for non-overridden workspace
    assert_eq!(
        resolve_effective_theme_for_workspace_at(&workspaces, &settings, "ws-default", 12 * 60),
        "paper"
    );
    // Nighttime (22:00 = 1320m) -> scheduled dark theme for non-overridden workspace
    assert_eq!(
        resolve_effective_theme_for_workspace_at(&workspaces, &settings, "ws-default", 22 * 60),
        "rose-pine"
    );
    // Workspace override always wins over schedule
    assert_eq!(
        resolve_effective_theme_for_workspace_at(&workspaces, &settings, "ws-work", 12 * 60),
        "midnight"
    );

    // When schedule is disabled, falls back to raw settings.theme
    settings.theme_schedule_enabled = false;
    assert_eq!(
        resolve_effective_theme_for_workspace(&workspaces, &settings, "ws-default"),
        "nord"
    );
}

#[test]
fn theme_or_schedule_changed_detects_theme_and_all_schedule_fields() {
    let base = BrowserSettings::default();
    assert!(!theme_or_schedule_changed(&base, &base));

    let mut same_unrelated = base.clone();
    same_unrelated.homepage_url = "https://example.com".into();
    assert!(!theme_or_schedule_changed(&base, &same_unrelated));

    let mut changed_theme = base.clone();
    changed_theme.theme = "light".into();
    assert!(theme_or_schedule_changed(&base, &changed_theme));

    let mut changed_enabled = base.clone();
    changed_enabled.theme_schedule_enabled = true;
    assert!(theme_or_schedule_changed(&base, &changed_enabled));

    let mut changed_light_start = base.clone();
    changed_light_start.theme_schedule_light_start = "06:30".into();
    assert!(theme_or_schedule_changed(&base, &changed_light_start));

    let mut changed_dark_start = base.clone();
    changed_dark_start.theme_schedule_dark_start = "21:30".into();
    assert!(theme_or_schedule_changed(&base, &changed_dark_start));

    let mut changed_light_theme = base.clone();
    changed_light_theme.theme_schedule_light_theme = "paper".into();
    assert!(theme_or_schedule_changed(&base, &changed_light_theme));

    let mut changed_dark_theme = base.clone();
    changed_dark_theme.theme_schedule_dark_theme = "midnight".into();
    assert!(theme_or_schedule_changed(&base, &changed_dark_theme));
}

#[test]
fn chrome_theme_transition_fires_only_when_resolved_theme_changes() {
    let mut last_applied = "paper".to_string();

    // Idle ticks with identical resolved theme: 0 transitions
    assert_eq!(
        check_chrome_theme_transition(&mut last_applied, "paper"),
        None
    );
    assert_eq!(
        check_chrome_theme_transition(&mut last_applied, "paper"),
        None
    );
    assert_eq!(last_applied, "paper");

    // Boundary transition from daytime "paper" to nighttime "midnight": fires once
    assert_eq!(
        check_chrome_theme_transition(&mut last_applied, "midnight"),
        Some("midnight".to_string())
    );
    assert_eq!(last_applied, "midnight");

    // Subsequent idle ticks with "midnight": 0 transitions
    assert_eq!(
        check_chrome_theme_transition(&mut last_applied, "midnight"),
        None
    );
}

#[test]
fn effective_cutouts_for_mode_suppresses_cutouts_in_html_fullscreen() {
    let sample = vec![crate::webview2_hooks::OverlayCutoutRect {
        x: 12.0,
        y: 12.0,
        width: 300.0,
        height: 44.0,
        radius: 12.0,
        persistent: true,
        kind: Some("persistent".into()),
    }];

    assert!(super::super::focus_cutouts::effective_cutouts_for_mode(true, &sample).is_empty());
    assert_eq!(
        super::super::focus_cutouts::effective_cutouts_for_mode(false, &sample).len(),
        1
    );
}

#[test]
fn eco_throttle_memo_skips_unchanged_params_and_updates_on_change() {
    use crate::webview2_hooks::theme_eco::{should_apply_eco_throttle_memo, EcoScriptSlot};

    let mut cache: HashMap<String, EcoScriptSlot> = HashMap::new();
    assert!(should_apply_eco_throttle_memo(
        &mut cache,
        "tab-1",
        (true, true, 5)
    ));
    assert!(!should_apply_eco_throttle_memo(
        &mut cache,
        "tab-1",
        (true, true, 5)
    ));
    assert!(should_apply_eco_throttle_memo(
        &mut cache,
        "tab-1",
        (false, false, 60)
    ));
    assert!(!should_apply_eco_throttle_memo(
        &mut cache,
        "tab-1",
        (false, false, 60)
    ));
    assert!(should_apply_eco_throttle_memo(
        &mut cache,
        "tab-1",
        (true, false, 15)
    ));
}

#[test]
fn aggressive_gc_wires_low_memory_target_and_30s_cooldown() {
    use super::super::tab_suspension::{should_apply_low_memory_target, should_run_aggressive_gc};
    use aether_core::models::{EcoMode, EcoPolicy};

    let mut policy = EcoPolicy::for_mode(EcoMode::Balanced);
    assert!(!policy.memory_usage_target_low);
    assert!(!policy.aggressive_gc);
    assert!(!should_apply_low_memory_target(&policy));
    assert!(!should_run_aggressive_gc(&policy, 0, 120_000, true, 1024));

    policy.aggressive_gc = true;
    assert!(should_apply_low_memory_target(&policy));
    assert!(!should_run_aggressive_gc(
        &policy, 10_000, 129_999, true, 1024
    ));
    assert!(!should_run_aggressive_gc(
        &policy, 10_000, 130_000, false, 1024
    ));
    assert!(!should_run_aggressive_gc(
        &policy, 10_000, 130_000, true, 256
    ));
    assert!(should_run_aggressive_gc(
        &policy, 10_000, 130_000, true, 1024
    ));
}

#[test]
fn download_progress_throttle_respects_150ms_and_immediate_completion() {
    use crate::webview2_hooks::downloads::should_emit_download_progress;

    assert!(!should_emit_download_progress(50, 500, 1000, false));
    assert!(should_emit_download_progress(150, 500, 1000, false));
    assert!(should_emit_download_progress(10, 1000, 1000, false));
    assert!(should_emit_download_progress(5, 100, 1000, true));
}

#[test]
fn shortcuts_handler_focuses_chrome_for_shield_panel_and_popover() {
    use super::super::shortcuts_handler::shortcut_requires_chrome_focus;

    assert!(shortcut_requires_chrome_focus("privacy.shieldPanel"));
    assert!(!shortcut_requires_chrome_focus("security.shieldPopover"));
    assert!(shortcut_requires_chrome_focus("nav.focusOmnibox"));
    assert!(shortcut_requires_chrome_focus("tab.new"));
    assert!(!shortcut_requires_chrome_focus("nav.reload"));
}

#[test]
fn compile_boost_css_sanitizes_custom_and_legacy_css_multipass() {
    use aether_core::models::SiteBoostConfig;

    let nested_evil = "</st</style>yle><STYLE type=\"text/css\">@im@importport url(https://evil.test/x.css); body { width: expreexpression(ssion(1)); background: url(javajavascript:script:alert(1)); behavbehavior:ior: url(x.htc); -moz--moz-bindingbinding: url(x.xml); color: red; }";
    let cfg_custom = SiteBoostConfig {
        host: "https://example.com".into(),
        enabled: true,
        custom_css: nested_evil.into(),
        ..Default::default()
    };
    let compiled_custom = compile_boost_css(&cfg_custom, None);
    let lower_custom = compiled_custom.to_ascii_lowercase();
    assert!(!lower_custom.contains("</style"));
    assert!(!lower_custom.contains("<style"));
    assert!(!lower_custom.contains("@import"));
    assert!(!lower_custom.contains("expression("));
    assert!(!lower_custom.contains("javascript:"));
    assert!(!lower_custom.contains("behavior:"));
    assert!(!lower_custom.contains("-moz-binding"));
    assert!(compiled_custom.contains("color: red;"));

    // Legacy `cfg.css` when `custom_css` is empty must also be sanitized.
    let cfg_legacy = SiteBoostConfig {
        host: "https://example.com".into(),
        enabled: true,
        force_dark: true,
        custom_css: String::new(),
        css: Some(format!("@IMPORT 'bad.css';</STYLE>{nested_evil}")),
        ..Default::default()
    };
    let compiled_legacy = compile_boost_css(&cfg_legacy, None);
    let lower_legacy = compiled_legacy.to_ascii_lowercase();
    assert!(!lower_legacy.contains("</style"));
    assert!(!lower_legacy.contains("<style"));
    assert!(!lower_legacy.contains("@import"));
    assert!(!lower_legacy.contains("expression("));
    assert!(!lower_legacy.contains("javascript:"));
    assert!(!lower_legacy.contains("behavior:"));
    assert!(!lower_legacy.contains("-moz-binding"));
    assert!(compiled_legacy.contains("color: red;"));

    // `parse_site_boost_payload` sanitizes stored config fields too.
    let parsed = parse_site_boost_payload(
        "https://example.com",
        &json!({ "enabled": true, "css": "</style>@import url(x); p { color: blue; }" }),
    )
    .expect("payload should parse");
    assert!(!parsed.custom_css.to_ascii_lowercase().contains("</style"));
    assert!(!parsed.custom_css.to_ascii_lowercase().contains("@import"));
    assert!(parsed.custom_css.contains("p { color: blue; }"));
}

#[test]
fn telemetry_worker_sums_multi_renderer_metrics_and_resets_stale_tabs() {
    use super::super::telemetry_worker::aggregate_tab_process_metrics;
    use aether_core::models::ProcessMetric;

    let mut tabs = vec![
        dummy_tab("t1", "ws-default", false, 10),
        dummy_tab("t2", "ws-default", false, 20),
    ];
    tabs[1].memory_kb = 9999;
    tabs[1].cpu_percent = 5.0;

    let procs = vec![
        ProcessMetric {
            pid: 1001,
            proc_type: "renderer".into(),
            name: "msedgewebview2.exe".into(),
            cpu_percent: 1.5,
            memory_kb: 120_000,
            tab_id: Some("t1".into()),
            tab_title: Some("Main frame".into()),
        },
        ProcessMetric {
            pid: 1002,
            proc_type: "renderer".into(),
            name: "msedgewebview2.exe".into(),
            cpu_percent: 2.25,
            memory_kb: 45_000,
            tab_id: Some("t1".into()),
            tab_title: Some("Subframe".into()),
        },
        ProcessMetric {
            pid: 1003,
            proc_type: "gpu".into(),
            name: "msedgewebview2.exe".into(),
            cpu_percent: 4.0,
            memory_kb: 80_000,
            tab_id: None,
            tab_title: None,
        },
    ];

    assert!(aggregate_tab_process_metrics(&mut tabs, &procs));
    assert_eq!(tabs[0].memory_kb, 165_000);
    assert!((tabs[0].cpu_percent - 3.75).abs() < 1e-5);
    // Stale tab with no active processes resets cleanly to 0
    assert_eq!(tabs[1].memory_kb, 0);
    assert_eq!(tabs[1].cpu_percent, 0.0);

    // Identical second tick reports no change
    assert!(!aggregate_tab_process_metrics(&mut tabs, &procs));
}

#[test]
fn tab_pid_cache_enables_eco_qos_and_background_trim_without_telemetry_and_clears_on_resume() {
    use super::super::process_attribution::TabPidCache;

    let mut cache = TabPidCache::default();
    let mut tab_map = HashMap::new();
    tab_map.insert(4001, ("tab-active".to_string(), "Active".to_string()));
    tab_map.insert(4002, ("tab-bg-1".to_string(), "BG 1".to_string()));
    tab_map.insert(4003, ("tab-bg-2".to_string(), "BG 2".to_string()));
    cache.update_from_tab_map(&tab_map);

    // Works with empty telemetry metrics slice (default browsing: telemetry UI & RAM limiter off).
    let visible = vec!["tab-active".to_string()];
    let mut all_bg = cache.select_target_pids(&visible, None, &[]);
    all_bg.sort_unstable();
    assert_eq!(all_bg, vec![4002, 4003]);

    // Targeting a specific suspended tab returns its PID; targeting active returns empty.
    assert_eq!(
        cache.select_target_pids(&visible, Some("tab-bg-1"), &[]),
        vec![4002]
    );
    assert!(cache
        .select_target_pids(&visible, Some("tab-active"), &[])
        .is_empty());

    // Track EcoQoS state on suspend and clear cleanly on foreground resume (no priority inversion).
    cache.mark_eco_qos(4002, true);
    assert!(cache.is_eco_qos(4002));
    assert!(cache.has_eco_qos_pids());
    assert_eq!(cache.pids_for_tab("tab-bg-1", &[]), vec![4002]);
    cache.mark_eco_qos(4002, false);
    assert!(!cache.is_eco_qos(4002));
    assert!(!cache.has_eco_qos_pids());

    // Destroying a tab cleans both pid_to_tab and eco_qos_pids.
    cache.mark_eco_qos(4003, true);
    cache.remove_tab("tab-bg-2");
    assert!(cache.pids_for_tab("tab-bg-2", &[]).is_empty());
    assert!(!cache.is_eco_qos(4003));
}

#[test]
fn select_bg_gc_targets_excludes_suspended_visible_audible_pip_and_hibernated_tabs() {
    use super::super::tab_suspension::select_bg_gc_targets;

    let visible = vec!["t-active".to_string()];
    let mut t_active = dummy_tab("t-active", "ws-default", false, 100);
    t_active.url = "https://active.example".into();

    let mut t_suspended = dummy_tab("t-suspended", "ws-default", false, 90);
    t_suspended.url = "https://sleeping.example".into();
    t_suspended.is_suspended = true;

    let mut t_hibernated = dummy_tab("t-hibernated", "ws-default", false, 80);
    t_hibernated.url = "https://hibernated.example".into();
    t_hibernated.is_hibernated = true;

    let mut t_audible = dummy_tab("t-audible", "ws-default", false, 70);
    t_audible.url = "https://music.example".into();
    t_audible.is_audible = true;

    let mut t_pip = dummy_tab("t-pip", "ws-default", false, 60);
    t_pip.url = "https://video.example".into();
    t_pip.is_pip = true;

    let mut t_bg_live = dummy_tab("t-bg-live", "ws-default", false, 50);
    t_bg_live.url = "https://docs.example".into();

    let targets = select_bg_gc_targets(
        &[
            t_active,
            t_suspended,
            t_hibernated,
            t_audible,
            t_pip,
            t_bg_live,
        ],
        &visible,
    );
    assert_eq!(targets, vec!["t-bg-live".to_string()]);
}

#[test]
fn minimized_window_still_sweeps_delayed_suspends_without_polling_metrics() {
    use super::super::telemetry_worker::{
        should_collect_metrics_for_window, should_run_delayed_suspend_on_tick,
    };

    assert!(should_run_delayed_suspend_on_tick(false, true));
    assert!(should_run_delayed_suspend_on_tick(false, false));
    assert!(!should_run_delayed_suspend_on_tick(true, false));

    assert!(!should_collect_metrics_for_window(false, true));
    assert!(should_collect_metrics_for_window(false, false));
    assert!(!should_collect_metrics_for_window(true, false));
}

#[test]
fn window_state_resize_throttle_and_spare_tab_warming_guards_work() {
    use super::super::layout_chrome::{should_emit_window_state_now, WINDOW_STATE_RESIZE_THROTTLE};
    use super::super::tab_webview_factory::should_warm_spare_tab;
    use aether_core::models::WindowState;
    use std::time::{Duration, Instant};

    let t0 = Instant::now();
    let base = WindowState {
        is_maximized: false,
        is_full_screen: false,
        is_focused: true,
        width: 1280,
        height: 800,
    };
    assert!(should_emit_window_state_now(None, &base, None, t0));

    // Rapid resize drags with identical flags are throttled inside 100ms.
    let flags = Some((false, false, true));
    let dragged = WindowState {
        width: 1300,
        ..base.clone()
    };
    assert!(!should_emit_window_state_now(
        flags,
        &dragged,
        Some(t0),
        t0 + Duration::from_millis(16),
    ));
    // Once throttle window elapses, emit immediately.
    assert!(should_emit_window_state_now(
        flags,
        &dragged,
        Some(t0),
        t0 + WINDOW_STATE_RESIZE_THROTTLE,
    ));
    // Maximize/fullscreen/focus changes bypass throttle immediately.
    let maximized = WindowState {
        is_maximized: true,
        ..dragged
    };
    assert!(should_emit_window_state_now(
        flags,
        &maximized,
        Some(t0),
        t0 + Duration::from_millis(5),
    ));

    // Spare tab warm guard checks.
    assert!(should_warm_spare_tab(
        false, false, false, true, false, true, false
    ));
    assert!(!should_warm_spare_tab(
        true, false, false, true, false, true, false
    ));
    assert!(!should_warm_spare_tab(
        false, true, false, true, false, true, false
    ));
    assert!(!should_warm_spare_tab(
        false, false, true, true, false, true, false
    ));
    assert!(!should_warm_spare_tab(
        false, false, false, false, false, true, false
    ));
    assert!(!should_warm_spare_tab(
        false, false, false, true, true, true, false
    ));
    assert!(!should_warm_spare_tab(
        false, false, false, true, false, false, false
    ));
    assert!(!should_warm_spare_tab(
        false, false, false, true, false, true, true
    ));
}
