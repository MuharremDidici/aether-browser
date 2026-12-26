//! Background ReAct agent loop thread spawning and run start/cancel/status IPC handlers.

use super::super::ipc_media_ai::{
    ai_concurrency_limit_error, ai_concurrency_saturated, format_memory_preferences_block,
    resolve_effective_ai_config, try_acquire_ai_request_slot, AiConcurrencyGuard,
};
use super::super::BrowserEngine;
use super::policy::{
    build_pilot_system_prompt, clamp_pilot_max_steps, ensure_pilot_posture_allows_runner,
    extract_origin_from_tool_result, filter_allowed_pilot_tools, is_tool_allowed,
    normalize_allowed_tools, summarize_tool_output_for_llm,
};
use super::{
    emit_run_state, extract_run_id_arg, insert_active_run, snapshot_run_state,
    take_last_dispatch_risk_tier, truncate_chars, update_run_state, PilotRunBounds,
    PilotRunConstraints, PilotRunState, PilotToolDispatchRequest, PilotToolReply,
    ACTIVE_PILOT_RUNS, MAX_GOAL_CHARS, PILOT_CANCEL_POLL_INTERVAL, PILOT_RUN_DEADLINE,
    PILOT_TOOL_DISPATCH_TIMEOUT,
};
use crate::events::UserEvent;
use crate::translator::{self, ai_chat_with_tools_cancellable, LlmTurnMessage, LlmTurnOutcome};
use aether_core::models::now_millis;
use aether_pilot::agent_loop::{
    classify_pilot_tool_action, validate_tool_call_arguments, PilotRunStatus, PilotToolCall,
    PilotToolResult, DEFAULT_PILOT_MAX_STEPS,
};
use aether_pilot::{
    canonical_origin, classify_action, effective_skill_risk_tier, enforce_llm_policy, is_file_url,
    is_http_or_https_url, LlmEndpointKind, RiskTier, TabPrivacyContext,
};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Instant;
use uuid::Uuid;
use zeroize::Zeroizing;

fn wait_for_tool_response(
    rx: &mpsc::Receiver<PilotToolReply>,
    cancel_flag: &AtomicBool,
    run_deadline: Instant,
) -> Result<PilotToolReply, PilotRunStatus> {
    let tool_deadline = (Instant::now() + PILOT_TOOL_DISPATCH_TIMEOUT).min(run_deadline);
    loop {
        if cancel_flag.load(Ordering::Acquire) {
            return Err(PilotRunStatus::Cancelled);
        }
        let now = Instant::now();
        if now >= tool_deadline {
            return Err(PilotRunStatus::Failed);
        }
        let wait = tool_deadline
            .saturating_duration_since(now)
            .min(PILOT_CANCEL_POLL_INTERVAL);
        match rx.recv_timeout(wait) {
            Ok(reply) => return Ok(reply),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(PilotRunStatus::Failed),
        }
    }
}

struct PilotLoopWorkerConfig {
    proxy: tao::event_loop::EventLoopProxy<UserEvent>,
    window_id: Option<tao::window::WindowId>,
    run_id: String,
    tab_id: String,
    goal: String,
    max_steps: u32,
    tab_title: String,
    tab_url: String,
    tab_privacy: TabPrivacyContext,
    endpoint_kind: LlmEndpointKind,
    provider: String,
    endpoint: String,
    model: String,
    api_key: Zeroizing<String>,
    memory_block: Option<String>,
    allowed_tools: Option<HashSet<String>>,
    min_tier_override: Option<RiskTier>,
    allowed_origins: Option<Vec<String>>,
    max_duration_secs: Option<u64>,
    cancel_flag: Arc<AtomicBool>,
    concurrency_guard: AiConcurrencyGuard<'static>,
}

fn finish_pilot_run_terminal(
    cfg: &PilotLoopWorkerConfig,
    status: PilotRunStatus,
    err: Option<String>,
) {
    if let Some(st) = update_run_state(&cfg.run_id, |s| {
        if !s.status.is_terminal() {
            s.status = status;
            s.error = err;
        }
    }) {
        emit_run_state(&cfg.proxy, cfg.window_id, &st);
    }
}

fn build_initial_pilot_prompt(cfg: &PilotLoopWorkerConfig) -> Result<String, String> {
    let raw_meta = format!("Title: {}\nURL: {}", cfg.tab_title, cfg.tab_url);
    let mark_tainted = is_http_or_https_url(&cfg.tab_url) || is_file_url(&cfg.tab_url);
    let spot = BrowserEngine::ai_with_session_firewall(|fw| {
        fw.inspect_and_spotlight(
            &cfg.tab_privacy,
            cfg.endpoint_kind,
            &cfg.tab_url,
            &raw_meta,
            mark_tainted,
        )
    })
    .map_err(|v| v.to_string())?;
    let mut prompt = build_pilot_system_prompt(
        &cfg.tab_id,
        &spot.wrapped_payload,
        cfg.memory_block.as_deref(),
        &spot.nonce,
    );
    if let Some(ref allowed) = cfg.allowed_tools {
        let mut names: Vec<&str> = allowed.iter().map(String::as_str).collect();
        names.sort_unstable();
        prompt.push_str(&format!(
            "\nAllowed tools restriction for this run: {}. Do NOT call any other tool.",
            names.join(", ")
        ));
    }
    if let Some(ref origins) = cfg.allowed_origins {
        prompt.push_str(&format!(
            "\nAllowed origins restriction for this run: {}.",
            origins.join(", ")
        ));
    }
    if let Some(floor) = cfg.min_tier_override {
        prompt.push_str(&format!(
            "\nMinimum confirmation tier floor for mutating actions: Tier {}.",
            floor as u8
        ));
    }
    Ok(prompt)
}

fn push_rejected_tool_result(
    cfg: &PilotLoopWorkerConfig,
    messages: &mut Vec<LlmTurnMessage>,
    call: &PilotToolCall,
    tier: RiskTier,
    error: String,
    summary: String,
    status_label: &str,
) {
    let tool_res = PilotToolResult {
        call_id: call.id.clone(),
        name: call.name.clone(),
        ok: false,
        output: json!({}),
        tainted_origin: None,
        error: Some(error),
    };
    messages.push(LlmTurnMessage::ToolResult {
        call_id: call.id.clone(),
        name: call.name.clone(),
        content: json!(tool_res).to_string(),
    });
    if let Some(st) = update_run_state(&cfg.run_id, |s| {
        s.record_step(
            Some(call.name.clone()),
            tier,
            summary,
            status_label,
            now_millis(),
        );
    }) {
        emit_run_state(&cfg.proxy, cfg.window_id, &st);
    }
}

fn apply_successful_tool_output(
    cfg: &PilotLoopWorkerConfig,
    messages: &mut Vec<LlmTurnMessage>,
    call: &PilotToolCall,
    risk_tier: RiskTier,
    output: &Value,
) {
    let raw_summary = summarize_tool_output_for_llm(&call.name, output);
    let tainted_origin = extract_origin_from_tool_result(&call.name, &call.arguments, output);
    let source_url = tainted_origin.as_deref().unwrap_or(cfg.tab_url.as_str());
    let mark_tainted = tainted_origin.is_some();
    let firewalled = BrowserEngine::ai_with_session_firewall(|fw| {
        fw.inspect_and_spotlight(
            &cfg.tab_privacy,
            cfg.endpoint_kind,
            source_url,
            &raw_summary,
            mark_tainted,
        )
    });
    match firewalled {
        Ok(spot) => {
            messages.push(LlmTurnMessage::ToolResult {
                call_id: call.id.clone(),
                name: call.name.clone(),
                content: spot.wrapped_payload,
            });
            if let Some(st) = update_run_state(&cfg.run_id, |s| {
                s.record_step(
                    Some(call.name.clone()),
                    risk_tier,
                    format!("Executed {}", call.name),
                    "ok",
                    now_millis(),
                );
            }) {
                emit_run_state(&cfg.proxy, cfg.window_id, &st);
            }
        }
        Err(violation) => {
            messages.push(LlmTurnMessage::ToolResult {
                call_id: call.id.clone(),
                name: call.name.clone(),
                content: json!({
                    "ok": false,
                    "error": violation.to_string(),
                })
                .to_string(),
            });
            if let Some(st) = update_run_state(&cfg.run_id, |s| {
                s.record_step(
                    Some(call.name.clone()),
                    RiskTier::Tier3HardStop,
                    format!("Firewall blocked {} output", call.name),
                    "blocked",
                    now_millis(),
                );
            }) {
                emit_run_state(&cfg.proxy, cfg.window_id, &st);
            }
        }
    }
}

fn dispatch_single_pilot_tool_call(
    cfg: &PilotLoopWorkerConfig,
    messages: &mut Vec<LlmTurnMessage>,
    call: &PilotToolCall,
    deadline: Instant,
) -> bool {
    if !is_tool_allowed(cfg.allowed_tools.as_ref(), &call.name) {
        let err = format!(
            "Tool '{}' is not permitted by the active skill manifest",
            call.name
        );
        let tier = effective_skill_risk_tier(RiskTier::Tier2MediumConfirm, cfg.min_tier_override);
        push_rejected_tool_result(cfg, messages, call, tier, err.clone(), err, "denied");
        return false;
    }

    if let Err(err) = validate_tool_call_arguments(call) {
        push_rejected_tool_result(
            cfg,
            messages,
            call,
            RiskTier::Tier0ReadOnly,
            err.clone(),
            format!("Rejected invalid args: {err}"),
            "error",
        );
        return false;
    }

    let (tx, rx) = mpsc::channel();
    let sent = cfg
        .proxy
        .send_event(UserEvent::PilotToolRequest(PilotToolDispatchRequest {
            window_id: cfg.window_id,
            run_id: cfg.run_id.clone(),
            tool_name: call.name.clone(),
            arguments: call.arguments.clone(),
            default_tab_id: cfg.tab_id.clone(),
            responder: tx,
        }));
    if sent.is_err() {
        finish_pilot_run_terminal(
            cfg,
            PilotRunStatus::Failed,
            Some("Browser event loop closed during tool dispatch".to_string()),
        );
        return true;
    }

    let reply = match wait_for_tool_response(&rx, &cfg.cancel_flag, deadline) {
        Ok(r) => r,
        Err(exit_status) => {
            cfg.cancel_flag.store(true, Ordering::Release);
            let _ = cfg.proxy.send_event(UserEvent::PilotRejectRunCheckpoints {
                window_id: cfg.window_id,
                run_id: Some(cfg.run_id.clone()),
            });
            let err_msg = match exit_status {
                PilotRunStatus::Cancelled => "Cancelled while awaiting tool response",
                _ => "Timed out waiting for tool dispatch / checkpoint approval",
            };
            finish_pilot_run_terminal(cfg, exit_status, Some(err_msg.to_string()));
            return true;
        }
    };

    if let Some(st) = update_run_state(&cfg.run_id, |s| {
        if s.status == PilotRunStatus::PausedCheckpoint && !cfg.cancel_flag.load(Ordering::Acquire)
        {
            s.status = PilotRunStatus::Running;
        }
    }) {
        emit_run_state(&cfg.proxy, cfg.window_id, &st);
    }

    let current_origin = canonical_origin(&cfg.tab_url).ok();
    let base_fallback_tier = classify_action(classify_pilot_tool_action(
        call,
        current_origin.as_deref(),
        None,
    ));
    let fallback_tier = effective_skill_risk_tier(base_fallback_tier, cfg.min_tier_override);
    let risk_tier = take_last_dispatch_risk_tier(&cfg.run_id)
        .map(|dispatched| fallback_tier.max(dispatched))
        .unwrap_or(fallback_tier);

    match reply {
        Ok(output) => apply_successful_tool_output(cfg, messages, call, risk_tier, &output),
        Err((_code, err_msg, _data)) => {
            let summary = truncate_chars(&err_msg, 180);
            push_rejected_tool_result(cfg, messages, call, risk_tier, err_msg, summary, "error");
        }
    }
    false
}

fn complete_pilot_run(cfg: &PilotLoopWorkerConfig, answer: String) {
    if cfg.cancel_flag.load(Ordering::Acquire) {
        finish_pilot_run_terminal(
            cfg,
            PilotRunStatus::Cancelled,
            Some("Cancelled by user".to_string()),
        );
        return;
    }
    if let Some(st) = update_run_state(&cfg.run_id, |s| {
        if s.status.is_terminal() {
            return;
        }
        s.record_step(
            None,
            RiskTier::Tier0ReadOnly,
            "Completed with final answer",
            "completed",
            now_millis(),
        );
        s.status = PilotRunStatus::Completed;
        s.final_answer = Some(answer);
        s.error = None;
    }) {
        emit_run_state(&cfg.proxy, cfg.window_id, &st);
    }
}

fn run_pilot_loop(cfg: PilotLoopWorkerConfig) {
    let _concurrency_guard = &cfg.concurrency_guard;
    let max_dur = cfg
        .max_duration_secs
        .map(|s| std::time::Duration::from_secs(s.max(1)).min(PILOT_RUN_DEADLINE))
        .unwrap_or(PILOT_RUN_DEADLINE);
    let deadline = Instant::now() + max_dur;
    let max_secs = max_dur.as_secs();
    let tools = filter_allowed_pilot_tools(cfg.allowed_tools.as_ref());

    let system_prompt = match build_initial_pilot_prompt(&cfg) {
        Ok(prompt) => prompt,
        Err(err) => {
            finish_pilot_run_terminal(&cfg, PilotRunStatus::Failed, Some(err));
            return;
        }
    };

    let mut messages = vec![
        LlmTurnMessage::System(system_prompt),
        LlmTurnMessage::User(cfg.goal.clone()),
    ];

    let mut step_counter = 0u32;
    while step_counter < cfg.max_steps {
        if cfg.cancel_flag.load(Ordering::Acquire) {
            finish_pilot_run_terminal(
                &cfg,
                PilotRunStatus::Cancelled,
                Some("Cancelled by user".to_string()),
            );
            return;
        }
        if Instant::now() >= deadline {
            cfg.cancel_flag.store(true, Ordering::Release);
            let _ = cfg.proxy.send_event(UserEvent::PilotRejectRunCheckpoints {
                window_id: cfg.window_id,
                run_id: Some(cfg.run_id.clone()),
            });
            finish_pilot_run_terminal(
                &cfg,
                PilotRunStatus::Failed,
                Some(format!(
                    "Pilot run exceeded {max_secs}s wall-clock deadline"
                )),
            );
            return;
        }

        let outcome = match ai_chat_with_tools_cancellable(
            &cfg.provider,
            &cfg.endpoint,
            &cfg.model,
            &cfg.api_key,
            &messages,
            &tools,
            Some(&cfg.cancel_flag),
        ) {
            Ok(out) => out,
            Err(err) => {
                let status = if cfg.cancel_flag.load(Ordering::Acquire) {
                    PilotRunStatus::Cancelled
                } else {
                    PilotRunStatus::Failed
                };
                finish_pilot_run_terminal(&cfg, status, Some(err));
                return;
            }
        };

        match outcome {
            LlmTurnOutcome::FinalText(answer) => {
                complete_pilot_run(&cfg, answer);
                return;
            }
            LlmTurnOutcome::ToolCalls { text, calls } => {
                if calls.is_empty() {
                    finish_pilot_run_terminal(
                        &cfg,
                        PilotRunStatus::Failed,
                        Some("Model returned empty tool_calls payload".to_string()),
                    );
                    return;
                }
                messages.push(LlmTurnMessage::Assistant {
                    text,
                    tool_calls: calls.clone(),
                });
                for call in calls {
                    if step_counter >= cfg.max_steps {
                        break;
                    }
                    if cfg.cancel_flag.load(Ordering::Acquire) {
                        finish_pilot_run_terminal(
                            &cfg,
                            PilotRunStatus::Cancelled,
                            Some("Cancelled by user".to_string()),
                        );
                        return;
                    }
                    step_counter = step_counter.saturating_add(1);
                    if dispatch_single_pilot_tool_call(&cfg, &mut messages, &call, deadline) {
                        return;
                    }
                }
            }
        }
    }

    if let Some(st) = update_run_state(&cfg.run_id, |s| {
        if !s.status.is_terminal() {
            s.status = PilotRunStatus::BudgetExhausted;
            s.error = Some(format!(
                "Step budget exhausted ({}/{})",
                s.steps_used, s.max_steps
            ));
        } else if s.status == PilotRunStatus::BudgetExhausted && s.error.is_none() {
            s.error = Some(format!(
                "Step budget exhausted ({}/{})",
                s.steps_used, s.max_steps
            ));
        }
    }) {
        emit_run_state(&cfg.proxy, cfg.window_id, &st);
    }
}

fn spawn_pilot_loop_worker(cfg: PilotLoopWorkerConfig) -> Result<(), String> {
    std::thread::Builder::new()
        .name("aether-pilot-run".to_string())
        .spawn(move || run_pilot_loop(cfg))
        .map(|_| ())
        .map_err(|e| format!("Failed to spawn aether-pilot-run thread: {e}"))
}

impl BrowserEngine {
    /// Starts a bounded background ReAct Pilot agent run (`PilotPosture::Pilot` strictly required).
    pub(crate) fn handle_pilot_run_start(&mut self, args: &[Value]) -> Result<Value, String> {
        let obj = args
            .first()
            .and_then(|v| v.as_object())
            .ok_or_else(|| "Expected object payload for pilot:run-start".to_string())?;
        let raw_goal = obj
            .get("goal")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Pilot run requires a non-empty 'goal'".to_string())?;
        let requested_steps = obj
            .get("maxSteps")
            .or_else(|| obj.get("max_steps"))
            .and_then(|v| v.as_u64())
            .map(|n| n.min(u64::from(u32::MAX)) as u32)
            .unwrap_or(DEFAULT_PILOT_MAX_STEPS);
        let tab_id = obj
            .get("tabId")
            .or_else(|| obj.get("tab_id"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        self.start_pilot_run(raw_goal, tab_id, requested_steps)
    }

    /// Starts an unconstrained bounded Pilot run (delegates to [`Self::start_pilot_run_with_constraints`]).
    pub(crate) fn start_pilot_run(
        &mut self,
        goal: &str,
        tab_id: Option<&str>,
        max_steps: u32,
    ) -> Result<Value, String> {
        self.start_pilot_run_with_constraints(goal, tab_id, max_steps, None, None)
    }

    /// Starts a bounded Pilot run optionally restricted to `allowed_tools` and a monotonic
    /// `min_tier_override` floor (can never lower `Tier3HardStop` or bypass `TaintTracker`).
    pub(crate) fn start_pilot_run_with_constraints(
        &mut self,
        raw_goal: &str,
        requested_tab_id: Option<&str>,
        requested_steps: u32,
        allowed_tools: Option<Vec<String>>,
        min_tier_override: Option<RiskTier>,
    ) -> Result<Value, String> {
        self.start_pilot_run_with_struct(
            raw_goal,
            requested_tab_id,
            requested_steps,
            PilotRunBounds {
                allowed_tools,
                min_tier_override,
                allowed_origins: None,
                scheduled_task_id: None,
                max_duration_secs: None,
            },
        )
    }

    /// Starts a bounded Pilot run using structured [`PilotRunBounds`] carrying tool allowlists,
    /// risk floors, origin restrictions, scheduled task identity, and wall-clock caps.
    pub(crate) fn start_pilot_run_with_struct(
        &mut self,
        raw_goal: &str,
        requested_tab_id: Option<&str>,
        requested_steps: u32,
        bounds: PilotRunBounds,
    ) -> Result<Value, String> {
        let (is_dormant, posture) = self.pilot_dormant_and_posture();
        ensure_pilot_posture_allows_runner(is_dormant, posture)?;

        let trimmed_goal = raw_goal.trim();
        if trimmed_goal.is_empty() {
            return Err("Pilot run requires a non-empty 'goal'".to_string());
        }
        let goal = truncate_chars(trimmed_goal, MAX_GOAL_CHARS);
        let max_steps = clamp_pilot_max_steps(requested_steps);
        let normalized_tools = normalize_allowed_tools(bounds.allowed_tools)?;

        let tab_id = requested_tab_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| self.tab_state.active_tab_id.clone())
            .ok_or_else(|| "No active tab available for Pilot run".to_string())?;

        if self.is_private_window_context() {
            return Err(
                "Pilot agent runs are hard-blocked in private windows and ws-private".to_string(),
            );
        }

        super::super::ipc_media_ai::set_ai_key_origins_data_dir(&self.runtime.data_dir);
        let (forgetful_domains, provider, endpoint, model, api_key, endpoint_kind) = {
            let settings = self.storage_lock().settings();
            let (p, ep, m, k) = resolve_effective_ai_config(&settings, None);
            let ek = Self::ai_llm_endpoint_kind(&p, &ep);
            (
                settings.shield.forgetful_domains,
                p,
                ep,
                m,
                Zeroizing::new(k),
                ek,
            )
        };

        let (tab, tab_privacy) = self
            .tab_privacy_and_blocked(&tab_id, &forgetful_domains)
            .map_err(|(_, msg, _)| msg)?;

        if let Some(ref origins) = bounds.allowed_origins {
            super::policy::enforce_allowed_origins(Some(origins), &tab.url)
                .map_err(|(_, msg, _)| msg)?;
        }
        if is_file_url(&tab.url) && !endpoint_kind.is_local_only() {
            return Err(
                "Local file:// tabs cannot run Pilot with external cloud LLMs; switch to a local endpoint."
                    .to_string(),
            );
        }

        enforce_llm_policy(&tab_privacy, endpoint_kind).map_err(|_| {
            "Strict-isolation or forgetful tabs cannot run Pilot with external cloud LLMs; switch to a local endpoint."
                .to_string()
        })?;
        translator::validate_ai_chat_preflight(
            &provider,
            &endpoint,
            &api_key,
            &[("user".to_string(), goal.clone())],
            false,
        )?;
        let effective_model = translator::effective_ai_model(&provider, &model);

        if ai_concurrency_saturated() {
            return Err(ai_concurrency_limit_error());
        }
        let concurrency_guard = try_acquire_ai_request_slot()?;

        let verified_facts: Vec<_> = {
            let slot = self.pilot_lock();
            slot.runtime()
                .map(|rt| {
                    rt.memory
                        .search("")
                        .into_iter()
                        .filter(|f| f.user_verified)
                        .collect()
                })
                .unwrap_or_default()
        };
        let memory_block = format_memory_preferences_block(&verified_facts, false);

        let run_id = format!("pilot-{}", Uuid::new_v4().simple());
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let initial_state =
            PilotRunState::new(run_id.clone(), tab.id.clone(), goal.clone(), max_steps);
        let constraints = PilotRunConstraints {
            allowed_tools: normalized_tools.clone(),
            min_tier_override: bounds.min_tier_override,
            allowed_origins: bounds.allowed_origins.clone(),
            scheduled_task_id: bounds.scheduled_task_id,
        };
        insert_active_run(initial_state.clone(), Arc::clone(&cancel_flag), constraints);
        emit_run_state(&self.proxy, self.window_id, &initial_state);

        if let Err(err) = spawn_pilot_loop_worker(PilotLoopWorkerConfig {
            proxy: self.proxy.clone(),
            window_id: self.window_id,
            run_id: run_id.clone(),
            tab_id: tab.id,
            goal,
            max_steps,
            tab_title: tab.title,
            tab_url: tab.url,
            tab_privacy,
            endpoint_kind,
            provider,
            endpoint,
            model: effective_model,
            api_key,
            memory_block,
            allowed_tools: normalized_tools,
            min_tier_override: bounds.min_tier_override,
            allowed_origins: bounds.allowed_origins,
            max_duration_secs: bounds.max_duration_secs,
            cancel_flag,
            concurrency_guard,
        }) {
            let failed_state = update_run_state(&run_id, |s| {
                s.status = PilotRunStatus::Failed;
                s.error = Some(err.clone());
            });
            if let Some(ref st) = failed_state {
                emit_run_state(&self.proxy, self.window_id, st);
            }
            return Err(err);
        }

        Ok(json!({ "ok": true, "run": initial_state }))
    }

    /// Cancels an active Pilot run by `runId` and emits an updated `event:pilot-step-updated`.
    pub(crate) fn handle_pilot_run_cancel(&mut self, args: &[Value]) -> Result<Value, String> {
        let run_id = extract_run_id_arg(args)
            .ok_or_else(|| "Missing runId for pilot:run-cancel".to_string())?;
        let state = {
            let mut map = ACTIVE_PILOT_RUNS
                .lock()
                .map_err(|_| "Pilot run registry lock poisoned".to_string())?;
            let Some(entry) = map.get_mut(&run_id) else {
                return Err(format!("Unknown pilot runId: {run_id}"));
            };
            entry.cancel_flag.store(true, Ordering::Release);
            if !entry.state.status.is_terminal() {
                entry.state.status = PilotRunStatus::Cancelled;
                entry.state.error = Some("Cancelled by user".to_string());
            }
            entry.state.clone()
        };
        self.reject_checkpoints_for_run(Some(&run_id));
        emit_run_state(&self.proxy, self.window_id, &state);
        Ok(json!({ "ok": true, "cancelled": true, "run": state }))
    }

    /// Returns status for a single `runId`, or all retained Pilot runs when omitted.
    pub(crate) fn handle_pilot_run_status(&self, args: &[Value]) -> Result<Value, String> {
        if let Some(run_id) = extract_run_id_arg(args) {
            let Some(state) = snapshot_run_state(&run_id) else {
                return Err(format!("Unknown pilot runId: {run_id}"));
            };
            return Ok(json!({ "ok": true, "run": state }));
        }
        let runs: Vec<PilotRunState> = ACTIVE_PILOT_RUNS
            .lock()
            .map(|map| map.values().map(|e| e.state.clone()).collect())
            .unwrap_or_default();
        let active_run = runs.iter().find(|r| !r.status.is_terminal()).cloned();
        Ok(json!({ "ok": true, "runs": runs, "activeRun": active_run }))
    }
}
