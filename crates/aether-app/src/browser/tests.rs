use super::ipc_data::theme_or_schedule_changed;
use super::ipc_security::{
    apply_permission_prompt_response_with, toggle_forgetful_domain_and_persist,
    toggle_forgetful_domain_in_list,
};
use super::ipc_workspaces::{
    resolve_effective_theme_for_workspace, resolve_effective_theme_for_workspace_at,
};
use super::{
    check_chrome_theme_transition, classify_password_prompt, close_tabs_to_right_in_list,
    compile_boost_css, compute_tab_insert_index, extract_origin_strict, parse_limiter_update,
    parse_shield_config_update, parse_site_boost_payload, prune_tab_activation_history,
    record_tab_activation_in_history, resolve_split_fallback_right, select_next_tab_on_close,
    should_auto_show_autofill_picker, stamp_outgoing_active_tab,
};
use crate::webview2_hooks::{self, PermissionsStore};
use aether_core::models::{
    default_workspaces, BrowserSettings, ResourceLimiterConfig, ShieldConfig, Tab,
};
use aether_core::storage::StorageManager;
use aether_shield::ShieldEngine;
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[test]
fn extracts_strict_http_https_origins_only() {
    assert_eq!(
        extract_origin_strict("https://accounts.google.com/v3/signin?hl=tr").as_deref(),
        Some("https://accounts.google.com")
    );
    assert_eq!(
        extract_origin_strict("http://localhost:5173/login").as_deref(),
        Some("http://localhost:5173")
    );
    assert_eq!(extract_origin_strict("aether://vault"), None);
    assert_eq!(extract_origin_strict("file:///C:/test.html"), None);
}

#[test]
fn classifies_save_update_and_unchanged_credentials() {
    let existing = vec![(
        "id-1".to_string(),
        "ali@example.com".to_string(),
        "OldPass!1".to_string(),
    )];

    assert_eq!(
        classify_password_prompt(&existing, "ALI@example.com", "OldPass!1"),
        None
    );
    assert_eq!(
        classify_password_prompt(&existing, "ALI@example.com", "NewPass!2"),
        Some(("update".to_string(), Some("id-1".to_string())))
    );
    assert_eq!(
        classify_password_prompt(&existing, "", "NewPass!2"),
        Some(("update".to_string(), Some("id-1".to_string())))
    );
    assert_eq!(
        classify_password_prompt(&existing, "other@example.com", "Another!3"),
        Some(("save".to_string(), None))
    );
}

#[test]
fn never_auto_opens_autofill_picker_without_multiple_unlocked_matches() {
    assert!(!should_auto_show_autofill_picker(true, false, false, 0));
    assert!(!should_auto_show_autofill_picker(true, false, false, 2));
    assert!(!should_auto_show_autofill_picker(true, false, true, 0));
    assert!(!should_auto_show_autofill_picker(true, false, true, 1));
    assert!(!should_auto_show_autofill_picker(true, true, true, 2));
    assert!(!should_auto_show_autofill_picker(false, false, true, 2));
    assert!(should_auto_show_autofill_picker(true, false, true, 2));
}

fn dummy_tab(id: &str, ws: &str, is_pinned: bool, last_active_at: u64) -> Tab {
    Tab {
        id: id.to_string(),
        url: format!("https://{id}.example"),
        title: id.to_string(),
        favicon: String::new(),
        is_loading: false,
        can_go_back: false,
        can_go_forward: false,
        is_pinned,
        is_muted: false,
        is_audible: false,
        is_hibernated: false,
        group_id: None,
        workspace_id: ws.to_string(),
        memory_kb: 0,
        cpu_percent: 0.0,
        last_active_at,
        is_private: false,
        zoom_factor: 1.0,
        scroll_y: None,
        blocked_count: None,
        parent_tab_id: None,
        island_id: None,
        is_suspended: false,
        media_paused: false,
        is_pip: false,
        thumbnail_url: None,
        pin_tier: "none".into(),
        essential_container_id: None,
        folder_id: None,
        last_touched_at: last_active_at,
    }
}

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
fn invalid_config_payloads_return_err_instead_of_silently_wiping() {
    let bad_boost = json!({ "forceDark": "not-a-bool" });
    assert!(parse_site_boost_payload("https://example.com", &bad_boost).is_err());
    assert!(parse_site_boost_payload("https://example.com", &json!("bad")).is_err());

    let cur_lim = ResourceLimiterConfig {
        cpu_limit_enabled: true,
        cpu_limit_percent: 40,
        ..Default::default()
    };
    assert!(parse_limiter_update(&cur_lim, Some(&json!({ "cpuLimitPercent": "nope" }))).is_err());
    assert!(parse_limiter_update(&cur_lim, Some(&json!(123))).is_err());

    let cur_shield = ShieldConfig::default();
    assert!(
        parse_shield_config_update(&cur_shield, Some(&json!({ "blockAds": "invalid" }))).is_err()
    );
    assert!(parse_shield_config_update(&cur_shield, Some(&json!(["bad"]))).is_err());
}

#[test]
fn outgoing_tab_last_active_at_is_stamped_on_tab_switch() {
    let mut tabs = vec![
        dummy_tab("t1", "ws-default", false, 1_000),
        dummy_tab("t2", "ws-default", false, 2_000),
    ];
    stamp_outgoing_active_tab(&mut tabs, Some("t1"), "t2", 99_000);
    assert_eq!(tabs[0].last_active_at, 99_000);
    assert_eq!(tabs[1].last_active_at, 2_000);

    stamp_outgoing_active_tab(&mut tabs, Some("t2"), "t2", 105_000);
    assert_eq!(tabs[1].last_active_at, 2_000);
}

#[test]
fn close_tabs_to_right_respects_workspace_and_pinned_tabs() {
    let mut tabs = vec![
        dummy_tab("t1", "ws-default", false, 10),
        dummy_tab("t2-anchor", "ws-default", false, 20),
        dummy_tab("t3-pinned", "ws-default", true, 30),
        dummy_tab("t4-work", "ws-work", false, 40),
        dummy_tab("t5-close", "ws-default", false, 50),
        dummy_tab("t6-close", "ws-default", false, 60),
    ];
    let removed = close_tabs_to_right_in_list(&mut tabs, "t2-anchor");
    let removed_ids: Vec<&str> = removed.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(removed_ids, vec!["t5-close", "t6-close"]);
    let remaining_ids: Vec<&str> = tabs.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(
        remaining_ids,
        vec!["t1", "t2-anchor", "t3-pinned", "t4-work"]
    );
}

#[test]
fn forgetful_domain_toggle_normalizes_and_persists() {
    let mut list = Vec::new();
    let (dom, enabled) = toggle_forgetful_domain_in_list(&mut list, "HTTPS://Bank.Example./login");
    assert_eq!(dom, "bank.example");
    assert!(enabled);
    assert_eq!(list, vec!["bank.example".to_string()]);

    let (dom2, enabled2) = toggle_forgetful_domain_in_list(&mut list, "bank.example");
    assert_eq!(dom2, "bank.example");
    assert!(!enabled2);
    assert!(list.is_empty());

    let temp_dir = std::env::temp_dir().join(format!("aether-test-{}", Uuid::new_v4()));
    let mut storage = StorageManager::new(temp_dir.clone());
    let shield = Arc::new(crate::app_runtime::SharedShield::new(ShieldEngine::new(
        ShieldConfig::default(),
    )));

    let (d, en, saved) =
        toggle_forgetful_domain_and_persist(&mut storage, &shield, "https://News.Example/top");
    assert_eq!(d, "news.example");
    assert!(en);
    assert_eq!(saved.shield.forgetful_domains, vec!["news.example"]);
    assert_eq!(
        shield.lock().unwrap().config().forgetful_domains,
        vec!["news.example"]
    );

    let (d_off, en_off, saved_off) =
        toggle_forgetful_domain_and_persist(&mut storage, &shield, "NEWS.example");
    assert_eq!(d_off, "news.example");
    assert!(!en_off);
    assert!(saved_off.shield.forgetful_domains.is_empty());

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn permission_prompt_response_persists_only_when_remembered_non_private_and_valid_id() {
    let temp_dir = std::env::temp_dir().join(format!("aether-perm-test-{}", Uuid::new_v4()));
    let mut storage = StorageManager::new(temp_dir.clone());
    let perms: PermissionsStore = Arc::new(Mutex::new(HashMap::new()));

    let res_invalid = apply_permission_prompt_response_with(
        &mut storage,
        &perms,
        "missing-req",
        "allow",
        true,
        |_, _| None,
    );
    assert_eq!(res_invalid["ok"], json!(false));
    assert!(storage.list_permissions(None).is_empty());

    let res_private = apply_permission_prompt_response_with(
        &mut storage,
        &perms,
        "req-priv",
        "allow",
        true,
        |_, _| {
            Some(webview2_hooks::ResolvedPermissionInfo {
                origin: "https://meet.example".into(),
                permission: "camera".into(),
                is_private: true,
            })
        },
    );
    assert_eq!(res_private["ok"], json!(true));
    assert_eq!(res_private["remember"], json!(false));
    assert!(storage
        .list_permissions(Some("https://meet.example"))
        .is_empty());

    let res_ephemeral = apply_permission_prompt_response_with(
        &mut storage,
        &perms,
        "req-1",
        "allow",
        false,
        |_, _| {
            Some(webview2_hooks::ResolvedPermissionInfo {
                origin: "https://meet.example".into(),
                permission: "camera".into(),
                is_private: false,
            })
        },
    );
    assert_eq!(res_ephemeral["ok"], json!(true));
    assert!(storage
        .list_permissions(Some("https://meet.example"))
        .is_empty());
    assert!(perms.lock().unwrap().is_empty());

    let res_remember = apply_permission_prompt_response_with(
        &mut storage,
        &perms,
        "req-2",
        "allow",
        true,
        |_, _| {
            Some(webview2_hooks::ResolvedPermissionInfo {
                origin: "https://meet.example".into(),
                permission: "microphone".into(),
                is_private: false,
            })
        },
    );
    assert_eq!(res_remember["ok"], json!(true));
    assert_eq!(res_remember["decision"], json!("allow"));
    assert_eq!(res_remember["remember"], json!(true));
    let stored = storage.list_permissions(Some("https://meet.example"));
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].permission, "microphone");
    assert_eq!(stored[0].setting, "allow");
    assert_eq!(
        perms
            .lock()
            .unwrap()
            .get(&("https://meet.example".into(), "microphone".into()))
            .map(String::as_str),
        Some("allow")
    );

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn split_fallback_right_respects_workspace_and_privacy_isolation() {
    let workspaces = default_workspaces();
    let mut priv_tab = dummy_tab("t-priv", "ws-private", false, 1000);
    priv_tab.is_private = true;
    let work_tab = dummy_tab("t-work", "ws-work", false, 1000);
    let personal_tab = dummy_tab("t-pers", "ws-default", false, 1000);

    let tabs = vec![personal_tab.clone(), work_tab, priv_tab];
    // No second tab in ws-default: must NOT pick t-work or t-priv!
    let (ws, is_priv, right) =
        resolve_split_fallback_right(&tabs, &workspaces, Some("t-pers"), "ws-default");
    assert_eq!(ws, "ws-default");
    assert!(!is_priv);
    assert!(right.is_none());

    let personal_tab_2 = dummy_tab("t-pers-2", "ws-default", false, 2000);
    let tabs2 = vec![
        personal_tab,
        tabs[1].clone(),
        tabs[2].clone(),
        personal_tab_2,
    ];
    let (ws2, is_priv2, right2) =
        resolve_split_fallback_right(&tabs2, &workspaces, Some("t-pers"), "ws-default");
    assert_eq!(ws2, "ws-default");
    assert!(!is_priv2);
    assert_eq!(right2.as_deref(), Some("t-pers-2"));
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
fn hibp_breach_check_deduplicates_prefixes_and_ignores_padding() {
    use super::ipc_vault::{parse_hibp_range_suffixes, run_hibp_breach_check_with_fetcher};

    let body =
        "1E4C9B93F3F0682250B6CF8331B7EE68FD8:9800000\r\n00000000000000000000000000000000000:0\r\n";
    let map = parse_hibp_range_suffixes(body);
    assert_eq!(
        map.get("1E4C9B93F3F0682250B6CF8331B7EE68FD8"),
        Some(&9_800_000)
    );
    assert!(!map.contains_key("00000000000000000000000000000000000"));

    // "password" -> 5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8
    // "passwore" -> same prefix 5BAA6... with another suffix
    let hashes = vec![
        (
            "e1".to_string(),
            "Entry1".to_string(),
            "5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8".to_string(),
        ),
        (
            "e2".to_string(),
            "Entry2".to_string(),
            "5BAA6AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".to_string(),
        ),
    ];
    let mut queried_prefixes = Vec::new();
    let report = run_hibp_breach_check_with_fetcher(hashes, |prefix| {
        queried_prefixes.push(prefix.to_string());
        Ok(body.to_string())
    });
    assert_eq!(queried_prefixes, vec!["5BAA6".to_string()]);
    assert_eq!(report.checked_count, 2);
    assert_eq!(report.breached_entries.len(), 1);
    assert_eq!(report.breached_entries[0].id, "e1");
    assert_eq!(report.breached_entries[0].count, 9_800_000);
    assert!(report.error.is_none());
}

#[test]
fn screenshot_args_importer_args_and_session_fallback_parse_cleanly() {
    use super::ipc_data::{parse_importer_run_args, resolve_session_save_tabs};
    use super::ipc_tabs::parse_screenshot_request;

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
    super::merge_json_object_patch(&mut cur, Some(&patch), "BrowserSettings").unwrap();
    assert_eq!(cur["theme"], json!("dark"));
    assert_eq!(cur["shield"]["enabled"], json!(true));
    assert_eq!(cur["shield"]["adBlock"], json!(true));
    assert_eq!(cur["shield"]["httpsOnly"], json!(true));
    assert_eq!(cur["shield"]["customWhitelist"], json!(["a.example"]));
    assert_eq!(cur["eco"]["mode"], json!("eco"));
}

#[test]
fn select_next_tab_in_workspace_isolates_containers_and_prefers_adjacent() {
    use super::select_next_tab_in_workspace;
    let personal_1 = dummy_tab("p1", "ws-default", false, 100);
    let work_1 = dummy_tab("w1", "ws-work", false, 200);
    let container_left = dummy_tab("c-left", "ws-ig", false, 300);
    let container_right = dummy_tab("c-right", "ws-ig", false, 400);
    let personal_2 = dummy_tab("p2", "ws-default", false, 500);

    // Removing the only tab in ws-ig when other workspaces have tabs must return None
    // (never jump to ws-default or ws-work).
    let remaining_only_other_ws = vec![personal_1.clone(), work_1.clone(), personal_2.clone()];
    assert_eq!(
        select_next_tab_in_workspace(&remaining_only_other_ws, 1, "ws-ig"),
        None
    );

    // Removing middle tab in ws-ig prefers adjacent right tab in ws-ig, ignoring closer
    // tabs from other workspaces.
    let remaining_both = vec![
        personal_1.clone(),
        container_left.clone(),
        work_1.clone(),
        container_right.clone(),
    ];
    assert_eq!(
        select_next_tab_in_workspace(&remaining_both, 2, "ws-ig").as_deref(),
        Some("c-right")
    );

    // When no tab exists to the right in ws-ig, falls back to closest left tab in ws-ig.
    assert_eq!(
        select_next_tab_in_workspace(&remaining_both, 4, "ws-ig").as_deref(),
        Some("c-right")
    );
    let remaining_left_only = vec![personal_1, container_left, work_1, personal_2];
    assert_eq!(
        select_next_tab_in_workspace(&remaining_left_only, 3, "ws-ig").as_deref(),
        Some("c-left")
    );
}

#[test]
fn compute_tab_insert_index_opens_adjacent_after_parent_and_keeps_pinned_grouped() {
    use super::compute_tab_insert_index;
    let pinned = dummy_tab("pin1", "ws-default", true, 10);
    let t1 = dummy_tab("t1", "ws-default", false, 20);
    let mut t1_child = dummy_tab("t1-c1", "ws-default", false, 25);
    t1_child.parent_tab_id = Some("t1".into());
    let t2 = dummy_tab("t2", "ws-default", false, 30);

    let tabs = vec![pinned, t1, t1_child, t2];

    // Opening another child from t1 inserts after t1-c1 (index 3), before t2
    assert_eq!(
        compute_tab_insert_index(&tabs, "ws-default", false, Some("t1")),
        3
    );
    // Opening a normal unpinned tab without parent appends at end (index 4)
    assert_eq!(
        compute_tab_insert_index(&tabs, "ws-default", false, None),
        4
    );
    // Opening a pinned tab inserts right after existing pinned tabs (index 1)
    assert_eq!(compute_tab_insert_index(&tabs, "ws-default", true, None), 1);
}

#[test]
fn toggle_pin_and_reorder_preserve_pinned_boundary_and_place_after() {
    use super::{reorder_tab_in_list, toggle_pin_and_reposition};
    let mut tabs = vec![
        dummy_tab("t1", "ws-default", false, 10),
        dummy_tab("t2", "ws-default", false, 20),
        dummy_tab("t3", "ws-default", false, 30),
    ];

    // Pinning t3 moves it to index 0 (ahead of unpinned tabs)
    let pinned = toggle_pin_and_reposition(&mut tabs, "t3").unwrap();
    assert!(pinned.is_pinned);
    assert_eq!(
        tabs.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec!["t3", "t1", "t2"]
    );

    // Unpinning t3 places it at the pinned/unpinned boundary (index 0 since no other pinned tabs)
    let unpinned = toggle_pin_and_reposition(&mut tabs, "t3").unwrap();
    assert!(!unpinned.is_pinned);
    assert_eq!(
        tabs.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec!["t3", "t1", "t2"]
    );

    // Reorder t3 after t2 -> [t1, t2, t3]
    assert!(reorder_tab_in_list(&mut tabs, "t3", Ok("t2"), true));
    assert_eq!(
        tabs.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec!["t1", "t2", "t3"]
    );

    // Pin t1, then verify pinned t1 cannot be reordered into unpinned t2
    toggle_pin_and_reposition(&mut tabs, "t1");
    assert!(!reorder_tab_in_list(&mut tabs, "t1", Ok("t2"), true));
}

#[test]
fn detached_window_payload_serializes_and_deserializes_camel_case() {
    use super::{validate_reusable_private_profile_dir, DetachedWindowPayload};
    let payload = DetachedWindowPayload {
        url: Some("https://example.com".into()),
        title: Some("Example".into()),
        workspace_id: Some("ws-work".into()),
        partition: Some("persist:work".into()),
        private_profile_dir: Some("C:\\Temp\\AetherBrowserPrivate-123".into()),
        is_private: Some(false),
        is_muted: Some(true),
        zoom_factor: Some(1.25),
        scroll_y: Some(420),
        screen_x: Some(320),
        screen_y: Some(180),
        width: Some(1280),
        height: Some(820),
        size_is_logical: false,
    };
    let json_str = serde_json::to_string(&payload).unwrap();
    assert!(json_str.contains("\"workspaceId\":\"ws-work\""));
    assert!(json_str.contains("\"partition\":\"persist:work\""));
    assert!(json_str.contains("\"privateProfileDir\""));
    assert!(json_str.contains("\"screenX\":320"));
    let decoded: DetachedWindowPayload = serde_json::from_str(&json_str).unwrap();
    assert_eq!(decoded.url.as_deref(), Some("https://example.com"));
    assert_eq!(decoded.partition.as_deref(), Some("persist:work"));
    assert_eq!(decoded.scroll_y, Some(420));
    assert_eq!(decoded.is_muted, Some(true));

    // validate_reusable_private_profile_dir accepts valid temp_dir AetherBrowserPrivate-* only
    let valid_priv =
        std::env::temp_dir().join(format!("AetherBrowserPrivate-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&valid_priv).unwrap();
    assert!(validate_reusable_private_profile_dir(&valid_priv.to_string_lossy()).is_some());
    let _ = std::fs::remove_dir_all(&valid_priv);

    // Traversal / non-private prefix / non-temp paths must be rejected
    assert!(validate_reusable_private_profile_dir("").is_none());
    assert!(validate_reusable_private_profile_dir("..").is_none());
    let bad_prefix =
        std::env::temp_dir().join(format!("NotAetherPrivate-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&bad_prefix).unwrap();
    assert!(validate_reusable_private_profile_dir(&bad_prefix.to_string_lossy()).is_none());
    let _ = std::fs::remove_dir_all(&bad_prefix);
}

#[test]
fn prepare_adopted_live_tab_preserves_session_playback_and_detaches_source_grouping() {
    let mut tab = dummy_tab("tab-live-1", "ws-work", true, 100);
    tab.url = "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into();
    tab.title = "Video Playing".into();
    tab.group_id = Some("grp-1".into());
    tab.parent_tab_id = Some("tab-parent".into());
    tab.island_id = Some("island-yt".into());
    tab.is_audible = true;
    tab.is_muted = false;
    tab.can_go_back = true;
    tab.zoom_factor = 1.25;
    tab.scroll_y = Some(640);
    tab.is_private = true;

    super::tab_lifecycle::prepare_adopted_live_tab(&mut tab, 999);

    assert_eq!(tab.url, "https://www.youtube.com/watch?v=dQw4w9WgXcQ");
    assert_eq!(tab.title, "Video Playing");
    assert_eq!(tab.workspace_id, "ws-work");
    assert!(tab.is_audible);
    assert!(tab.can_go_back);
    assert_eq!(tab.zoom_factor, 1.25);
    assert_eq!(tab.scroll_y, Some(640));
    assert!(tab.is_private);
    assert_eq!(tab.group_id, None);
    assert_eq!(tab.parent_tab_id, None);
    assert_eq!(tab.island_id, None);
    assert!(!tab.is_pinned);
    assert_eq!(tab.last_active_at, 999);
}

#[test]
fn compute_redock_insert_index_respects_pinned_and_workspace_boundaries() {
    let mut pinned = dummy_tab("p1", "ws-a", false, 1);
    pinned.is_pinned = true;
    let t1 = dummy_tab("t1", "ws-a", false, 2);
    let other = dummy_tab("o1", "ws-b", false, 3);
    let t2 = dummy_tab("t2", "ws-a", false, 4);
    let tabs = vec![pinned, t1, other, t2];

    // Ratio 0.0 lands right after pinned tab (index 1), never before pinned tabs.
    assert_eq!(super::compute_redock_insert_index(&tabs, "ws-a", 0.0), 1);
    // Ratio 1.0 appends after the last ws-a unpinned tab (index 4).
    assert_eq!(super::compute_redock_insert_index(&tabs, "ws-a", 1.0), 4);
    // Ratio 0.5 selects the second unpinned ws-a tab (index 3), skipping ws-b.
    assert_eq!(super::compute_redock_insert_index(&tabs, "ws-a", 0.5), 3);
    // Workspace with only pinned tabs falls back directly after its last pinned tab.
    let mut pinned_only_b = dummy_tab("pb", "ws-pinned-only", true, 5);
    pinned_only_b.is_pinned = true;
    let with_pinned_ws = vec![tabs[0].clone(), pinned_only_b, tabs[1].clone()];
    assert_eq!(
        super::compute_redock_insert_index(&with_pinned_ws, "ws-pinned-only", 0.5),
        2
    );
    // Target workspace with no tabs falls back to tabs.len().
    assert_eq!(
        super::compute_redock_insert_index(&tabs, "ws-empty", 0.5),
        4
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

    assert!(super::focus_cutouts::effective_cutouts_for_mode(true, &sample).is_empty());
    assert_eq!(
        super::focus_cutouts::effective_cutouts_for_mode(false, &sample).len(),
        1
    );
}

#[test]
fn private_and_forgetful_tabs_skip_persistent_origin_zoom() {
    use super::forgetful::should_persist_origin_zoom;
    let forgetful = vec!["bank.example".to_string()];

    assert!(!should_persist_origin_zoom(
        true,
        "https://docs.example/page",
        &forgetful
    ));
    assert!(!should_persist_origin_zoom(
        false,
        "https://app.bank.example/login",
        &forgetful
    ));
    assert!(should_persist_origin_zoom(
        false,
        "https://docs.example/page",
        &forgetful
    ));
}

#[test]
fn private_screenshot_payload_returns_in_memory_data_url_without_disk_write() {
    let mut fake_png = vec![0u8; 32];
    fake_png[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
    fake_png[12..16].copy_from_slice(b"IHDR");
    fake_png[16..20].copy_from_slice(&640u32.to_be_bytes());
    fake_png[20..24].copy_from_slice(&360u32.to_be_bytes());

    let payload = super::ipc_tabs::build_cdp_screenshot_payload(
        "full",
        "aether-priv-test",
        Some(fake_png),
        false,
    );
    assert_eq!(payload["ok"], json!(true));
    assert_eq!(payload["savedPath"], json!(""));
    assert_eq!(payload["path"], json!(""));
    assert_eq!(payload["savedToDisk"], json!(false));
    assert_eq!(payload["width"], json!(640));
    assert_eq!(payload["height"], json!(360));
    assert!(payload["dataUrl"]
        .as_str()
        .unwrap_or("")
        .starts_with("data:image/png;base64,"));
}

#[test]
fn redock_workspace_resolution_enforces_is_private_parity() {
    use super::tab_transfer::resolve_redock_workspace_and_parity;
    use aether_core::models::Workspace;

    let base = default_workspaces().into_iter().next().unwrap();
    let ws_normal = Workspace {
        id: "ws-normal".into(),
        is_private: false,
        ..base.clone()
    };
    let ws_private = Workspace {
        id: "ws-priv".into(),
        is_private: true,
        ..base
    };

    // Missing private workspace picks matching is_private workspace without dropping webview
    let (ws, priv_flag, drop_wv) = resolve_redock_workspace_and_parity(
        &[ws_normal.clone(), ws_private.clone()],
        "ws-normal",
        "ws-missing",
        true,
    );
    assert_eq!(ws, "ws-priv");
    assert!(priv_flag);
    assert!(!drop_wv);

    // Missing private workspace when Window B has only normal workspace falls back and drops webview
    let (ws2, priv_flag2, drop_wv2) = resolve_redock_workspace_and_parity(
        std::slice::from_ref(&ws_normal),
        "ws-normal",
        "ws-missing",
        true,
    );
    assert_eq!(ws2, "ws-normal");
    assert!(!priv_flag2);
    assert!(drop_wv2);

    // Normal tab redocked into private-only window flips to private and drops webview
    let (ws3, priv_flag3, drop_wv3) =
        resolve_redock_workspace_and_parity(&[ws_private], "ws-priv", "ws-normal", false);
    assert_eq!(ws3, "ws-priv");
    assert!(priv_flag3);
    assert!(drop_wv3);
}

#[test]
fn open_startup_urls_filters_unsafe_or_unrecognized_args() {
    let filtered = super::session_restore::filter_startup_urls(&[
        "https://example.com/docs".into(),
        "javascript:alert(1)".into(),
        "data:text/html,<script>alert(1)</script>".into(),
        "file:///C:/Windows/System32/cmd.exe".into(),
        "aether://settings".into(),
        "   ".into(),
    ]);
    assert_eq!(
        filtered,
        vec![
            "https://example.com/docs".to_string(),
            "aether://settings".to_string(),
        ]
    );
}

#[test]
fn validate_split_pair_rejects_cross_workspace_private_mismatch_self_and_missing() {
    use super::fullscreen_split::validate_split_pair;

    let t1 = dummy_tab("t1", "ws-a", false, 1);
    let t2 = dummy_tab("t2", "ws-a", false, 2);
    let t_other_ws = dummy_tab("t3", "ws-b", false, 3);
    let mut t_priv = dummy_tab("t4", "ws-a", false, 4);
    t_priv.is_private = true;
    let mut t_priv_2 = dummy_tab("t5", "ws-a", false, 5);
    t_priv_2.is_private = true;

    let tabs = vec![t1, t2, t_other_ws, t_priv, t_priv_2];

    assert!(validate_split_pair(&tabs, "t1", "t2"));
    assert!(validate_split_pair(&tabs, "t4", "t5"));
    assert!(!validate_split_pair(&tabs, "t1", "t1"));
    assert!(validate_split_pair(&tabs, "t1", "t3"));
    assert!(!validate_split_pair(&tabs, "t1", "t4"));
    assert!(!validate_split_pair(&tabs, "t1", "missing"));
    assert!(!validate_split_pair(&tabs, "missing", "t2"));
}

#[test]
fn split_swap_keeps_active_pane_synchronized_with_active_tab() {
    use super::fullscreen_split::swap_split_panes;
    use aether_core::models::SplitViewState;

    let mut sv = SplitViewState {
        enabled: true,
        left_tab_id: Some("tab-a".into()),
        right_tab_id: Some("tab-b".into()),
        active_pane: "left".into(),
        ratio: 0.5,
        ..Default::default()
    };
    swap_split_panes(&mut sv, Some("tab-a"));
    assert_eq!(sv.left_tab_id.as_deref(), Some("tab-b"));
    assert_eq!(sv.right_tab_id.as_deref(), Some("tab-a"));
    assert_eq!(sv.active_pane, "right");

    swap_split_panes(&mut sv, Some("tab-a"));
    assert_eq!(sv.left_tab_id.as_deref(), Some("tab-a"));
    assert_eq!(sv.right_tab_id.as_deref(), Some("tab-b"));
    assert_eq!(sv.active_pane, "left");

    // Fallback flip when active_tab_id is absent
    swap_split_panes(&mut sv, None);
    assert_eq!(sv.active_pane, "right");
    swap_split_panes(&mut sv, None);
    assert_eq!(sv.active_pane, "left");
}

#[test]
fn session_restore_split_view_validates_workspace_privacy_and_clamps_ratio() {
    use super::fullscreen_split::restore_validated_split_view;
    use aether_core::models::SplitViewState;

    let t1 = dummy_tab("t1", "ws-a", false, 1);
    let t2 = dummy_tab("t2", "ws-a", false, 2);
    let t3_other = dummy_tab("t3", "ws-b", false, 3);
    let mut t4_priv = dummy_tab("t4", "ws-a", false, 4);
    t4_priv.is_private = true;
    let tabs = vec![t1, t2, t3_other, t4_priv];

    let restored = restore_validated_split_view(
        &SplitViewState {
            enabled: true,
            left_tab_id: Some("t1".into()),
            right_tab_id: Some("t2".into()),
            active_pane: "right".into(),
            ratio: 0.95,
            ..Default::default()
        },
        &tabs,
    );
    assert!(restored.enabled);
    assert_eq!(restored.left_tab_id.as_deref(), Some("t1"));
    assert_eq!(restored.right_tab_id.as_deref(), Some("t2"));
    assert_eq!(restored.active_pane, "right");
    assert!((restored.ratio - 0.8).abs() < 1e-6);

    // Cross-workspace is allowed for non-private tabs in v4
    let cross_ws = restore_validated_split_view(
        &SplitViewState {
            enabled: true,
            left_tab_id: Some("t1".into()),
            right_tab_id: Some("t3".into()),
            active_pane: "left".into(),
            ratio: 0.05,
            ..Default::default()
        },
        &tabs,
    );
    assert!(cross_ws.enabled);
    assert_eq!(cross_ws.left_tab_id.as_deref(), Some("t1"));
    assert_eq!(cross_ws.right_tab_id.as_deref(), Some("t3"));
    assert!((cross_ws.ratio - 0.2).abs() < 1e-6);

    // Private tab rejected
    let bad_priv = restore_validated_split_view(
        &SplitViewState {
            enabled: true,
            left_tab_id: Some("t1".into()),
            right_tab_id: Some("t4".into()),
            active_pane: "left".into(),
            ratio: 0.5,
            ..Default::default()
        },
        &tabs,
    );
    assert!(!bad_priv.enabled);

    // Self-split rejected
    let bad_self = restore_validated_split_view(
        &SplitViewState {
            enabled: true,
            left_tab_id: Some("t1".into()),
            right_tab_id: Some("t1".into()),
            active_pane: "left".into(),
            ratio: 0.5,
            ..Default::default()
        },
        &tabs,
    );
    assert!(!bad_self.enabled);
}

#[test]
fn global_shield_enabled_hint_is_driven_solely_by_config_not_cosmetic_scripts() {
    use crate::webview2_hooks::resource_filter::{set_shield_enabled_hint, shield_enabled_hint};

    let cfg = ShieldConfig {
        enabled: true,
        custom_whitelist: vec!["whitelisted.example".into()],
        ..Default::default()
    };
    let shield = ShieldEngine::new(cfg);

    set_shield_enabled_hint(shield.config().enabled);
    assert!(shield_enabled_hint());
    // Whitelisted site returns empty cosmetic script, yet global Shield remains enabled.
    assert!(shield
        .cosmetic_script("https://whitelisted.example/")
        .is_empty());
    assert!(shield_enabled_hint());

    set_shield_enabled_hint(false);
    assert!(!shield_enabled_hint());
    // Restore default true so parallel tests in same process see enabled Shield.
    set_shield_enabled_hint(true);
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
    use super::tab_suspension::{should_apply_low_memory_target, should_run_aggressive_gc};
    use aether_core::models::{EcoMode, EcoPolicy};

    let mut policy = EcoPolicy::for_mode(EcoMode::Balanced);
    assert!(!policy.memory_usage_target_low);
    assert!(!policy.aggressive_gc);
    assert!(!should_apply_low_memory_target(&policy));
    assert!(!should_run_aggressive_gc(&policy, 0, 60_000, true));

    policy.aggressive_gc = true;
    assert!(should_apply_low_memory_target(&policy));
    assert!(!should_run_aggressive_gc(&policy, 10_000, 39_999, true));
    assert!(!should_run_aggressive_gc(&policy, 10_000, 40_000, false));
    assert!(should_run_aggressive_gc(&policy, 10_000, 40_000, true));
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
    use super::shortcuts_handler::shortcut_requires_chrome_focus;

    assert!(shortcut_requires_chrome_focus("privacy.shieldPanel"));
    assert!(shortcut_requires_chrome_focus("security.shieldPopover"));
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
    use super::telemetry_worker::aggregate_tab_process_metrics;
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
fn ai_list_models_validates_loopback_http_and_public_https_endpoints() {
    use super::ipc_media_ai::validate_ollama_list_models_endpoint;

    assert_eq!(
        validate_ollama_list_models_endpoint("").unwrap(),
        "http://127.0.0.1:11434"
    );
    assert!(validate_ollama_list_models_endpoint("http://127.0.0.1:11434").is_ok());
    assert!(validate_ollama_list_models_endpoint("http://localhost:11434").is_ok());
    assert!(validate_ollama_list_models_endpoint("http://[::1]:11434").is_ok());
    assert!(validate_ollama_list_models_endpoint("https://ollama.example.com").is_ok());

    // Non-loopback http:// and private/internal/metadata https:// rejected
    assert!(validate_ollama_list_models_endpoint("http://192.168.1.50:11434").is_err());
    assert!(validate_ollama_list_models_endpoint("http://ollama.example.com:11434").is_err());
    assert!(validate_ollama_list_models_endpoint("https://10.0.0.5:11434").is_err());
    assert!(validate_ollama_list_models_endpoint("https://169.254.169.254/latest").is_err());
    assert!(validate_ollama_list_models_endpoint("https://metadata.google.internal").is_err());

    // Credentials, query, fragment, and non-HTTP schemes rejected
    assert!(validate_ollama_list_models_endpoint("http://user:pass@localhost:11434").is_err());
    assert!(validate_ollama_list_models_endpoint("http://localhost:11434?x=1").is_err());
    assert!(validate_ollama_list_models_endpoint("http://localhost:11434#frag").is_err());
    assert!(validate_ollama_list_models_endpoint("file:///C:/Windows/win.ini").is_err());
}

#[test]
fn media_control_never_fabricates_paused_state_without_known_media() {
    use super::ipc_media_ai::should_update_media_paused;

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
fn set_site_override_normalizes_host_before_merging_and_storing() {
    use super::ipc_security::parse_site_override_payload;
    use aether_core::models::SiteShieldOverride;

    let mut existing = SiteShieldOverride::for_host("example.com");
    existing.block_ads = false;

    let (norm_host, parsed) = parse_site_override_payload(
        "HTTPS://Example.COM./login?q=1",
        Some(&existing),
        Some(&json!({ "blockScripts": true })),
    )
    .expect("valid host should normalize and merge");

    assert_eq!(norm_host, "example.com");
    let ov = parsed.expect("override payload present");
    assert_eq!(ov.host, "example.com");
    assert!(!ov.block_ads);
    assert!(ov.block_scripts);

    let (del_host, del_ov) =
        parse_site_override_payload("https://Example.COM.", None, None).unwrap();
    assert_eq!(del_host, "example.com");
    assert!(del_ov.is_none());

    assert!(parse_site_override_payload("   ", None, None).is_err());
}

#[test]
fn tab_transfer_preserves_nav_history_and_bounds_side_table_to_32() {
    use super::tab_transfer::{stash_nav_history, take_nav_history};
    use super::TabNavStack;

    let tid = format!("transfer-test-{}", Uuid::new_v4());
    let mut stack = TabNavStack::default();
    stack.record_navigation(&tid, "https://one.example".into(), "One".into(), None, 1);
    stack.record_navigation(&tid, "https://two.example".into(), "Two".into(), None, 2);
    stack.step_back();

    stash_nav_history(&tid, stack);
    let restored = take_nav_history(&tid).expect("stashed TabNavStack should be restored");
    assert_eq!(restored.entries_for_dir("forward").len(), 1);
    assert_eq!(
        restored.entries_for_dir("forward")[0].url,
        "https://two.example"
    );
    assert!(take_nav_history(&tid).is_none());

    // Stashing >32 entries stays bounded to 32 without panicking or growing unbounded.
    let prefix = format!("bound-{}", Uuid::new_v4());
    let mut ids = Vec::new();
    for i in 0..40usize {
        let id = format!("{prefix}-{i}");
        stash_nav_history(&id, TabNavStack::default());
        ids.push(id);
    }
    let remaining = ids
        .iter()
        .filter(|id| take_nav_history(id).is_some())
        .count();
    assert!(remaining <= 32, "expected <= 32 entries, got {remaining}");
}

fn make_headless_test_event_loop() -> tao::event_loop::EventLoop<crate::events::UserEvent> {
    let mut builder =
        tao::event_loop::EventLoopBuilder::<crate::events::UserEvent>::with_user_event();
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::EventLoopBuilderExtWindows;
        builder.with_any_thread(true);
    }
    builder.build()
}

#[test]
fn headless_snapshot_bootstrap_matches_individual_ipcs_and_inline_autofill() {
    use super::{BrowserEngine, IpcReply};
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
fn tab_pid_cache_enables_eco_qos_and_background_trim_without_telemetry_and_clears_on_resume() {
    use super::process_attribution::TabPidCache;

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
    use super::tab_suspension::select_bg_gc_targets;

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
    use super::telemetry_worker::{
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

#[test]
fn window_state_resize_throttle_and_spare_tab_warming_guards_work() {
    use super::layout_chrome::{should_emit_window_state_now, WINDOW_STATE_RESIZE_THROTTLE};
    use super::tab_webview_factory::should_warm_spare_tab;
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

#[test]
fn vault_password_rotation_runs_off_lock_and_preserves_unlocked_state() {
    use super::ipc_vault::rotate_master_password_off_lock;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    let temp_dir = std::env::temp_dir().join(format!("aether-vault-rot-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let vault_path = temp_dir.join("vault.enc.json");

    let mut initial = aether_vault::PasswordVault::new(vault_path.clone());
    initial.setup("OldMasterPass!123").unwrap();
    assert!(initial.is_unlocked());

    let vault = Arc::new(Mutex::new(initial));
    let kdf_lock = Arc::new(Mutex::new(()));
    let write_gen = Arc::new(AtomicU64::new(0));
    let in_flight = Arc::new(AtomicBool::new(false));

    // Wrong current password fails cleanly and resets in_flight.
    let (bad_res, _) = rotate_master_password_off_lock(
        &vault,
        &kdf_lock,
        &write_gen,
        &in_flight,
        "WrongPassword!999",
        "NewMasterPass!456",
    );
    assert!(bad_res.is_err());
    assert!(!in_flight.load(Ordering::Acquire));
    assert_eq!(write_gen.load(Ordering::Acquire), 0);

    // Valid password rotation runs off vault.lock() and preserves unlocked state.
    let v_bg = Arc::clone(&vault);
    let k_bg = Arc::clone(&kdf_lock);
    let g_bg = Arc::clone(&write_gen);
    let f_bg = Arc::clone(&in_flight);
    let handle = std::thread::spawn(move || {
        rotate_master_password_off_lock(
            &v_bg,
            &k_bg,
            &g_bg,
            &f_bg,
            "OldMasterPass!123",
            "NewMasterPass!456",
        )
    });

    // While scrypt is running, vault.lock() must remain acquirable by readers/UI.
    let mut unlocked_read_succeeded = false;
    for _ in 0..50 {
        if let Ok(guard) = vault.try_lock() {
            let _ = guard.status();
            unlocked_read_succeeded = true;
            if in_flight.load(Ordering::Acquire) {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let (ok_res, status) = handle.join().expect("rotation worker finished");
    assert!(ok_res.is_ok(), "rotation should succeed: {ok_res:?}");
    assert!(unlocked_read_succeeded);
    assert!(
        status.unlocked,
        "unlocked vault must remain unlocked after rotation"
    );
    assert!(!in_flight.load(Ordering::Acquire));
    assert_eq!(write_gen.load(Ordering::Acquire), 1);

    // Fresh instance loaded from disk unlocks with new password and rejects old password.
    let mut reopened = aether_vault::PasswordVault::new(vault_path);
    assert!(!reopened.unlock("OldMasterPass!123").unwrap());
    assert!(reopened.unlock("NewMasterPass!456").unwrap());

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn select_next_tab_on_close_follows_sibling_opener_history_and_neighbor_priorities() {
    let ws = "ws-default";

    // Priority 1: Closing a child tab with a next sibling sharing the same opener picks that sibling.
    let mut opener = dummy_tab("opener", ws, false, 100);
    let mut child1 = dummy_tab("child-1", ws, false, 200);
    child1.parent_tab_id = Some("opener".into());
    let mut child2 = dummy_tab("child-2", ws, false, 300);
    child2.parent_tab_id = Some("opener".into());
    let unrelated = dummy_tab("unrelated", ws, false, 400);
    let other_ws = dummy_tab("other-ws", "ws-other", false, 999);

    let remaining_p1 = vec![
        opener.clone(),
        other_ws.clone(),
        child2.clone(),
        unrelated.clone(),
    ];
    assert_eq!(
        select_next_tab_on_close(&remaining_p1, 1, &child1, &["unrelated".into()]).as_deref(),
        Some("child-2")
    );

    // Priority 2: Closing the last child returns to its opener in the same workspace, even when a right neighbor exists.
    let remaining_p2 = vec![opener.clone(), unrelated.clone()];
    assert_eq!(
        select_next_tab_on_close(&remaining_p2, 1, &child2, &["unrelated".into()]).as_deref(),
        Some("opener")
    );

    // Priority 2b: If opener was closed or moved to another workspace, fall through to Priority 3 (history).
    opener.workspace_id = "ws-other".into();
    let remaining_p2_missing = vec![opener, unrelated.clone(), dummy_tab("older", ws, false, 50)];
    assert_eq!(
        select_next_tab_on_close(
            &remaining_p2_missing,
            1,
            &child2,
            &["older".into(), "unrelated".into()]
        )
        .as_deref(),
        Some("unrelated")
    );

    // Priority 3a: Activation history picks the most recently active surviving tab in the same workspace
    // (skipping cross-workspace and already-closed entries).
    let t1 = dummy_tab("t1", ws, false, 500);
    let t2 = dummy_tab("t2", ws, false, 100);
    let t3_closing = dummy_tab("t3", ws, false, 900);
    let t4_other_ws = dummy_tab("t4-ws2", "ws-other", false, 1000);
    let remaining_p3 = vec![t1.clone(), t2.clone(), t4_other_ws];
    let history = vec![
        "t1".into(),
        "t2".into(),
        "t4-ws2".into(),
        "t3".into(), // already closed, not in remaining_p3
    ];
    assert_eq!(
        select_next_tab_on_close(&remaining_p3, 2, &t3_closing, &history).as_deref(),
        Some("t2")
    );

    // Priority 3b: Empty activation history falls back to max non-zero last_active_at in same workspace.
    assert_eq!(
        select_next_tab_on_close(&remaining_p3, 2, &t3_closing, &[]).as_deref(),
        Some("t1")
    );

    // Priority 4: Empty history and zero last_active_at falls back to right-then-left neighbor in workspace.
    let z1 = dummy_tab("z1", ws, false, 0);
    let z2_closing = dummy_tab("z2", ws, false, 0);
    let z3 = dummy_tab("z3", ws, false, 0);
    let remaining_p4_mid = vec![z1.clone(), z3];
    assert_eq!(
        select_next_tab_on_close(&remaining_p4_mid, 1, &z2_closing, &[]).as_deref(),
        Some("z3")
    );
    let remaining_p4_end = vec![z1, z2_closing.clone()];
    assert_eq!(
        select_next_tab_on_close(&remaining_p4_end, 2, &z2_closing, &[]).as_deref(),
        Some("z2")
    );
}

#[test]
fn tab_activation_history_deduplicates_prunes_and_child_tabs_insert_next_to_opener() {
    let mut history = Vec::new();
    record_tab_activation_in_history(&mut history, "t1");
    record_tab_activation_in_history(&mut history, "t2");
    record_tab_activation_in_history(&mut history, "t1");
    assert_eq!(history, vec!["t2".to_string(), "t1".to_string()]);

    let mut opener = dummy_tab("t1", "ws-default", false, 10);
    let tail = dummy_tab("t3", "ws-default", false, 20);
    let mut child1 = dummy_tab("c1", "ws-default", false, 30);
    child1.parent_tab_id = Some("t1".into());
    opener.is_pinned = false;

    let mut tabs = vec![opener, tail];
    let idx1 = compute_tab_insert_index(&tabs, "ws-default", false, Some("t1"));
    assert_eq!(idx1, 1);
    tabs.insert(idx1, child1);

    let idx2 = compute_tab_insert_index(&tabs, "ws-default", false, Some("t1"));
    assert_eq!(idx2, 2);

    prune_tab_activation_history(&mut history, &tabs);
    assert_eq!(history, vec!["t1".to_string()]);
}
