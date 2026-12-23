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

#[test]
fn bypass_for_test_is_strictly_ignored_in_non_test_builds() {
    let payload = json!({ "workspaceId": "ws-secret", "bypassForTest": true });
    let obj = payload.as_object();
    assert!(!super::handlers_lock_routing::parse_bypass_for_test(
        obj, false
    ));
    assert!(super::handlers_lock_routing::parse_bypass_for_test(
        obj, true
    ));
    let no_flag = json!({ "workspaceId": "ws-secret" });
    assert!(!super::handlers_lock_routing::parse_bypass_for_test(
        no_flag.as_object(),
        true
    ));
    assert!(!super::handlers_lock_routing::parse_bypass_for_test(
        None, true
    ));
}

#[test]
fn biometric_unavailable_fails_closed_without_verified_vault_password() {
    use super::handlers_lock_routing::{
        resolve_workspace_unlock_outcome, BIOMETRIC_UNAVAILABLE_ERR,
    };
    use aether_platform::BiometricOutcome;

    assert_eq!(
        resolve_workspace_unlock_outcome(BiometricOutcome::Verified, None, |_| {
            panic!("vault verifier must not run when biometric succeeds")
        }),
        Ok("verified")
    );

    // Unavailable without password fails closed with clear error
    assert_eq!(
        resolve_workspace_unlock_outcome(BiometricOutcome::Unavailable, None, |_| {
            panic!("vault verifier must not run without masterPassword")
        }),
        Err(BIOMETRIC_UNAVAILABLE_ERR.to_string())
    );

    // Unavailable with empty password fails closed
    assert_eq!(
        resolve_workspace_unlock_outcome(BiometricOutcome::Unavailable, Some(""), |_| {
            panic!("vault verifier must not run for empty masterPassword")
        }),
        Err(BIOMETRIC_UNAVAILABLE_ERR.to_string())
    );

    // Unavailable with wrong password fails closed
    assert!(resolve_workspace_unlock_outcome(
        BiometricOutcome::Unavailable,
        Some("wrong-pass"),
        |_| Ok(false)
    )
    .unwrap_err()
    .contains("Invalid Vault master password"));

    // Unavailable with vault error (e.g. lockout) fails closed
    assert!(resolve_workspace_unlock_outcome(
        BiometricOutcome::Unavailable,
        Some("any-pass"),
        |_| Err("Vault temporarily locked out".to_string())
    )
    .unwrap_err()
    .contains("Vault temporarily locked out"));

    // Unavailable with verified master password unlocks with vault-password-fallback
    assert_eq!(
        resolve_workspace_unlock_outcome(
            BiometricOutcome::Unavailable,
            Some("correct-horse-battery"),
            |pw| Ok(pw == "correct-horse-battery")
        ),
        Ok("vault-password-fallback")
    );

    // Other biometric outcomes always fail closed even if a password is supplied
    assert!(resolve_workspace_unlock_outcome(
        BiometricOutcome::Cancelled,
        Some("correct-horse-battery"),
        |_| Ok(true)
    )
    .is_err());
    assert!(resolve_workspace_unlock_outcome(
        BiometricOutcome::Failed("sensor error".into()),
        Some("correct-horse-battery"),
        |_| Ok(true)
    )
    .is_err());
    assert!(resolve_workspace_unlock_outcome(
        BiometricOutcome::LockedOut,
        Some("correct-horse-battery"),
        |_| Ok(true)
    )
    .is_err());

    // End-to-end check against a real PasswordVault instance on disk
    let vault_dir = std::env::temp_dir().join(format!("aether-ws-unlock-vault-{}", Uuid::new_v4()));
    let _ = std::fs::create_dir_all(&vault_dir);
    let mut vault = aether_vault::PasswordVault::new(vault_dir.join("vault.json"));
    vault.setup("StrongMaster!2026").unwrap();
    vault.lock();

    assert!(resolve_workspace_unlock_outcome(
        BiometricOutcome::Unavailable,
        Some("WrongPassword!"),
        |pw| vault.unlock(pw)
    )
    .is_err());
    assert!(!vault.is_unlocked());

    assert_eq!(
        resolve_workspace_unlock_outcome(
            BiometricOutcome::Unavailable,
            Some("StrongMaster!2026"),
            |pw| vault.unlock(pw)
        ),
        Ok("vault-password-fallback")
    );
    assert!(vault.is_unlocked());

    let _ = std::fs::remove_dir_all(&vault_dir);
}

#[test]
fn sanitize_external_agent_policy_validates_allowlist_and_forces_private_blocked() {
    use super::handlers_crud::sanitize_external_agent_policy;

    for valid in [
        "blocked",
        "read-only",
        "interactive-with-checkpoints",
        "autonomous-localhost",
    ] {
        assert_eq!(sanitize_external_agent_policy(valid, false), Some(valid));
        assert_eq!(sanitize_external_agent_policy(valid, true), Some("blocked"));
    }
    assert_eq!(
        sanitize_external_agent_policy("  READ-ONLY  ", false),
        Some("read-only")
    );
    assert_eq!(sanitize_external_agent_policy("full-admin", false), None);
    assert_eq!(sanitize_external_agent_policy("", false), None);
    assert_eq!(
        sanitize_external_agent_policy("autonomous-localhost", true),
        Some("blocked")
    );
}
