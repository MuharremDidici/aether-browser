use super::super::partition_profile_dir;
use super::helpers::{
    parse_workspace_switch_args, redact_tabs_for_locked_workspaces,
    safely_delete_workspace_profile_dir,
};
use aether_core::models::Tab;
use serde_json::json;
use std::collections::HashSet;
use uuid::Uuid;

#[test]
fn parse_workspace_switch_args_accepts_positional_and_object_target_tab() {
    assert_eq!(
        parse_workspace_switch_args(&[json!("ws-work")]),
        ("ws-work".into(), None)
    );
    assert_eq!(
        parse_workspace_switch_args(&[json!("ws-work"), json!("tab-42")]),
        ("ws-work".into(), Some("tab-42".into()))
    );
    assert_eq!(
        parse_workspace_switch_args(&[json!("ws-work"), json!("   ")]),
        ("ws-work".into(), None)
    );
    assert_eq!(
        parse_workspace_switch_args(&[json!({
            "workspaceId": "ws-research",
            "targetTabId": "tab-99"
        })]),
        ("ws-research".into(), Some("tab-99".into()))
    );
}

#[test]
fn safely_delete_workspace_profile_dir_enforces_profiles_boundary() {
    let root = std::env::temp_dir().join(format!("aether-ws-del-{}", Uuid::new_v4()));
    let default_prof = root.join("WebView2Profile");
    let work_prof = partition_profile_dir(&root, "persist:ws-work");
    let sibling_prof = partition_profile_dir(&root, "persist:ws-other");

    std::fs::create_dir_all(default_prof.join("EBWebView")).unwrap();
    std::fs::create_dir_all(work_prof.join("EBWebView")).unwrap();
    std::fs::create_dir_all(sibling_prof.join("EBWebView")).unwrap();

    // Default/private partitions must never be deleted
    assert!(!safely_delete_workspace_profile_dir(
        &root,
        "persist:personal"
    ));
    assert!(!safely_delete_workspace_profile_dir(
        &root,
        "persist:ws-default"
    ));
    assert!(!safely_delete_workspace_profile_dir(
        &root,
        "private:ephemeral"
    ));
    assert!(!safely_delete_workspace_profile_dir(
        &root,
        "private:ws-123"
    ));
    assert!(default_prof.exists());

    // Valid custom workspace profile inside Profiles/ is deleted, sibling untouched
    assert!(safely_delete_workspace_profile_dir(
        &root,
        "persist:ws-work"
    ));
    assert!(!work_prof.exists());
    assert!(sibling_prof.exists());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn biometric_locked_workspace_strictly_redacts_tab_ipc_metadata() {
    let unlocked = Tab {
        id: "t-open".into(),
        url: "https://public.example/article".into(),
        title: "Public Article".into(),
        favicon: "https://public.example/fav.ico".into(),
        can_go_back: false,
        can_go_forward: false,
        is_loading: false,
        is_pinned: false,
        is_hibernated: false,
        is_audible: false,
        is_muted: false,
        is_private: false,
        group_id: None,
        workspace_id: "ws-open".into(),
        memory_kb: 0,
        cpu_percent: 0.0,
        last_active_at: 10,
        zoom_factor: 1.0,
        scroll_y: None,
        blocked_count: None,
        parent_tab_id: None,
        island_id: None,
        is_suspended: false,
        media_paused: false,
        is_pip: false,
        thumbnail_url: Some("aether-chrome://localhost/thumb/t-open".into()),
        pin_tier: "none".into(),
        essential_container_id: None,
        folder_id: None,
        last_touched_at: 10,
    };
    let mut locked = unlocked.clone();
    locked.id = "t-secret".into();
    locked.workspace_id = "ws-locked".into();
    locked.url = "https://bank.secret/account?token=123".into();
    locked.title = "Secret Account Statement".into();
    locked.favicon = "https://bank.secret/fav.ico".into();
    locked.thumbnail_url = Some("aether-chrome://localhost/thumb/t-secret".into());

    let locked_set: HashSet<&str> = ["ws-locked"].into_iter().collect();
    let redacted = redact_tabs_for_locked_workspaces(&[unlocked.clone(), locked], &locked_set);
    assert_eq!(redacted[0].title, "Public Article");
    assert_eq!(redacted[0].url, "https://public.example/article");
    assert!(redacted[0].thumbnail_url.is_some());

    assert_eq!(redacted[1].title, "Locked Space");
    assert_eq!(redacted[1].url, "about:blank");
    assert!(redacted[1].favicon.is_empty());
    assert!(redacted[1].thumbnail_url.is_none());
}
