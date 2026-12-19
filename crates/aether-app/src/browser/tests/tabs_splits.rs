//! Tab lifecycle, ordering, transfer, redock, activation history, and split-view tests.

use super::super::{
    close_tabs_to_right_in_list, compute_tab_insert_index, prune_tab_activation_history,
    record_tab_activation_in_history, resolve_split_fallback_right, select_next_tab_on_close,
    stamp_outgoing_active_tab,
};
use super::helpers::dummy_tab;
use aether_core::models::default_workspaces;
use uuid::Uuid;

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
fn select_next_tab_in_workspace_isolates_containers_and_prefers_adjacent() {
    use super::super::select_next_tab_in_workspace;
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
    use super::super::{reorder_tab_in_list, toggle_pin_and_reposition};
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
    use super::super::{validate_reusable_private_profile_dir, DetachedWindowPayload};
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

    super::super::tab_lifecycle::prepare_adopted_live_tab(&mut tab, 999);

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
    assert_eq!(
        super::super::compute_redock_insert_index(&tabs, "ws-a", 0.0),
        1
    );
    // Ratio 1.0 appends after the last ws-a unpinned tab (index 4).
    assert_eq!(
        super::super::compute_redock_insert_index(&tabs, "ws-a", 1.0),
        4
    );
    // Ratio 0.5 selects the second unpinned ws-a tab (index 3), skipping ws-b.
    assert_eq!(
        super::super::compute_redock_insert_index(&tabs, "ws-a", 0.5),
        3
    );
    // Workspace with only pinned tabs falls back directly after its last pinned tab.
    let mut pinned_only_b = dummy_tab("pb", "ws-pinned-only", true, 5);
    pinned_only_b.is_pinned = true;
    let with_pinned_ws = vec![tabs[0].clone(), pinned_only_b, tabs[1].clone()];
    assert_eq!(
        super::super::compute_redock_insert_index(&with_pinned_ws, "ws-pinned-only", 0.5),
        2
    );
    // Target workspace with no tabs falls back to tabs.len().
    assert_eq!(
        super::super::compute_redock_insert_index(&tabs, "ws-empty", 0.5),
        4
    );
}

#[test]
fn redock_workspace_resolution_enforces_is_private_parity() {
    use super::super::tab_transfer::resolve_redock_workspace_and_parity;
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
fn validate_split_pair_rejects_cross_workspace_private_mismatch_self_and_missing() {
    use super::super::fullscreen_split::validate_split_pair;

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
    use super::super::fullscreen_split::swap_split_panes;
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
    use super::super::fullscreen_split::restore_validated_split_view;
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
fn tab_transfer_preserves_nav_history_and_bounds_side_table_to_32() {
    use super::super::tab_transfer::{stash_nav_history, take_nav_history};
    use super::super::TabNavStack;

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
