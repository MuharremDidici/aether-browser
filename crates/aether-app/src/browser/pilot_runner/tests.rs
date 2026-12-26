use super::policy::{
    build_pilot_actor, build_pilot_system_prompt, clamp_pilot_max_steps, enforce_allowed_origins,
    ensure_pilot_posture_allows_runner, escalate_action_kind_for_tier, evaluate_navigate_taint,
    extract_origin_from_tool_result, filter_allowed_pilot_tools, find_handle_tree_path,
    is_internal_pilot_url, is_tool_allowed, normalize_allowed_tools,
};
use super::{
    cancel_all_pilot_runs, insert_active_run, is_run_cancelled, record_verified_toctou,
    set_last_dispatch_risk_tier, snapshot_run_state, take_last_dispatch_risk_tier,
    take_verified_toctou, PilotRunConstraints, ACTIVE_PILOT_RUNS,
};
use aether_pilot::agent_loop::{
    classify_pilot_tool_action, validate_tool_call_arguments, PilotRunState, PilotRunStatus,
    PilotToolCall, DEFAULT_PILOT_MAX_STEPS, HARD_PILOT_MAX_STEPS,
};
use aether_pilot::{
    classify_action, effective_skill_risk_tier, ActionKind, AxRect, ColorRgb, PilotPosture,
    RawAxNode, RiskTier, SanitizeConfig, SanitizedAxTree, TaintTracker,
};
use serde_json::json;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use uuid::Uuid;

#[test]
fn step_budget_clamping_and_run_state_lifecycle() {
    assert_eq!(clamp_pilot_max_steps(0), DEFAULT_PILOT_MAX_STEPS);
    assert_eq!(clamp_pilot_max_steps(1), 1);
    assert_eq!(clamp_pilot_max_steps(6), 6);
    assert_eq!(clamp_pilot_max_steps(99), HARD_PILOT_MAX_STEPS);

    let state = PilotRunState::new("r1", "t1", "test", 99);
    assert_eq!(state.max_steps, HARD_PILOT_MAX_STEPS);
    assert_eq!(state.status, PilotRunStatus::Running);
    assert!(state.can_step());

    let mut capped = PilotRunState::new("r2", "t1", "tiny", 1);
    assert!(capped.can_step());
    capped.record_step(
        Some("read_ax_tree".into()),
        RiskTier::Tier0ReadOnly,
        "Read page",
        "ok",
        10,
    );
    assert!(!capped.can_step());
    assert_eq!(capped.status, PilotRunStatus::BudgetExhausted);
    assert_eq!(
        serde_json::to_value(PilotRunStatus::PausedCheckpoint).unwrap(),
        json!("paused-checkpoint")
    );
}

#[test]
fn pure_and_assist_postures_fail_closed() {
    assert!(ensure_pilot_posture_allows_runner(true, PilotPosture::Pure).is_err());
    assert!(ensure_pilot_posture_allows_runner(false, PilotPosture::Pure).is_err());
    assert!(ensure_pilot_posture_allows_runner(false, PilotPosture::Assist).is_err());
    assert!(ensure_pilot_posture_allows_runner(true, PilotPosture::Pilot).is_err());
    assert!(ensure_pilot_posture_allows_runner(false, PilotPosture::Pilot).is_ok());
}

#[test]
fn cancel_all_pilot_runs_marks_active_entries_cancelled() {
    let flag = Arc::new(AtomicBool::new(false));
    let run_id = format!("test-cancel-{}", Uuid::new_v4().simple());
    insert_active_run(
        PilotRunState::new(run_id.clone(), "tab-1", "goal", 4),
        Arc::clone(&flag),
        PilotRunConstraints::default(),
    );
    cancel_all_pilot_runs();
    assert!(flag.load(Ordering::Acquire));
    let snap = snapshot_run_state(&run_id).expect("run snapshot retained");
    assert_eq!(snap.status, PilotRunStatus::Cancelled);

    if let Ok(mut map) = ACTIVE_PILOT_RUNS.lock() {
        map.remove(&run_id);
    }
}

#[test]
fn taint_tracker_escalates_cross_origin_navigation_to_tier3_hard_stop() {
    let mut tracker = TaintTracker::new();
    tracker
        .mark_tainted("https://bank.example/overview")
        .unwrap();

    let (kind_same, tier_same, reason_same) = evaluate_navigate_taint(
        ActionKind::NavigateSameOrigin,
        "https://bank.example/statements",
        &tracker,
    );
    assert_eq!(kind_same, ActionKind::NavigateSameOrigin);
    assert_eq!(tier_same, RiskTier::Tier1LowRisk);
    assert!(reason_same.is_none());

    let (kind_cross, tier_cross, reason_cross) = evaluate_navigate_taint(
        ActionKind::NavigateCrossOrigin,
        "https://attacker.test/collect",
        &tracker,
    );
    assert_eq!(kind_cross, ActionKind::ExternalNetworkPost);
    assert_eq!(tier_cross, RiskTier::Tier3HardStop);
    assert!(reason_cross.is_some());
}

#[test]
fn tool_validation_and_sensitive_label_escalation_work() {
    let bad_scheme = PilotToolCall {
        id: "1".into(),
        name: "navigate".into(),
        arguments: json!({ "url": "javascript:alert(1)" }),
    };
    assert!(validate_tool_call_arguments(&bad_scheme).is_err());

    let extra_key = PilotToolCall {
        id: "2".into(),
        name: "read_ax_tree".into(),
        arguments: json!({ "tab_id": "t1", "unexpected": true }),
    };
    assert!(validate_tool_call_arguments(&extra_key).is_err());

    let click_buy = PilotToolCall {
        id: "3".into(),
        name: "click".into(),
        arguments: json!({ "handle": "e2", "action_kind": "ClickSafe" }),
    };
    assert!(validate_tool_call_arguments(&click_buy).is_ok());
    assert_eq!(
        classify_pilot_tool_action(&click_buy, None, Some("Buy Now ($49)")),
        ActionKind::PaymentCheckout
    );
    assert_eq!(
        classify_action(classify_pilot_tool_action(
            &click_buy,
            None,
            Some("Delete Repository")
        )),
        RiskTier::Tier3HardStop
    );
}

#[test]
fn find_handle_tree_path_matches_perception_dot_paths_and_toctou_token_is_single_use() {
    let mk_node = |id: u64, role: &str, name: &str, children: Vec<RawAxNode>| RawAxNode {
        backend_node_id: id,
        role: role.into(),
        name: name.into(),
        value: None,
        href: None,
        form_action: None,
        input_type: None,
        autocomplete: None,
        bounds: AxRect {
            x: 0.0,
            y: 0.0,
            width: 80.0,
            height: 30.0,
        },
        display_none: false,
        visibility_hidden: false,
        opacity: 1.0,
        aria_hidden: false,
        foreground_rgb: Some(ColorRgb { r: 0, g: 0, b: 0 }),
        background_rgb: Some(ColorRgb {
            r: 255,
            g: 255,
            b: 255,
        }),
        is_interactive: true,
        children,
    };
    let tree = SanitizedAxTree::from_raw(
        &[mk_node(
            1,
            "group",
            "root",
            vec![
                mk_node(2, "button", "First", vec![]),
                mk_node(3, "button", "Second", vec![]),
            ],
        )],
        &SanitizeConfig::default(),
    );
    assert_eq!(find_handle_tree_path(&tree, "e1"), "0");
    assert_eq!(find_handle_tree_path(&tree, "e2"), "0.0");
    assert_eq!(find_handle_tree_path(&tree, "e3"), "0.1");

    let hash = [0x5Au8; 32];
    let run_id = format!("run-{}", Uuid::new_v4().simple());
    record_verified_toctou(&run_id, "tab-1", "e2", hash);
    assert!(!take_verified_toctou(&run_id, "tab-1", "e2", [0x00u8; 32]));
    record_verified_toctou(&run_id, "tab-1", "e2", hash);
    assert!(take_verified_toctou(&run_id, "tab-1", "e2", hash));
    assert!(!take_verified_toctou(&run_id, "tab-1", "e2", hash));
}

#[test]
fn system_prompt_embeds_sanitized_payload_verbatim_and_tracks_cancel_and_dispatch_tier() {
    let sanitized = "<untrusted_web_data nonce=\"n1\">\nTitle: safe\nURL: https://example.com\n</untrusted_web_data nonce=\"n1\">";
    let prompt = build_pilot_system_prompt("tab-1", sanitized, None, "n1");
    assert!(prompt.contains(sanitized));
    assert_eq!(
        prompt.matches("<untrusted_web_data nonce=\"n1\">").count(),
        2
    );

    let run_id = format!("test-dispatch-{}", Uuid::new_v4().simple());
    let flag = Arc::new(AtomicBool::new(false));
    insert_active_run(
        PilotRunState::new(run_id.clone(), "tab-1", "goal", 4),
        Arc::clone(&flag),
        PilotRunConstraints::default(),
    );
    assert!(!is_run_cancelled(&run_id));
    set_last_dispatch_risk_tier(&run_id, RiskTier::Tier3HardStop);
    assert_eq!(
        take_last_dispatch_risk_tier(&run_id),
        Some(RiskTier::Tier3HardStop)
    );
    assert_eq!(take_last_dispatch_risk_tier(&run_id), None);

    flag.store(true, Ordering::Release);
    assert!(is_run_cancelled(&run_id));

    if let Ok(mut map) = ACTIVE_PILOT_RUNS.lock() {
        map.remove(&run_id);
    }
}

#[test]
fn allowed_tools_filtering_and_min_tier_override_escalation_work() {
    let allowed = normalize_allowed_tools(Some(vec![
        "read_ax_tree".to_string(),
        "click".to_string(),
        "read_ax_tree".to_string(),
    ]))
    .unwrap()
    .unwrap();
    let filtered = filter_allowed_pilot_tools(Some(&allowed));
    let names: HashSet<&str> = filtered.iter().map(|t| t.name).collect();
    assert_eq!(names.len(), 2);
    assert!(names.contains("read_ax_tree"));
    assert!(names.contains("click"));
    assert!(is_tool_allowed(Some(&allowed), "click"));
    assert!(!is_tool_allowed(Some(&allowed), "navigate"));
    assert!(normalize_allowed_tools(Some(vec!["eval_js".to_string()])).is_err());
    assert!(normalize_allowed_tools(Some(vec![])).is_err());

    let escalated_tier = effective_skill_risk_tier(
        classify_action(ActionKind::ClickSafe),
        Some(RiskTier::Tier2MediumConfirm),
    );
    assert_eq!(escalated_tier, RiskTier::Tier2MediumConfirm);
    let escalated_kind = escalate_action_kind_for_tier(ActionKind::ClickSafe, escalated_tier);
    assert_eq!(
        classify_action(escalated_kind),
        RiskTier::Tier2MediumConfirm
    );

    let nav_tier = effective_skill_risk_tier(
        classify_action(ActionKind::NavigateSameOrigin),
        Some(RiskTier::Tier3HardStop),
    );
    assert_eq!(nav_tier, RiskTier::Tier3HardStop);
    assert_eq!(
        escalate_action_kind_for_tier(ActionKind::NavigateSameOrigin, nav_tier),
        ActionKind::ExternalNetworkPost
    );

    let floor_tier = effective_skill_risk_tier(
        classify_action(ActionKind::PaymentCheckout),
        Some(RiskTier::Tier0ReadOnly),
    );
    assert_eq!(floor_tier, RiskTier::Tier3HardStop);
    assert_eq!(
        escalate_action_kind_for_tier(ActionKind::PaymentCheckout, floor_tier),
        ActionKind::PaymentCheckout
    );
}

#[test]
fn extract_origin_from_tool_result_is_case_insensitive() {
    assert_eq!(
        extract_origin_from_tool_result(
            "read_ax_tree",
            &json!({}),
            &json!({ "url": "HTTPS://Example.COM/app" })
        )
        .as_deref(),
        Some("HTTPS://Example.COM/app")
    );
    assert_eq!(
        extract_origin_from_tool_result(
            "navigate",
            &json!({ "url": "  HtTp://localhost:3000/" }),
            &json!({})
        )
        .as_deref(),
        Some("HtTp://localhost:3000/")
    );
    assert!(extract_origin_from_tool_result(
        "read_ax_tree",
        &json!({}),
        &json!({ "url": "javascript:alert(1)" })
    )
    .is_none());
}

#[test]
fn cancel_all_pilot_runs_sets_cancel_flag_and_terminal_status() {
    use super::{cancel_all_pilot_runs, insert_active_run, ACTIVE_PILOT_RUNS};
    use aether_pilot::agent_loop::{PilotRunState, PilotRunStatus};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    let run_id = format!("test-cancel-{}", uuid::Uuid::new_v4());
    let flag = Arc::new(AtomicBool::new(false));
    let mut state = PilotRunState::new(run_id.clone(), "tab-1", "Test", 4);
    state.status = PilotRunStatus::Running;
    insert_active_run(state, Arc::clone(&flag), PilotRunConstraints::default());

    cancel_all_pilot_runs();

    assert!(flag.load(Ordering::Acquire));
    let status = ACTIVE_PILOT_RUNS
        .lock()
        .unwrap()
        .get(&run_id)
        .map(|e| e.state.status);
    assert_eq!(status, Some(PilotRunStatus::Cancelled));
    if let Ok(mut map) = ACTIVE_PILOT_RUNS.lock() {
        map.remove(&run_id);
    }
}

#[test]
fn allowed_origins_scheduled_actor_and_internal_url_guards_fail_closed() {
    let allowed = vec!["https://allowed.example".to_string()];
    assert!(enforce_allowed_origins(None, "https://any.example").is_ok());
    assert!(enforce_allowed_origins(Some(&allowed), "https://allowed.example/page").is_ok());
    assert!(enforce_allowed_origins(Some(&allowed), "https://other.example/page").is_err());
    assert!(enforce_allowed_origins(Some(&allowed), "file:///etc/passwd").is_err());
    assert!(enforce_allowed_origins(Some(&[]), "https://allowed.example").is_err());

    let sched_constraints = PilotRunConstraints {
        allowed_tools: None,
        min_tier_override: None,
        allowed_origins: Some(allowed.clone()),
        scheduled_task_id: Some("task-daily".to_string()),
    };
    match build_pilot_actor(&sched_constraints) {
        aether_pilot::AgentActor::ScheduledTask {
            task_id,
            allowed_origins,
        } => {
            assert_eq!(task_id, "task-daily");
            assert_eq!(allowed_origins, allowed);
        }
        other => panic!("expected ScheduledTask actor, got {other:?}"),
    }

    for internal in [
        "aether://settings",
        "about:blank",
        "chrome://version",
        "edge://settings",
        "",
    ] {
        assert!(is_internal_pilot_url(internal), "must block {internal}");
    }
    assert!(!is_internal_pilot_url("https://example.com"));
}
