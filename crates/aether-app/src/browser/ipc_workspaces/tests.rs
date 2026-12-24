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

    // End-to-end check against a real PasswordVault instance on disk:
    // master-password fallback verifies WITHOUT unlocking the live Vault!
    let vault_dir = std::env::temp_dir().join(format!("aether-ws-unlock-vault-{}", Uuid::new_v4()));
    let _ = std::fs::create_dir_all(&vault_dir);
    let vault_path = vault_dir.join("vault.enc.json");
    let mut vault = aether_vault::PasswordVault::new(vault_path.clone());
    vault.setup("StrongMaster!2026").unwrap();
    vault.lock();
    assert!(!vault.is_unlocked());

    assert!(resolve_workspace_unlock_outcome(
        BiometricOutcome::Unavailable,
        Some("WrongPassword!"),
        |pw| super::handlers_lock_routing::verify_vault_master_password_without_unlocking(
            &vault_path,
            &mut vault,
            pw,
        )
    )
    .is_err());
    assert!(!vault.is_unlocked());

    assert_eq!(
        resolve_workspace_unlock_outcome(
            BiometricOutcome::Unavailable,
            Some("StrongMaster!2026"),
            |pw| super::handlers_lock_routing::verify_vault_master_password_without_unlocking(
                &vault_path,
                &mut vault,
                pw,
            )
        ),
        Ok("vault-password-fallback")
    );
    // Live vault MUST remain locked after workspace unlock fallback verification!
    assert!(!vault.is_unlocked());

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

#[test]
fn route_mode_validation_rejects_unknown_and_unimplemented_wireguard() {
    use super::handlers_lock_routing::validate_workspace_route_mode;
    use aether_tunnel::WorkspaceRouteMode;

    assert_eq!(
        validate_workspace_route_mode("direct"),
        Ok(WorkspaceRouteMode::Direct)
    );
    assert_eq!(
        validate_workspace_route_mode("tor"),
        Ok(WorkspaceRouteMode::Tor)
    );
    assert_eq!(
        validate_workspace_route_mode("doh3-only"),
        Ok(WorkspaceRouteMode::Doh3Only)
    );
    assert_eq!(
        validate_workspace_route_mode("dpi-ech-bypass"),
        Ok(WorkspaceRouteMode::DpiEchBypass)
    );
    assert_eq!(
        validate_workspace_route_mode("custom-proxy"),
        Ok(WorkspaceRouteMode::CustomProxy)
    );
    assert!(validate_workspace_route_mode("wire-guard")
        .unwrap_err()
        .contains("not implemented"));
    assert!(validate_workspace_route_mode("wg")
        .unwrap_err()
        .contains("not implemented"));
    assert!(validate_workspace_route_mode("magic-vpn").is_err());
}

#[test]
fn workspace_update_route_mode_patch_validates_persists_and_rejects_wireguard() {
    use super::handlers_lock_routing::parse_optional_route_mode_patch;
    use aether_tunnel::WorkspaceRouteMode;

    assert_eq!(parse_optional_route_mode_patch(&json!({})), Ok(None));
    assert_eq!(
        parse_optional_route_mode_patch(&json!({ "routeMode": null })),
        Ok(None)
    );
    assert_eq!(
        parse_optional_route_mode_patch(&json!({ "routeMode": "   " })),
        Ok(None)
    );
    assert_eq!(
        parse_optional_route_mode_patch(&json!({ "routeMode": "tor" })),
        Ok(Some(WorkspaceRouteMode::Tor))
    );
    assert_eq!(
        parse_optional_route_mode_patch(&json!({ "routeMode": "custom-proxy" })),
        Ok(Some(WorkspaceRouteMode::CustomProxy))
    );
    assert_eq!(
        parse_optional_route_mode_patch(&json!({ "routeMode": "direct" })),
        Ok(Some(WorkspaceRouteMode::Direct))
    );
    assert!(parse_optional_route_mode_patch(&json!({ "routeMode": 42 })).is_err());
    assert!(
        parse_optional_route_mode_patch(&json!({ "routeMode": "wire-guard" }))
            .unwrap_err()
            .contains("not implemented")
    );
    assert!(parse_optional_route_mode_patch(&json!({ "routeMode": "bogus" })).is_err());
}

#[test]
fn biometric_auto_lock_seeds_lazily_and_locks_after_idle_minutes() {
    use super::handlers_lock_routing::collect_auto_lock_due_workspaces;
    use aether_core::models::Workspace;
    use std::collections::HashMap;
    use std::time::{Duration, Instant};

    let ws = Workspace {
        id: "ws-bio".into(),
        name: "Bio".into(),
        icon: "lock".into(),
        color: "indigo".into(),
        partition: "persist:ws-bio".into(),
        is_private: false,
        strict_isolation: false,
        theme_override: None,
        accent_override: None,
        route_mode: "direct".into(),
        locked_by_biometric: false,
        biometric_auto_lock_minutes: 5,
        biometric_lock_on_blur: true,
        external_agent_policy: "read-only".into(),
        routing_rules: Vec::new(),
    };
    let mut times = HashMap::new();
    let t0 = Instant::now();
    // First observation seeds monotonic timer instead of locking immediately.
    assert!(
        collect_auto_lock_due_workspaces(None, std::slice::from_ref(&ws), &mut times, t0)
            .is_empty()
    );
    assert_eq!(times.get(&(None, "ws-bio".to_string())).copied(), Some(t0));
    // Before 5 minutes, stays unlocked.
    assert!(collect_auto_lock_due_workspaces(
        None,
        std::slice::from_ref(&ws),
        &mut times,
        t0 + Duration::from_secs(299)
    )
    .is_empty());
    // At 5 minutes, marked due for lock.
    assert_eq!(
        collect_auto_lock_due_workspaces(None, &[ws], &mut times, t0 + Duration::from_secs(300)),
        vec!["ws-bio".to_string()]
    );
}

#[test]
fn blur_lock_skips_same_process_or_active_prompt_and_validates_auto_lock_minutes() {
    use super::handlers_crud::{
        parse_optional_biometric_auto_lock_minutes, MAX_BIOMETRIC_AUTO_LOCK_MINUTES,
    };
    use super::handlers_lock_routing::should_skip_blur_biometric_lock;

    assert!(should_skip_blur_biometric_lock(true, false));
    assert!(should_skip_blur_biometric_lock(false, true));
    assert!(should_skip_blur_biometric_lock(true, true));
    assert!(!should_skip_blur_biometric_lock(false, false));

    assert_eq!(
        parse_optional_biometric_auto_lock_minutes(&json!({})),
        Ok(None)
    );
    assert_eq!(
        parse_optional_biometric_auto_lock_minutes(&json!({ "biometricAutoLockMinutes": null })),
        Ok(None)
    );
    assert_eq!(
        parse_optional_biometric_auto_lock_minutes(&json!({ "biometricAutoLockMinutes": 0 })),
        Ok(Some(0))
    );
    assert_eq!(
        parse_optional_biometric_auto_lock_minutes(&json!({ "biometricAutoLockMinutes": 15 })),
        Ok(Some(15))
    );
    assert_eq!(
        parse_optional_biometric_auto_lock_minutes(&json!({ "biometricAutoLockMinutes": 99_999 })),
        Ok(Some(MAX_BIOMETRIC_AUTO_LOCK_MINUTES))
    );
    assert!(
        parse_optional_biometric_auto_lock_minutes(&json!({ "biometricAutoLockMinutes": -1 }))
            .is_err()
    );
    assert!(parse_optional_biometric_auto_lock_minutes(
        &json!({ "biometricAutoLockMinutes": -1.5 })
    )
    .is_err());
    assert!(parse_optional_biometric_auto_lock_minutes(
        &json!({ "biometricAutoLockMinutes": "10" })
    )
    .is_err());
}

#[test]
fn apply_workspace_route_mode_fails_closed_when_tunnel_missing_for_non_direct() {
    use crate::app_runtime::AppRuntime;
    use crate::browser::BrowserEngine;
    use aether_tunnel::WorkspaceRouteMode;
    use std::sync::Arc;

    let temp_dir = std::env::temp_dir().join(format!("aether-ws-tunnel-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let mut builder =
        tao::event_loop::EventLoopBuilder::<crate::events::UserEvent>::with_user_event();
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::EventLoopBuilderExtWindows;
        builder.with_any_thread(true);
    }
    let event_loop = builder.build();
    let proxy = event_loop.create_proxy();
    let runtime = AppRuntime::initialize(temp_dir.clone(), proxy.clone(), false);
    let mut engine = BrowserEngine::new_with_runtime(Arc::clone(&runtime), proxy, false, None);
    engine.tunnel = None;

    assert!(engine
        .apply_workspace_route_mode_to_tunnel("ws-default", WorkspaceRouteMode::Direct)
        .is_ok());
    assert!(engine
        .apply_workspace_route_mode_to_tunnel("ws-default", WorkspaceRouteMode::Tor)
        .is_err());
    assert!(engine
        .apply_workspace_route_mode_to_tunnel("ws-default", WorkspaceRouteMode::CustomProxy)
        .is_err());

    let _ = std::fs::remove_dir_all(&temp_dir);
}
