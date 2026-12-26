//! Bounded Pilot scheduled task persistence, IPC handlers, and headless policy evaluator.

use super::BrowserEngine;
use aether_core::models::now_millis;
use aether_core::storage::{harden_sensitive_file, write_bytes_atomic};
use aether_pilot::{
    classify_action, effective_skill_risk_tier, ActionKind, AgentActor, ExternalAgentPolicy,
    PilotPosture, PilotSkillManifest, RiskTier, ScheduledPilotTask, ScheduledTaskStatus,
    TabPrivacyContext, TaintTracker, UnifiedActionPolicy, UnifiedActionRequest,
    UnifiedPolicyDecision, WorkspacePolicyContext,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tao::window::Window;

const TASKS_FILE_NAME: &str = "pilot_tasks.json";
const MAX_TASKS_FILE_BYTES: u64 = 1024 * 1024;
const DEFAULT_MAX_STEPS: u32 = 6;
const DEFAULT_MAX_DURATION_SECS: u64 = 60;

fn pilot_tasks_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join(TASKS_FILE_NAME)
}

fn tool_to_action_kind(tool_name: &str) -> ActionKind {
    match tool_name.trim() {
        "list_tabs" | "read_ax_tree" | "screenshot" => ActionKind::ReadDom,
        "navigate" => ActionKind::NavigateCrossOrigin,
        "click" => ActionKind::ClickSafe,
        "type_text" => ActionKind::FormInput,
        _ => ActionKind::ExternalNetworkPost,
    }
}

fn action_kind_for_min_tier(base: ActionKind, min_override: Option<RiskTier>) -> ActionKind {
    let eff = effective_skill_risk_tier(classify_action(base), min_override);
    if eff == classify_action(base) {
        return base;
    }
    match eff {
        RiskTier::Tier0ReadOnly => base,
        RiskTier::Tier1LowRisk => ActionKind::ClickSafe,
        RiskTier::Tier2MediumConfirm => ActionKind::FormInput,
        RiskTier::Tier3HardStop => ActionKind::ExternalNetworkPost,
    }
}

fn tasks_to_json(tasks: &[ScheduledPilotTask]) -> Value {
    json!(tasks)
}

fn parse_task_input(raw: &Value, default_workspace_id: &str) -> Result<ScheduledPilotTask, String> {
    let obj = raw
        .get("task")
        .unwrap_or(raw)
        .as_object()
        .ok_or_else(|| "Expected task object payload".to_string())?;
    let id = obj
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| format!("task-{}", uuid::Uuid::new_v4().simple()));
    let name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let skill_id = obj
        .get("skillId")
        .or_else(|| obj.get("skill_id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let schedule_expr = obj
        .get("scheduleExpr")
        .or_else(|| obj.get("schedule_expr"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let workspace_id = obj
        .get("workspaceId")
        .or_else(|| obj.get("workspace_id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_workspace_id)
        .to_string();
    let max_steps = obj
        .get("maxSteps")
        .or_else(|| obj.get("max_steps"))
        .and_then(|v| v.as_u64())
        .map(|n| n.min(u64::from(u32::MAX)) as u32)
        .unwrap_or(DEFAULT_MAX_STEPS);
    let max_duration_secs = obj
        .get("maxDurationSecs")
        .or_else(|| obj.get("max_duration_secs"))
        .and_then(|v| v.as_u64())
        .unwrap_or(DEFAULT_MAX_DURATION_SECS);
    let allowed_origins = obj
        .get("allowedOrigins")
        .or_else(|| obj.get("allowed_origins"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let enabled = obj.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
    Ok(ScheduledPilotTask {
        id,
        name,
        skill_id,
        schedule_expr,
        workspace_id,
        max_steps,
        max_duration_secs,
        allowed_origins,
        enabled,
        last_run_status: ScheduledTaskStatus::Idle,
        last_run_at_unix: None,
        pending_checkpoint_reason: None,
    })
}

/// Per-step parameters evaluated by [`evaluate_scheduled_task_headless_step`].
pub(crate) struct HeadlessStepSpec<'a> {
    pub(crate) posture: PilotPosture,
    pub(crate) workspace: WorkspacePolicyContext,
    pub(crate) tab_privacy: TabPrivacyContext,
    pub(crate) action_kind: ActionKind,
    pub(crate) tool_name: &'a str,
    pub(crate) target_url: Option<String>,
}

/// Evaluates one headless step for a scheduled Pilot task under [`UnifiedActionPolicy`].
pub(crate) fn evaluate_scheduled_task_headless_step(
    task: &ScheduledPilotTask,
    step: HeadlessStepSpec<'_>,
    taint_tracker: &TaintTracker,
) -> UnifiedPolicyDecision {
    let req = UnifiedActionRequest {
        actor: AgentActor::ScheduledTask {
            task_id: task.id.clone(),
            allowed_origins: task.allowed_origins.clone(),
        },
        posture: step.posture,
        workspace: step.workspace,
        tab_privacy: step.tab_privacy,
        action_kind: step.action_kind,
        tool_name: step.tool_name.to_string(),
        target_url: step.target_url,
        headless: true,
    };
    UnifiedActionPolicy::evaluate(&req, taint_tracker)
}

impl BrowserEngine {
    fn workspace_is_private_or_strict(&self, workspace_id: &str) -> bool {
        let lower = workspace_id.trim().to_ascii_lowercase();
        if lower == "ws-private" || lower.starts_with("private:") {
            return true;
        }
        if self
            .tab_state
            .workspaces
            .iter()
            .any(|w| w.id == workspace_id && (w.is_private || w.strict_isolation))
        {
            return true;
        }
        self.storage_lock()
            .workspaces()
            .iter()
            .any(|w| w.id == workspace_id && (w.is_private || w.strict_isolation))
    }

    pub(super) fn workspace_policy_context(&self, workspace_id: &str) -> WorkspacePolicyContext {
        let lower = workspace_id.trim().to_ascii_lowercase();
        let is_priv_prefix = lower == "ws-private" || lower.starts_with("private:");
        let matched = self
            .tab_state
            .workspaces
            .iter()
            .find(|w| w.id == workspace_id)
            .cloned()
            .or_else(|| {
                self.storage_lock()
                    .workspaces()
                    .into_iter()
                    .find(|w| w.id == workspace_id)
            });
        match matched {
            Some(ws) => WorkspacePolicyContext {
                is_private: ws.is_private || is_priv_prefix,
                strict_isolation: ws.strict_isolation,
                configured_policy: super::ipc_v4::parse_mcp_external_policy(
                    &ws.external_agent_policy,
                ),
            },
            None => WorkspacePolicyContext {
                is_private: is_priv_prefix,
                strict_isolation: false,
                configured_policy: ExternalAgentPolicy::ReadOnly,
            },
        }
    }

    /// Loads persisted `<data_dir>/pilot_tasks.json` into `rt.scheduler` when Pilot is active.
    pub(crate) fn load_pilot_tasks_from_disk(&mut self) {
        let data_dir = self.runtime.data_dir.clone();
        let path = pilot_tasks_file_path(&data_dir);
        let raw = match super::ipc_v4::read_bounded_regular_file(
            &path,
            MAX_TASKS_FILE_BYTES,
            "pilot tasks",
        ) {
            Ok(Some(content)) => content,
            Ok(None) => return,
            Err(err) => {
                eprintln!("[aether-pilot] warning: {err}");
                return;
            }
        };
        if raw.trim().is_empty() {
            return;
        }
        let mut slot = self.pilot_lock();
        let Some(rt) = slot.runtime_mut() else {
            return;
        };
        if let Err(err) = rt.scheduler.import_json(&raw) {
            eprintln!("[aether-pilot] warning: failed to import pilot tasks: {err}");
        }
    }

    /// Persists `<data_dir>/pilot_tasks.json` atomically with hardened ACLs.
    pub(crate) fn save_pilot_tasks_to_disk(&self) -> Result<(), String> {
        let payload = {
            let slot = self.pilot_lock();
            let rt = slot
                .runtime()
                .ok_or_else(|| "Scheduled tasks are disabled in Pure mode".to_string())?;
            rt.scheduler.export_json().map_err(|e| e.to_string())?
        };
        let path = pilot_tasks_file_path(&self.runtime.data_dir);
        write_bytes_atomic(&path, payload.as_bytes())
            .map_err(|e| format!("Failed to save pilot tasks: {e}"))?;
        harden_sensitive_file(&path).map_err(|err| {
            let _ = std::fs::remove_file(&path);
            format!(
                "Refusing to persist pilot tasks without hardened ACL on {}: {err}",
                path.display()
            )
        })?;
        let _ = self
            .proxy
            .send_event(crate::events::UserEvent::PilotStateReloadBroadcast {
                source_window_id: self.window_id,
                kind: "tasks".to_string(),
            });
        Ok(())
    }

    /// Halts all running scheduled tasks (called on downgrade to `Pure`).
    pub(crate) fn stop_all_scheduled_tasks(&mut self) {
        if let Some(rt) = self.pilot_lock().runtime_mut() {
            rt.scheduler.stop_all();
        }
    }

    /// Lists all configured scheduled Pilot tasks (fail-closed in `Pure`).
    pub(crate) fn handle_pilot_tasks_list(&self) -> Value {
        let tasks = {
            let slot = self.pilot_lock();
            slot.runtime().map(|rt| tasks_to_json(&rt.scheduler.list()))
        };
        match tasks {
            Some(tasks) => json!({ "ok": true, "tasks": tasks }),
            None => json!({ "ok": false, "error": "Scheduled tasks are disabled in Pure mode" }),
        }
    }

    /// Validates, persists, and emits updates for a scheduled Pilot task (rolling back on disk error).
    pub(crate) fn handle_pilot_tasks_upsert(&mut self, args: &[Value]) -> Value {
        if self.pilot_is_dormant() {
            return json!({ "ok": false, "error": "Scheduled tasks are disabled in Pure mode" });
        }
        let Some(raw) = args.first() else {
            return json!({ "ok": false, "error": "Missing scheduled task payload" });
        };
        let default_ws = self.tab_state.active_workspace_id.clone();
        let mut task = match parse_task_input(raw, &default_ws) {
            Ok(t) => t,
            Err(err) => return json!({ "ok": false, "error": err }),
        };
        if self.workspace_is_private_or_strict(&task.workspace_id) {
            return json!({
                "ok": false,
                "error": format!("Scheduled tasks cannot run in private or strict workspace '{}'", task.workspace_id)
            });
        }
        let (prev_scheduler, saved) = {
            let mut slot = self.pilot_lock();
            let Some(rt) = slot.runtime_mut() else {
                return json!({ "ok": false, "error": "Scheduled tasks are disabled in Pure mode" });
            };
            if rt.skills.get(&task.skill_id).is_none() {
                return json!({
                    "ok": false,
                    "error": format!("Skill not found: {}", task.skill_id)
                });
            }
            if let Some(existing) = rt.scheduler.get(&task.id) {
                task.last_run_status = existing.last_run_status;
                task.last_run_at_unix = existing.last_run_at_unix;
                task.pending_checkpoint_reason = existing.pending_checkpoint_reason.clone();
            }
            let prev = rt.scheduler.clone();
            match rt.scheduler.upsert(task) {
                Ok(s) => (prev, s),
                Err(err) => return json!({ "ok": false, "error": err.to_string() }),
            }
        };
        if let Err(err) = self.save_pilot_tasks_to_disk() {
            if let Some(rt) = self.pilot_lock().runtime_mut() {
                rt.scheduler = prev_scheduler;
            }
            return json!({ "ok": false, "error": err });
        }
        let tasks = self
            .pilot_lock()
            .runtime()
            .map(|rt| rt.scheduler.list())
            .unwrap_or_default();
        let tasks_val = tasks_to_json(&tasks);
        self.emit(
            "event:pilot-task-event",
            json!({
                "event": "upsert",
                "task": saved,
                "tasks": tasks_val,
                "reason": Value::Null,
            }),
        );
        json!({ "ok": true, "task": saved, "tasks": tasks_val })
    }

    /// Deletes a scheduled Pilot task (rolling back if disk persistence fails).
    pub(crate) fn handle_pilot_tasks_delete(&mut self, args: &[Value]) -> Value {
        if self.pilot_is_dormant() {
            return json!({ "ok": false, "error": "Scheduled tasks are disabled in Pure mode" });
        }
        let id = args
            .first()
            .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|i| i.as_str())))
            .map(str::trim)
            .unwrap_or("");
        if id.is_empty() {
            return json!({ "ok": false, "error": "Missing scheduled task id" });
        }
        let prev_scheduler = {
            let mut slot = self.pilot_lock();
            let Some(rt) = slot.runtime_mut() else {
                return json!({ "ok": false, "error": "Scheduled tasks are disabled in Pure mode" });
            };
            let prev = rt.scheduler.clone();
            if let Err(err) = rt.scheduler.delete(id) {
                return json!({ "ok": false, "error": err.to_string() });
            }
            prev
        };
        if let Err(err) = self.save_pilot_tasks_to_disk() {
            if let Some(rt) = self.pilot_lock().runtime_mut() {
                rt.scheduler = prev_scheduler;
            }
            return json!({ "ok": false, "error": err });
        }
        let tasks = self
            .pilot_lock()
            .runtime()
            .map(|rt| rt.scheduler.list())
            .unwrap_or_default();
        let tasks_val = tasks_to_json(&tasks);
        self.emit(
            "event:pilot-task-event",
            json!({
                "event": "delete",
                "task": Value::Null,
                "deletedId": id,
                "tasks": tasks_val,
                "reason": Value::Null,
            }),
        );
        json!({ "ok": true, "deleted": true, "deletedId": id, "tasks": tasks_val })
    }

    /// Pauses or resumes a scheduled Pilot task (rolling back if disk persistence fails).
    pub(crate) fn handle_pilot_tasks_pause(&mut self, args: &[Value]) -> Value {
        if self.pilot_is_dormant() {
            return json!({ "ok": false, "error": "Scheduled tasks are disabled in Pure mode" });
        }
        let Some(obj) = args.first().and_then(|v| v.as_object()) else {
            return json!({ "ok": false, "error": "Expected { id, paused } payload" });
        };
        let id = obj
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        if id.is_empty() {
            return json!({ "ok": false, "error": "Missing scheduled task id" });
        }
        let Some(paused) = obj.get("paused").and_then(|v| v.as_bool()) else {
            return json!({ "ok": false, "error": "Missing boolean paused flag" });
        };
        let (prev_scheduler, updated) = {
            let mut slot = self.pilot_lock();
            let Some(rt) = slot.runtime_mut() else {
                return json!({ "ok": false, "error": "Scheduled tasks are disabled in Pure mode" });
            };
            let prev = rt.scheduler.clone();
            match rt.scheduler.set_paused(id, paused) {
                Ok(t) => (prev, t),
                Err(err) => return json!({ "ok": false, "error": err.to_string() }),
            }
        };
        if let Err(err) = self.save_pilot_tasks_to_disk() {
            if let Some(rt) = self.pilot_lock().runtime_mut() {
                rt.scheduler = prev_scheduler;
            }
            return json!({ "ok": false, "error": err });
        }
        let tasks = self
            .pilot_lock()
            .runtime()
            .map(|rt| rt.scheduler.list())
            .unwrap_or_default();
        let tasks_val = tasks_to_json(&tasks);
        let event_name = if paused { "pause" } else { "resume" };
        self.emit(
            "event:pilot-task-event",
            json!({
                "event": event_name,
                "task": updated,
                "tasks": tasks_val,
                "reason": updated.pending_checkpoint_reason,
            }),
        );
        json!({ "ok": true, "task": updated, "tasks": tasks_val })
    }

    /// Evaluates due scheduled tasks under [`UnifiedActionPolicy`], executing policy-allowed
    /// low-risk skills through the bounded skill runner and auto-pausing any Tier-2/Tier-3 step.
    pub(crate) fn tick_scheduled_pilot_tasks(&mut self, window: &Window) {
        let posture = self.pilot_posture();
        if posture != PilotPosture::Pilot {
            return;
        }
        let now_unix = now_millis() / 1000;
        let due_tasks = {
            let slot = self.pilot_lock();
            match slot.runtime() {
                Some(rt) => rt.scheduler.evaluate_due_tasks(now_unix, posture),
                None => return,
            }
        };
        if due_tasks.is_empty() {
            return;
        }

        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();
        let mut events_to_emit = Vec::new();
        let mut allowed_runs: Vec<(String, ScheduledPilotTask, PilotSkillManifest)> = Vec::new();
        for task in due_tasks {
            let ws_ctx = self.workspace_policy_context(&task.workspace_id);
            let is_forgetful = task
                .allowed_origins
                .iter()
                .any(|origin| super::forgetful::is_url_forgetful(origin, &forgetful_domains));
            let tab_privacy = TabPrivacyContext {
                is_private: ws_ctx.is_private,
                is_forgetful,
                strict_isolation: ws_ctx.strict_isolation,
            };

            let mut slot = self.pilot_lock();
            let Some(rt) = slot.runtime_mut() else {
                break;
            };
            let Some(skill) = rt.skills.get(&task.skill_id).cloned() else {
                let decision = UnifiedPolicyDecision::Denied {
                    reason: format!("Skill '{}' no longer exists", task.skill_id),
                };
                let _ = rt
                    .scheduler
                    .apply_headless_policy_decision(&task.id, &decision);
                if let Some(updated) = rt.scheduler.get(&task.id).cloned() {
                    events_to_emit.push(("denied", updated, Some(decision)));
                }
                continue;
            };

            if rt.scheduler.begin_run(&task.id, now_unix).is_err() {
                continue;
            }

            let target_url = task.allowed_origins.first().cloned();
            let mut halting_decision: Option<UnifiedPolicyDecision> = None;
            for tool in &skill.allowed_tools {
                let base_kind = tool_to_action_kind(tool);
                let action_kind = action_kind_for_min_tier(base_kind, skill.min_tier_override);
                let decision = evaluate_scheduled_task_headless_step(
                    &task,
                    HeadlessStepSpec {
                        posture,
                        workspace: ws_ctx,
                        tab_privacy,
                        action_kind,
                        tool_name: tool,
                        target_url: target_url.clone(),
                    },
                    &rt.firewall.taint_tracker,
                );
                if !matches!(decision, UnifiedPolicyDecision::Allowed) {
                    halting_decision = Some(decision);
                    break;
                }
            }

            if let Some(decision) = halting_decision {
                let status = rt
                    .scheduler
                    .apply_headless_policy_decision(&task.id, &decision)
                    .unwrap_or(ScheduledTaskStatus::Failed);
                let action = if status == ScheduledTaskStatus::PausedForCheckpoint {
                    "paused-checkpoint"
                } else {
                    "denied"
                };
                if let Some(updated) = rt.scheduler.get(&task.id).cloned() {
                    events_to_emit.push((action, updated, Some(decision)));
                }
            } else {
                allowed_runs.push((task.id.clone(), task, skill));
            }
        }

        for (task_id, task, skill) in allowed_runs {
            if self.pilot_is_dormant() {
                break;
            }
            let goal = format!("Scheduled run for task '{}' ({})", task.name, skill.name);
            let run_res = self.run_skill_for_scheduled_task(
                &skill.id,
                &goal,
                &task.workspace_id,
                &task.allowed_origins,
                task.max_steps,
                task.max_duration_secs,
                &task.id,
                Some(window),
            );
            let run_ok = run_res.get("ok").and_then(Value::as_bool).unwrap_or(false);
            let finished_unix = now_millis() / 1000;
            let err_msg = run_res
                .get("error")
                .and_then(Value::as_str)
                .map(str::to_string);
            {
                let mut slot = self.pilot_lock();
                if let Some(rt) = slot.runtime_mut() {
                    if run_ok {
                        let _ = rt.scheduler.finish_run(
                            &task_id,
                            ScheduledTaskStatus::Completed,
                            finished_unix,
                        );
                    } else {
                        let decision = UnifiedPolicyDecision::PauseForCheckpoint {
                            tier: RiskTier::Tier1LowRisk,
                            reason: err_msg.unwrap_or_else(|| {
                                "Headless background skill execution requires an active Aether Work session"
                                    .to_string()
                            }),
                        };
                        let _ = rt
                            .scheduler
                            .apply_headless_policy_decision(&task_id, &decision);
                    }
                    if let Some(updated) = rt.scheduler.get(&task_id).cloned() {
                        let ev_name = if run_ok {
                            "completed"
                        } else {
                            "paused-checkpoint"
                        };
                        events_to_emit.push((ev_name, updated, None));
                    }
                }
            }
        }

        if !events_to_emit.is_empty() {
            if let Err(err) = self.save_pilot_tasks_to_disk() {
                eprintln!("[aether-pilot] warning: failed to save ticked pilot tasks: {err}");
            }
            let tasks_val = self
                .pilot_lock()
                .runtime()
                .map(|rt| tasks_to_json(&rt.scheduler.list()))
                .unwrap_or_else(|| json!([]));
            for (event_name, task, decision) in events_to_emit {
                let mut payload = json!({
                    "event": event_name,
                    "task": task,
                    "tasks": tasks_val,
                    "reason": task.pending_checkpoint_reason,
                });
                if let Some(dec) = decision {
                    payload["decision"] = json!(dec);
                }
                self.emit("event:pilot-task-event", payload);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_runtime::AppRuntime;
    use std::sync::Arc;
    use uuid::Uuid;

    fn make_task_test_engine() -> (
        PathBuf,
        tao::event_loop::EventLoop<crate::events::UserEvent>,
        BrowserEngine,
    ) {
        let dir = std::env::temp_dir().join(format!("aether-task-sched-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut builder =
            tao::event_loop::EventLoopBuilder::<crate::events::UserEvent>::with_user_event();
        #[cfg(target_os = "windows")]
        {
            use tao::platform::windows::EventLoopBuilderExtWindows;
            builder.with_any_thread(true);
        }
        let event_loop = builder.build();
        let proxy = event_loop.create_proxy();
        let runtime = AppRuntime::initialize(dir.clone(), proxy.clone(), false);
        let engine = BrowserEngine::new_with_runtime(Arc::clone(&runtime), proxy, false, None);
        engine.pilot_lock().transition(PilotPosture::Pilot);
        (dir, event_loop, engine)
    }

    #[test]
    fn task_scheduler_auto_pauses_tier2_headless_and_stops_in_pure() {
        let (dir, _el, mut engine) = make_task_test_engine();
        let upsert = engine.handle_pilot_tasks_upsert(&[json!({
            "id": "form-watch",
            "name": "Form Monitor",
            "skillId": "form-helper",
            "scheduleExpr": "every:10m",
            "workspaceId": "ws-default",
            "maxSteps": 5,
            "maxDurationSecs": 60,
            "allowedOrigins": ["https://example.com"]
        })]);
        assert_eq!(upsert["ok"], json!(true));
        assert!(pilot_tasks_file_path(&dir).is_file());

        // Headless tick must auto-pause form-helper (Tier-2+) instead of silently approving.
        let window = tao::window::WindowBuilder::new()
            .with_visible(false)
            .build(&_el)
            .unwrap();
        engine.tick_scheduled_pilot_tasks(&window);
        let listed = engine.handle_pilot_tasks_list();
        assert_eq!(listed["ok"], json!(true));
        let task = &listed["tasks"][0];
        assert_eq!(task["lastRunStatus"], json!("paused-checkpoint"));
        assert!(task["pendingCheckpointReason"].is_string());

        // Caller-supplied status/checkpoint fields cannot spoof server-side state on create or update.
        let spoof = engine.handle_pilot_tasks_upsert(&[json!({
            "id": "spoof-check",
            "name": "Spoof Test",
            "skillId": "compare-tabs",
            "scheduleExpr": "every:10m",
            "workspaceId": "ws-default",
            "lastRunStatus": "completed",
            "lastRunAtUnix": 999999,
            "pendingCheckpointReason": "spoofed"
        })]);
        assert_eq!(spoof["ok"], json!(true));
        assert_eq!(spoof["task"]["lastRunStatus"], json!("idle"));
        assert!(spoof["task"]["lastRunAtUnix"].is_null());
        assert!(spoof["task"]["pendingCheckpointReason"].is_null());

        // Existing server-side paused-checkpoint status is preserved across user updates.
        let updated = engine.handle_pilot_tasks_upsert(&[json!({
            "id": "form-watch",
            "name": "Form Monitor Renamed",
            "skillId": "form-helper",
            "scheduleExpr": "every:15m",
            "workspaceId": "ws-default",
            "maxSteps": 5,
            "maxDurationSecs": 60,
            "allowedOrigins": ["https://example.com"],
            "lastRunStatus": "completed",
            "pendingCheckpointReason": "spoofed"
        })]);
        assert_eq!(updated["ok"], json!(true));
        assert_eq!(updated["task"]["lastRunStatus"], json!("paused-checkpoint"));
        assert!(updated["task"]["pendingCheckpointReason"]
            .as_str()
            .is_some_and(|s| s != "spoofed"));

        // Unpausing must NOT bypass an unresolved PausedForCheckpoint state.
        {
            let mut slot = engine.pilot_lock();
            let rt = slot.runtime_mut().unwrap();
            let preserved = rt.scheduler.set_paused("form-watch", false).unwrap();
            assert_eq!(
                preserved.last_run_status,
                ScheduledTaskStatus::PausedForCheckpoint
            );
            assert!(rt.scheduler.begin_run("form-watch", 1000).is_err());
        }
        // Pure mode stops running tasks and fails closed.
        let _ = engine.handle_pilot_tasks_upsert(&[json!({
            "id": "safe-watch",
            "name": "Safe Monitor",
            "skillId": "form-helper",
            "scheduleExpr": "every:15m",
            "workspaceId": "ws-default",
            "maxSteps": 5,
            "maxDurationSecs": 60,
            "allowedOrigins": ["https://example.com"]
        })]);
        {
            let mut slot = engine.pilot_lock();
            let rt = slot.runtime_mut().unwrap();
            rt.scheduler.begin_run("safe-watch", 1000).unwrap();
        }
        engine.stop_all_scheduled_tasks();
        assert_eq!(
            engine
                .pilot_lock()
                .runtime()
                .unwrap()
                .scheduler
                .get("safe-watch")
                .unwrap()
                .last_run_status,
            ScheduledTaskStatus::Paused
        );

        engine.pilot_lock().transition(PilotPosture::Pure);
        assert_eq!(engine.handle_pilot_tasks_list()["ok"], json!(false));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn task_scheduler_rejects_private_workspace_and_rolls_back_on_disk_failure() {
        let (dir, _el, mut engine) = make_task_test_engine();
        let priv_res = engine.handle_pilot_tasks_upsert(&[json!({
            "id": "priv-task",
            "name": "Private Nope",
            "skillId": "compare-tabs",
            "scheduleExpr": "every:10m",
            "workspaceId": "ws-private"
        })]);
        assert_eq!(priv_res["ok"], json!(false));

        let priv_prefix_res = engine.handle_pilot_tasks_upsert(&[json!({
            "id": "priv-prefix-task",
            "name": "Private Prefix Nope",
            "skillId": "compare-tabs",
            "scheduleExpr": "every:10m",
            "workspaceId": "private:ephemeral-1"
        })]);
        assert_eq!(priv_prefix_res["ok"], json!(false));

        // Force save_pilot_tasks_to_disk() to fail by placing a directory at the target file path.
        std::fs::create_dir_all(pilot_tasks_file_path(&dir)).unwrap();
        let fail_res = engine.handle_pilot_tasks_upsert(&[json!({
            "id": "rollback-me",
            "name": "Rollback Task",
            "skillId": "compare-tabs",
            "scheduleExpr": "every:10m",
            "workspaceId": "ws-default"
        })]);
        assert_eq!(fail_res["ok"], json!(false));
        assert!(engine
            .pilot_lock()
            .runtime()
            .unwrap()
            .scheduler
            .get("rollback-me")
            .is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn task_scheduler_never_reports_completed_when_headless_runs_zero_tools() {
        let (dir, _el, mut engine) = make_task_test_engine();
        let upsert = engine.handle_pilot_tasks_upsert(&[json!({
            "id": "read-only-watch",
            "name": "Read-Only Watch",
            "skillId": "compare-tabs",
            "scheduleExpr": "every:10m",
            "workspaceId": "ws-default",
            "maxSteps": 4,
            "maxDurationSecs": 60,
            "allowedOrigins": ["https://example.com"]
        })]);
        assert_eq!(upsert["ok"], json!(true));

        let window = tao::window::WindowBuilder::new()
            .with_visible(false)
            .build(&_el)
            .unwrap();
        engine.tick_scheduled_pilot_tasks(&window);
        let listed = engine.handle_pilot_tasks_list();
        assert_eq!(listed["ok"], json!(true));
        let task = &listed["tasks"][0];
        assert_eq!(task["lastRunStatus"], json!("paused-checkpoint"));
        assert!(task["pendingCheckpointReason"].is_string());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
