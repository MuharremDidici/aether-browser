//! Bounded in-browser ReAct agent loop (`PilotPosture::Pilot` only) coordinating
//! multi-step tool calls, 4-layer IPI firewall inspection, Layer-3 taint escalation,
//! interactive `CheckpointModal` HITL pauses, and live pre-action TOCTOU probes.

mod loop_exec;
mod policy;
mod tools;
mod tools_act;
mod tools_read;

#[cfg(test)]
mod tests;

pub(crate) use policy::{escalate_action_kind_for_tier, find_handle_tree_path};

use crate::events::UserEvent;
use aether_pilot::agent_loop::{PilotRunState, PilotRunStatus};
use aether_pilot::RiskTier;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

const MAX_GOAL_CHARS: usize = 2_000;
const MAX_TOOL_OUTPUT_CHARS: usize = 8_000;
const MAX_RETAINED_RUNS: usize = 20;
const PILOT_RUN_DEADLINE: Duration = Duration::from_secs(180);
const PILOT_TOOL_DISPATCH_TIMEOUT: Duration = Duration::from_secs(75);
const PILOT_CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(250);
const VERIFIED_TOCTOU_TTL: Duration = Duration::from_secs(5);

const ERR_POLICY_DENIED: i64 = -32003;
const ERR_NOT_FOUND: i64 = -32005;
const ERR_METHOD_NOT_FOUND: i64 = -32601;
const ERR_INVALID_PARAMS: i64 = -32602;
const ERR_INTERNAL: i64 = -32603;

type PilotToolRpcError = (i64, String, Option<Value>);
type PilotToolReply = Result<Value, PilotToolRpcError>;

/// Cross-thread request carrying a single Pilot tool invocation to the UI STA thread.
#[derive(Debug)]
pub struct PilotToolDispatchRequest {
    pub window_id: Option<tao::window::WindowId>,
    pub run_id: String,
    pub tool_name: String,
    pub arguments: Value,
    pub default_tab_id: String,
    pub responder: mpsc::Sender<PilotToolReply>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct PilotRunBounds {
    pub allowed_tools: Option<Vec<String>>,
    pub min_tier_override: Option<RiskTier>,
    pub allowed_origins: Option<Vec<String>>,
    pub scheduled_task_id: Option<String>,
    pub max_duration_secs: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct PilotRunConstraints {
    pub allowed_tools: Option<HashSet<String>>,
    pub min_tier_override: Option<RiskTier>,
    pub allowed_origins: Option<Vec<String>>,
    pub scheduled_task_id: Option<String>,
}

pub(crate) struct ActivePilotRunEntry {
    pub state: PilotRunState,
    pub cancel_flag: Arc<AtomicBool>,
    pub last_dispatch_risk_tier: Option<RiskTier>,
    pub constraints: PilotRunConstraints,
}

/// Process-wide registry of active and recent bounded Pilot runs.
pub(crate) static ACTIVE_PILOT_RUNS: LazyLock<Mutex<HashMap<String, ActivePilotRunEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

type VerifiedToctouKey = (String, String, String);
type VerifiedToctouMap = HashMap<VerifiedToctouKey, ([u8; 32], Instant)>;

/// Single-use in-process record written ONLY by `verify_handle_live_async`'s completion callback
/// so the re-dispatched UI event cannot bypass live DOM verification or be forged by an LLM.
static VERIFIED_TOCTOU_HANDLES: LazyLock<Mutex<VerifiedToctouMap>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) fn record_verified_toctou(run_id: &str, tab_id: &str, handle: &str, dom_hash: [u8; 32]) {
    if let Ok(mut map) = VERIFIED_TOCTOU_HANDLES.lock() {
        let now = Instant::now();
        map.retain(|_, (_, ts)| now.duration_since(*ts) < VERIFIED_TOCTOU_TTL);
        map.insert(
            (run_id.to_string(), tab_id.to_string(), handle.to_string()),
            (dom_hash, now),
        );
    }
}

pub(super) fn take_verified_toctou(
    run_id: &str,
    tab_id: &str,
    handle: &str,
    expected_hash: [u8; 32],
) -> bool {
    let Ok(mut map) = VERIFIED_TOCTOU_HANDLES.lock() else {
        return false;
    };
    let now = Instant::now();
    map.retain(|_, (_, ts)| now.duration_since(*ts) < VERIFIED_TOCTOU_TTL);
    let key = (run_id.to_string(), tab_id.to_string(), handle.to_string());
    if let Some((verified_hash, ts)) = map.remove(&key) {
        verified_hash == expected_hash && now.duration_since(ts) < VERIFIED_TOCTOU_TTL
    } else {
        false
    }
}

/// Immediately signals cancellation to all in-flight Pilot runs (e.g., on Pure/Assist downgrade,
/// Panic Burn, or browser shutdown) and returns the sorted IDs of all newly cancelled runs so
/// callers can reject any matching pending HITL checkpoints.
pub fn cancel_all_pilot_runs() -> Vec<String> {
    let Ok(mut map) = ACTIVE_PILOT_RUNS.lock() else {
        return Vec::new();
    };
    let mut cancelled_ids = Vec::new();
    for (run_id, entry) in map.iter_mut() {
        let was_active = !entry.state.status.is_terminal();
        entry.cancel_flag.store(true, Ordering::Release);
        if was_active {
            entry.state.status = PilotRunStatus::Cancelled;
            if entry.state.error.is_none() {
                entry.state.error = Some("Cancelled".to_string());
            }
            cancelled_ids.push(run_id.clone());
        }
    }
    cancelled_ids.sort();
    cancelled_ids
}

/// Returns `true` when the given Pilot run has been cancelled or reached a terminal state.
pub(super) fn is_run_cancelled(run_id: &str) -> bool {
    let Ok(map) = ACTIVE_PILOT_RUNS.lock() else {
        return true;
    };
    match map.get(run_id) {
        Some(entry) => {
            entry.cancel_flag.load(Ordering::Acquire) || entry.state.status.is_terminal()
        }
        None => false,
    }
}

pub(super) fn set_last_dispatch_risk_tier(run_id: &str, tier: RiskTier) {
    if let Ok(mut map) = ACTIVE_PILOT_RUNS.lock() {
        if let Some(entry) = map.get_mut(run_id) {
            entry.last_dispatch_risk_tier = Some(tier);
        }
    }
}

pub(super) fn take_last_dispatch_risk_tier(run_id: &str) -> Option<RiskTier> {
    ACTIVE_PILOT_RUNS
        .lock()
        .ok()?
        .get_mut(run_id)?
        .last_dispatch_risk_tier
        .take()
}

pub(super) fn insert_active_run(
    state: PilotRunState,
    cancel_flag: Arc<AtomicBool>,
    constraints: PilotRunConstraints,
) {
    let Ok(mut map) = ACTIVE_PILOT_RUNS.lock() else {
        return;
    };
    if map.len() >= MAX_RETAINED_RUNS {
        let terminal_ids: Vec<String> = map
            .iter()
            .filter(|(_, e)| e.state.status.is_terminal())
            .map(|(id, _)| id.clone())
            .collect();
        for id in terminal_ids {
            if map.len() < MAX_RETAINED_RUNS {
                break;
            }
            map.remove(&id);
        }
    }
    let run_id = state.run_id.clone();
    map.insert(
        run_id,
        ActivePilotRunEntry {
            state,
            cancel_flag,
            last_dispatch_risk_tier: None,
            constraints,
        },
    );
}

pub(super) fn run_constraints(run_id: &str) -> PilotRunConstraints {
    let Ok(map) = ACTIVE_PILOT_RUNS.lock() else {
        return PilotRunConstraints::default();
    };
    map.get(run_id)
        .map(|entry| entry.constraints.clone())
        .unwrap_or_default()
}

pub(super) fn update_run_state(
    run_id: &str,
    updater: impl FnOnce(&mut PilotRunState),
) -> Option<PilotRunState> {
    let mut map = ACTIVE_PILOT_RUNS.lock().ok()?;
    let entry = map.get_mut(run_id)?;
    updater(&mut entry.state);
    Some(entry.state.clone())
}

pub(super) fn snapshot_run_state(run_id: &str) -> Option<PilotRunState> {
    let map = ACTIVE_PILOT_RUNS.lock().ok()?;
    map.get(run_id).map(|e| e.state.clone())
}

pub(super) fn emit_run_state(
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    window_id: Option<tao::window::WindowId>,
    state: &PilotRunState,
) {
    if let Some(wid) = window_id {
        let _ = proxy.send_event(UserEvent::EmitEvent {
            window_id: wid,
            channel: "event:pilot-step-updated".to_string(),
            payload: json!(state),
        });
    }
}

pub(super) fn truncate_chars(raw: &str, max_chars: usize) -> String {
    let count = raw.chars().count();
    if count <= max_chars {
        return raw.to_string();
    }
    let mut clipped: String = raw.chars().take(max_chars).collect();
    clipped.push_str("\n[truncated]");
    clipped
}

pub(super) fn extract_run_id_arg(args: &[Value]) -> Option<String> {
    args.first()
        .and_then(|v| {
            v.as_str()
                .or_else(|| v.get("runId").and_then(|r| r.as_str()))
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

pub(super) fn compute_target_hash(target: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(b"aether-pilot:target:v1:");
    hasher.update(target.as_bytes());
    hasher.finalize().into()
}

#[cfg(test)]
mod cancel_return_tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn cancel_all_pilot_runs_returns_only_newly_cancelled_ids() {
        let active_id = format!("test-cancel-ret-active-{}", Uuid::new_v4().simple());
        let terminal_id = format!("test-cancel-ret-done-{}", Uuid::new_v4().simple());
        let active_flag = Arc::new(AtomicBool::new(false));
        let terminal_flag = Arc::new(AtomicBool::new(false));

        let mut active_state = PilotRunState::new(active_id.clone(), "tab-1", "active", 4);
        active_state.status = PilotRunStatus::Running;
        insert_active_run(
            active_state,
            Arc::clone(&active_flag),
            PilotRunConstraints::default(),
        );

        let mut terminal_state = PilotRunState::new(terminal_id.clone(), "tab-2", "done", 4);
        terminal_state.status = PilotRunStatus::Completed;
        insert_active_run(
            terminal_state,
            Arc::clone(&terminal_flag),
            PilotRunConstraints::default(),
        );

        let cancelled = cancel_all_pilot_runs();
        assert!(cancelled.contains(&active_id));
        assert!(!cancelled.contains(&terminal_id));
        assert!(active_flag.load(Ordering::Acquire));

        if let Ok(mut map) = ACTIVE_PILOT_RUNS.lock() {
            map.remove(&active_id);
            map.remove(&terminal_id);
        }
    }
}
