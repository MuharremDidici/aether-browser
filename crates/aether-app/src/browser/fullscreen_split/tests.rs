//! Unit tests for fullscreen state transitions and Split View validation/fallback logic.

use super::fullscreen::{FullscreenTransitionAction, FullscreenTransitionState};
use super::split_logic::{
    is_split_visible_for_active_tab, resolve_split_fallback_right_with_history,
    restore_validated_split_view, validate_split_panes,
};
use aether_core::models::{SplitLayoutPreset, SplitPaneSlot, SplitViewState, Tab};

#[test]
fn maximized_to_html_fullscreen_to_exit_restores_maximized() {
    let mut st = FullscreenTransitionState::default();
    assert_eq!(
        st.enter_html(true),
        FullscreenTransitionAction::EnterBorderless
    );
    assert!(st.html_fullscreen);
    assert!(!st.f11_fullscreen);
    assert!(st.was_maximized_before_fullscreen);

    assert_eq!(
        st.exit_html(),
        FullscreenTransitionAction::ExitBorderless {
            restore_maximized: true
        }
    );
    assert!(!st.html_fullscreen);
    assert!(!st.was_maximized_before_fullscreen);
}

#[test]
fn maximized_to_f11_to_html_fs_to_exit_html_to_exit_f11_preserves_maximized() {
    let mut st = FullscreenTransitionState::default();

    // 1. Maximized -> F11
    let (exit_doc, action) = st.toggle(true, false);
    assert!(!exit_doc);
    assert_eq!(action, FullscreenTransitionAction::EnterBorderless);
    assert!(st.f11_fullscreen);
    assert!(st.was_maximized_before_fullscreen);

    // 2. F11 (where Win32 stripped WS_MAXIMIZE so currently_maximized == false) -> HTML5 fullscreen
    // MUST NOT overwrite was_maximized_before_fullscreen!
    assert_eq!(
        st.enter_html(false),
        FullscreenTransitionAction::EnterBorderless
    );
    assert!(st.html_fullscreen);
    assert!(st.f11_fullscreen);
    assert!(st.was_maximized_before_fullscreen);

    // 3. Exit HTML5 fullscreen while F11 is still active -> stays borderless fullscreen
    assert_eq!(st.exit_html(), FullscreenTransitionAction::None);
    assert!(!st.html_fullscreen);
    assert!(st.f11_fullscreen);
    assert!(st.was_maximized_before_fullscreen);

    // 4. Exit F11 -> restores maximized
    let (exit_doc2, action2) = st.toggle(false, true);
    assert!(!exit_doc2);
    assert_eq!(
        action2,
        FullscreenTransitionAction::ExitBorderless {
            restore_maximized: true
        }
    );
    assert!(!st.f11_fullscreen);
    assert!(!st.html_fullscreen);
    assert!(!st.was_maximized_before_fullscreen);
}

#[test]
fn toggle_from_combined_f11_and_html_fullscreen_exits_once() {
    let mut st = FullscreenTransitionState {
        html_fullscreen: true,
        f11_fullscreen: true,
        was_maximized_before_fullscreen: true,
    };
    let (exit_doc, action) = st.toggle(false, true);
    assert!(exit_doc);
    assert_eq!(
        action,
        FullscreenTransitionAction::ExitBorderless {
            restore_maximized: true
        }
    );
    assert!(!st.html_fullscreen);
    assert!(!st.f11_fullscreen);
    assert!(!st.was_maximized_before_fullscreen);
}

#[test]
fn unmaximized_window_does_not_restore_maximized_on_exit() {
    let mut st = FullscreenTransitionState::default();
    assert_eq!(
        st.enter_html(false),
        FullscreenTransitionAction::EnterBorderless
    );
    assert_eq!(
        st.exit_html(),
        FullscreenTransitionAction::ExitBorderless {
            restore_maximized: false
        }
    );
}

#[test]
fn validate_split_panes_allows_cross_workspace_and_rejects_mixed_privacy() {
    let make_tab = |id: &str, ws: &str, is_private: bool| Tab {
        id: id.into(),
        url: "https://example.com".into(),
        title: id.into(),
        favicon: String::new(),
        can_go_back: false,
        can_go_forward: false,
        is_loading: false,
        is_pinned: false,
        is_hibernated: false,
        is_audible: false,
        is_muted: false,
        is_private,
        group_id: None,
        workspace_id: ws.into(),
        memory_kb: 0,
        cpu_percent: 0.0,
        last_active_at: 1,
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
        last_touched_at: 1,
    };

    let tabs = vec![
        make_tab("t1", "ws-a", false),
        make_tab("t2", "ws-b", false),
        make_tab("t3", "ws-c", false),
        make_tab("t4", "ws-d", false),
        make_tab("t5", "ws-e", false),
        make_tab("tp", "ws-a", true),
    ];

    assert!(validate_split_panes(
        &tabs,
        &["t1".into(), "t2".into(), "t3".into(), "t4".into()]
    ));
    assert!(!validate_split_panes(
        &tabs,
        &[
            "t1".into(),
            "t2".into(),
            "t3".into(),
            "t4".into(),
            "t5".into()
        ]
    ));
    assert!(!validate_split_panes(&tabs, &["t1".into(), "tp".into()]));

    let restored = restore_validated_split_view(
        &SplitViewState {
            enabled: true,
            left_tab_id: Some("t1".into()),
            right_tab_id: Some("t2".into()),
            active_pane: "left".into(),
            ratio: 0.6,
            layout: SplitLayoutPreset::Grid4,
            panes: vec![
                SplitPaneSlot {
                    tab_id: Some("t1".into()),
                    workspace_id: Some("ws-a".into()),
                },
                SplitPaneSlot {
                    tab_id: Some("t2".into()),
                    workspace_id: Some("ws-b".into()),
                },
                SplitPaneSlot {
                    tab_id: Some("t3".into()),
                    workspace_id: Some("ws-c".into()),
                },
                SplitPaneSlot {
                    tab_id: Some("t4".into()),
                    workspace_id: Some("ws-d".into()),
                },
            ],
            active_pane_index: 2,
            secondary_ratio: 0.4,
            cross_ratio: 0.7,
        },
        &tabs,
    );
    assert!(restored.enabled);
    assert_eq!(restored.layout, SplitLayoutPreset::Grid4);
    assert_eq!(restored.panes.len(), 4);
    assert_eq!(restored.active_pane_index, 2);
}

#[test]
fn resolve_split_fallback_prefers_mru_or_neighbor_and_visibility_gates_on_active_tab() {
    let make_tab = |id: &str, last_active_at: u64| Tab {
        id: id.into(),
        url: "https://example.com".into(),
        title: id.into(),
        favicon: String::new(),
        can_go_back: false,
        can_go_forward: false,
        is_loading: false,
        is_pinned: false,
        is_hibernated: false,
        is_audible: false,
        is_muted: false,
        is_private: false,
        group_id: None,
        workspace_id: "ws-default".into(),
        memory_kb: 0,
        cpu_percent: 0.0,
        last_active_at,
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
    };

    let tabs = vec![
        make_tab("t1", 10),
        make_tab("t2", 20),
        make_tab("t3", 30),
        make_tab("t4", 40),
    ];

    // Prefers most-recent activation history (t3) rather than blind index 0 (t1).
    let history = vec!["t1".into(), "t3".into(), "t2".into()];
    let (_, _, picked) =
        resolve_split_fallback_right_with_history(&tabs, Some("t2"), "ws-default", &history);
    assert_eq!(picked.as_deref(), Some("t3"));

    // With empty history and zero timestamps, prefers immediate right neighbor (t3), then left (t1).
    let flat_tabs = vec![make_tab("t1", 0), make_tab("t2", 0), make_tab("t3", 0)];
    let (_, _, neighbor_right) =
        resolve_split_fallback_right_with_history(&flat_tabs, Some("t2"), "ws-default", &[]);
    assert_eq!(neighbor_right.as_deref(), Some("t3"));
    let (_, _, neighbor_left) =
        resolve_split_fallback_right_with_history(&flat_tabs, Some("t3"), "ws-default", &[]);
    assert_eq!(neighbor_left.as_deref(), Some("t2"));

    // Single tab returns None so caller creates a clean New Tab.
    let single = vec![make_tab("only", 1)];
    let (_, _, none_pick) =
        resolve_split_fallback_right_with_history(&single, Some("only"), "ws-default", &[]);
    assert_eq!(none_pick, None);

    // Visibility requires active tab to be inside the split pane list.
    let panes = vec!["t1".into(), "t2".into()];
    assert!(is_split_visible_for_active_tab(true, &panes, Some("t1")));
    assert!(is_split_visible_for_active_tab(true, &panes, Some("t2")));
    assert!(!is_split_visible_for_active_tab(true, &panes, Some("t3")));
    assert!(!is_split_visible_for_active_tab(false, &panes, Some("t1")));
}
