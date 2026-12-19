//! Unit tests for tab reordering, view-source validation, batch-close selection, zoom parsing, and pending history cleanup.

use super::helpers::{
    build_view_source_url, clear_pending_history_tab, extract_error_page_retry_url,
    normalize_zoom_origin, parse_tab_ids_arg, parse_toggle_devtools_tab_id, parse_zoom_set_args,
    reorder_tab_in_list, select_next_active_tab_after_batch_close, PENDING_HISTORY_TABS,
};
use aether_core::models::Tab;
use serde_json::json;

fn mk_tab(id: &str, ws: &str, pinned: bool, suspended: bool) -> Tab {
    Tab {
        id: id.into(),
        url: format!("https://{id}.example.com"),
        title: id.into(),
        favicon: String::new(),
        workspace_id: ws.into(),
        group_id: None,
        island_id: None,
        is_pinned: pinned,
        is_private: ws == "ws-private",
        is_loading: false,
        is_audible: false,
        is_muted: false,
        is_pip: false,
        is_hibernated: suspended,
        is_suspended: suspended,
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
    }
}

#[test]
fn reorder_numeric_index_respects_pinned_and_workspace_boundaries() {
    let mut tabs = vec![
        mk_tab("p1", "ws-1", true, false),
        mk_tab("u1", "ws-1", false, false),
        mk_tab("u2", "ws-1", false, false),
        mk_tab("w2", "ws-2", false, false),
    ];

    // Trying to move unpinned u2 to index 0 must stop after pinned p1 (index 1).
    assert!(reorder_tab_in_list(&mut tabs, "u2", Err(0), false));
    let ids: Vec<&str> = tabs.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["p1", "u2", "u1", "w2"]);

    // Trying to move u2 past the end into ws-2 must stay before w2.
    assert!(reorder_tab_in_list(&mut tabs, "u2", Err(99), false));
    let ids2: Vec<&str> = tabs.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids2, vec!["p1", "u1", "u2", "w2"]);

    // Cross-workspace or cross-pin string target must be rejected.
    assert!(!reorder_tab_in_list(&mut tabs, "u1", Ok("w2"), false));
    assert!(!reorder_tab_in_list(&mut tabs, "u1", Ok("p1"), false));
}

#[test]
fn view_source_blocks_double_prefix_and_internal_urls() {
    assert_eq!(
        build_view_source_url("https://example.com/a"),
        Some("view-source:https://example.com/a".into())
    );
    assert_eq!(
        build_view_source_url("view-source:https://example.com"),
        None
    );
    assert_eq!(
        build_view_source_url("VIEW-SOURCE:https://example.com"),
        None
    );
    assert_eq!(build_view_source_url("aether://settings"), None);
}

#[test]
fn batch_close_prefers_awake_neighbor_before_hibernated_tab() {
    let mut hib_only = mk_tab("hib_flag", "ws-1", false, false);
    hib_only.is_hibernated = true;
    let surviving = vec![
        mk_tab("susp", "ws-1", false, true),
        hib_only,
        mk_tab("awake", "ws-1", false, false),
        mk_tab("other_ws", "ws-2", false, false),
    ];
    assert_eq!(
        select_next_active_tab_after_batch_close(&surviving, "ws-1", Some(0)),
        Some("awake".into())
    );
}

#[test]
fn extract_error_page_retry_url_extracts_original_target_and_skips_loop() {
    assert_eq!(
        extract_error_page_retry_url(
            "aether://error?url=https%3A%2F%2Fexample.com%2Fa%3Fb%3D1&kind=net&code=ERR"
        ),
        Some("https://example.com/a?b=1".into())
    );
    assert_eq!(
        extract_error_page_retry_url("aether://error?url=aether%3A%2F%2Ferror%3Fx%3D1&kind=net"),
        None
    );
    assert_eq!(extract_error_page_retry_url("https://example.com"), None);
}

#[test]
fn parse_tab_ids_and_zoom_args_handle_arrays_and_objects() {
    assert_eq!(
        parse_tab_ids_arg(&[json!(["t1", " t2 ", ""])]),
        vec!["t1".to_string(), "t2".to_string()]
    );
    assert_eq!(
        parse_tab_ids_arg(&[json!({ "tabIds": ["t3"] })]),
        vec!["t3".to_string()]
    );
    assert_eq!(
        parse_zoom_set_args(&[json!({ "origin": "https://example.com/foo", "factor": 5.0 })])
            .unwrap(),
        ("https://example.com/foo".into(), 3.0)
    );
    assert_eq!(
        normalize_zoom_origin("https://example.com:8443/path").unwrap(),
        "https://example.com:8443"
    );
}

#[test]
fn clear_pending_history_tab_removes_stale_entry_on_close() {
    PENDING_HISTORY_TABS.with(|cell| {
        let mut map = cell.borrow_mut();
        map.insert("tab-leak-test".into(), "https://example.com".into());
    });
    clear_pending_history_tab("tab-leak-test");
    PENDING_HISTORY_TABS.with(|cell| {
        assert!(!cell.borrow().contains_key("tab-leak-test"));
    });
}

#[test]
fn toggle_devtools_tab_id_supports_string_object_and_active_fallback() {
    assert_eq!(
        parse_toggle_devtools_tab_id(&[json!("t-1")], Some("t-active")),
        "t-1"
    );
    assert_eq!(
        parse_toggle_devtools_tab_id(&[json!({ "tabId": "t-2" })], Some("t-active")),
        "t-2"
    );
    assert_eq!(
        parse_toggle_devtools_tab_id(&[], Some("t-active")),
        "t-active"
    );
    assert_eq!(
        parse_toggle_devtools_tab_id(&[json!({ "tabId": "  " })], Some("t-active")),
        "t-active"
    );
}
