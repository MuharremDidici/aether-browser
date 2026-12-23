//! Bounded scheduler for recurring Pilot tasks with strict cadence floors,
//! step/duration caps, origin allowlists, and mandatory headless checkpoint pausing.

use crate::agent_loop::HARD_PILOT_MAX_STEPS;
use crate::firewall::{canonical_origin, sanitize_hidden_unicode_and_beacons};
use crate::policy::UnifiedPolicyDecision;
use crate::PilotPosture;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;

const MIN_TASK_ID_LEN: usize = 2;
const MAX_TASK_ID_LEN: usize = 64;
const MAX_TASK_NAME_LEN: usize = 120;
const MAX_SCHEDULED_TASKS: usize = 64;
const MIN_DURATION_SECS: u64 = 10;
const MAX_DURATION_SECS: u64 = 300;
const MIN_CADENCE_SECS: u64 = 300;
const MIN_EVERY_MINUTES: u64 = 5;
const MAX_EVERY_MINUTES: u64 = 10_080;
const MIN_EVERY_HOURS: u64 = 1;
const MAX_EVERY_HOURS: u64 = 168;

/// Lifecycle state of a [`ScheduledPilotTask`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScheduledTaskStatus {
    /// Ready to execute on the next due tick.
    Idle,
    /// Currently running.
    Running,
    /// Halted awaiting human approval of a Tier-2/Tier-3 action.
    #[serde(rename = "paused-checkpoint")]
    PausedForCheckpoint,
    /// Last run completed successfully.
    Completed,
    /// Last run stopped because step or duration budget was exhausted.
    BudgetExhausted,
    /// Last run failed or was denied by policy.
    Failed,
    /// Paused by the user or posture downgrade.
    Paused,
}

/// Validated, bounded recurring Pilot task specification and runtime status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledPilotTask {
    /// Stable lowercase identifier matching `[a-z0-9][a-z0-9-_]*` (2..=64 chars).
    pub id: String,
    /// Human-readable task name.
    pub name: String,
    /// Target Pilot skill ID invoked when due.
    pub skill_id: String,
    /// Schedule expression (`"every:Nm"`, `"every:Nh"`, or 5-field cron with cadence >= 300s).
    pub schedule_expr: String,
    /// Target non-private workspace ID.
    pub workspace_id: String,
    /// Hard step cap (`1..=12`).
    pub max_steps: u32,
    /// Hard wall-clock cap in seconds (`10..=300`).
    pub max_duration_secs: u64,
    /// Canonical origin allowlist for outbound/mutating actions.
    pub allowed_origins: Vec<String>,
    /// Whether this task may be scheduled when in `Pilot` posture.
    pub enabled: bool,
    /// Last observed lifecycle state.
    pub last_run_status: ScheduledTaskStatus,
    /// Unix timestamp (seconds) when the task last started or completed.
    pub last_run_at_unix: Option<u64>,
    /// Reason stored when paused for a HITL checkpoint or denied by policy.
    pub pending_checkpoint_reason: Option<String>,
}

/// Errors produced by schedule validation and [`BoundedScheduler`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SchedulerError {
    /// Task specification violated ID, budget, origin, or privacy constraints.
    InvalidSpec(String),
    /// Schedule expression syntax or minimum cadence floor was violated.
    InvalidSchedule(String),
    /// Operation is invalid in the task's current lifecycle state.
    InvalidState(ScheduledTaskStatus),
    /// Requested task ID does not exist.
    NotFound(String),
    /// JSON import/export failure.
    Serialization(String),
}

impl fmt::Display for SchedulerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSpec(msg) => write!(f, "invalid scheduled task spec: {msg}"),
            Self::InvalidSchedule(msg) => write!(f, "invalid schedule expression: {msg}"),
            Self::InvalidState(st) => write!(f, "invalid scheduled task state: {st:?}"),
            Self::NotFound(id) => write!(f, "scheduled task not found: {id}"),
            Self::Serialization(msg) => write!(f, "scheduler serialization error: {msg}"),
        }
    }
}

impl std::error::Error for SchedulerError {}

fn parse_cron_field_values(field: &str, min: u32, max: u32) -> Result<Vec<u32>, SchedulerError> {
    if field.is_empty() {
        return Err(SchedulerError::InvalidSchedule("empty cron field".into()));
    }
    let mut values = Vec::new();
    for part in field.split(',') {
        let (range_part, step) = match part.split_once('/') {
            Some((r, s)) => {
                let parsed_step = s.parse::<u32>().map_err(|_| {
                    SchedulerError::InvalidSchedule(format!("invalid cron step '{s}'"))
                })?;
                if parsed_step == 0 {
                    return Err(SchedulerError::InvalidSchedule(
                        "cron step must be >= 1".into(),
                    ));
                }
                (r, parsed_step)
            }
            None => (part, 1u32),
        };
        let (start, end) = if range_part == "*" {
            (min, max)
        } else if let Some((a, b)) = range_part.split_once('-') {
            let start = a.parse::<u32>().map_err(|_| {
                SchedulerError::InvalidSchedule(format!("invalid cron value '{a}'"))
            })?;
            let end = b.parse::<u32>().map_err(|_| {
                SchedulerError::InvalidSchedule(format!("invalid cron value '{b}'"))
            })?;
            if start < min || end > max || start > end {
                return Err(SchedulerError::InvalidSchedule(format!(
                    "cron range '{range_part}' out of bounds {min}..={max}"
                )));
            }
            (start, end)
        } else {
            let single = range_part.parse::<u32>().map_err(|_| {
                SchedulerError::InvalidSchedule(format!("invalid cron value '{range_part}'"))
            })?;
            if single < min || single > max {
                return Err(SchedulerError::InvalidSchedule(format!(
                    "cron value '{single}' out of bounds {min}..={max}"
                )));
            }
            // Standard cron treats "single/step" as starting at `single` up to `max`.
            let end = if part.contains('/') { max } else { single };
            (single, end)
        };
        let mut cur = start;
        while cur <= end {
            if !values.contains(&cur) {
                values.push(cur);
            }
            match cur.checked_add(step) {
                Some(next) => cur = next,
                None => break,
            }
        }
    }
    values.sort_unstable();
    if values.is_empty() {
        return Err(SchedulerError::InvalidSchedule(format!(
            "cron field '{field}' produced no values"
        )));
    }
    Ok(values)
}

fn min_circular_gap(sorted: &[u32], modulus: u32) -> u32 {
    if sorted.len() <= 1 {
        return modulus;
    }
    let mut best = modulus;
    for pair in sorted.windows(2) {
        best = best.min(pair[1] - pair[0]);
    }
    let wrap = modulus.saturating_sub(sorted[sorted.len() - 1]) + sorted[0];
    best.min(wrap)
}

/// Validates `"every:Nm"` (`5..=10080`), `"every:Nh"` (`1..=168`), or a 5-field cron expression
/// and returns its minimum firing cadence in seconds (`>= 300`).
pub fn validate_schedule_expr(expr: &str) -> Result<u64, SchedulerError> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return Err(SchedulerError::InvalidSchedule(
            "schedule expression cannot be empty".into(),
        ));
    }

    if trimmed
        .get(..6)
        .is_some_and(|p| p.eq_ignore_ascii_case("every:"))
    {
        let rest = trimmed[6..].trim();
        if let Some(num_str) = rest.strip_suffix('m').or_else(|| rest.strip_suffix('M')) {
            let mins = num_str.trim().parse::<u64>().map_err(|_| {
                SchedulerError::InvalidSchedule(format!("invalid minute interval '{trimmed}'"))
            })?;
            if !(MIN_EVERY_MINUTES..=MAX_EVERY_MINUTES).contains(&mins) {
                return Err(SchedulerError::InvalidSchedule(format!(
                    "every:Nm must be in {MIN_EVERY_MINUTES}..={MAX_EVERY_MINUTES}"
                )));
            }
            return Ok(mins * 60);
        }
        if let Some(num_str) = rest.strip_suffix('h').or_else(|| rest.strip_suffix('H')) {
            let hours = num_str.trim().parse::<u64>().map_err(|_| {
                SchedulerError::InvalidSchedule(format!("invalid hour interval '{trimmed}'"))
            })?;
            if !(MIN_EVERY_HOURS..=MAX_EVERY_HOURS).contains(&hours) {
                return Err(SchedulerError::InvalidSchedule(format!(
                    "every:Nh must be in {MIN_EVERY_HOURS}..={MAX_EVERY_HOURS}"
                )));
            }
            return Ok(hours * 3600);
        }
        return Err(SchedulerError::InvalidSchedule(format!(
            "unsupported interval format '{trimmed}' (expected every:Nm or every:Nh)"
        )));
    }

    let fields: Vec<&str> = trimmed.split_ascii_whitespace().collect();
    if fields.len() != 5 {
        return Err(SchedulerError::InvalidSchedule(format!(
            "cron expression must have exactly 5 fields (got {})",
            fields.len()
        )));
    }
    let minutes = parse_cron_field_values(fields[0], 0, 59)?;
    let hours = parse_cron_field_values(fields[1], 0, 23)?;
    let _dom = parse_cron_field_values(fields[2], 1, 31)?;
    let _mon = parse_cron_field_values(fields[3], 1, 12)?;
    let _dow = parse_cron_field_values(fields[4], 0, 7)?;

    let cadence_secs = if minutes.len() > 1 {
        u64::from(min_circular_gap(&minutes, 60)) * 60
    } else if hours.len() > 1 {
        u64::from(min_circular_gap(&hours, 24)) * 3600
    } else {
        86_400
    };
    if cadence_secs < MIN_CADENCE_SECS {
        return Err(SchedulerError::InvalidSchedule(format!(
            "schedule cadence ({cadence_secs}s) must be >= {MIN_CADENCE_SECS}s"
        )));
    }
    Ok(cadence_secs)
}

fn validate_task(task: ScheduledPilotTask) -> Result<ScheduledPilotTask, SchedulerError> {
    let id = task.id.trim();
    let id_len = id.chars().count();
    if !(MIN_TASK_ID_LEN..=MAX_TASK_ID_LEN).contains(&id_len) {
        return Err(SchedulerError::InvalidSpec(format!(
            "task id length must be {MIN_TASK_ID_LEN}..={MAX_TASK_ID_LEN} chars"
        )));
    }
    let mut id_bytes = id.bytes();
    let Some(first) = id_bytes.next() else {
        return Err(SchedulerError::InvalidSpec(
            "task id cannot be empty".into(),
        ));
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit())
        || !id_bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        return Err(SchedulerError::InvalidSpec(format!(
            "task id '{id}' must match [a-z0-9][a-z0-9-_]*"
        )));
    }

    let (clean_name, _, _) = sanitize_hidden_unicode_and_beacons(&task.name);
    let name = clean_name.trim().to_string();
    let name_len = name.chars().count();
    if name_len == 0 || name_len > MAX_TASK_NAME_LEN {
        return Err(SchedulerError::InvalidSpec(format!(
            "task name length must be 1..={MAX_TASK_NAME_LEN} chars"
        )));
    }

    let skill_id = task.skill_id.trim().to_string();
    if skill_id.is_empty() {
        return Err(SchedulerError::InvalidSpec(
            "task skillId cannot be empty".into(),
        ));
    }

    let workspace_id = task.workspace_id.trim().to_string();
    if workspace_id.is_empty() {
        return Err(SchedulerError::InvalidSpec(
            "task workspaceId cannot be empty".into(),
        ));
    }
    if workspace_id.eq_ignore_ascii_case("ws-private") {
        return Err(SchedulerError::InvalidSpec(
            "scheduled tasks are forbidden in ws-private".into(),
        ));
    }

    let _ = validate_schedule_expr(&task.schedule_expr)?;

    if !(1..=HARD_PILOT_MAX_STEPS).contains(&task.max_steps) {
        return Err(SchedulerError::InvalidSpec(format!(
            "task maxSteps must be in 1..={HARD_PILOT_MAX_STEPS}"
        )));
    }
    if !(MIN_DURATION_SECS..=MAX_DURATION_SECS).contains(&task.max_duration_secs) {
        return Err(SchedulerError::InvalidSpec(format!(
            "task maxDurationSecs must be in {MIN_DURATION_SECS}..={MAX_DURATION_SECS}"
        )));
    }

    let mut allowed_origins = Vec::with_capacity(task.allowed_origins.len());
    for raw_origin in &task.allowed_origins {
        let trimmed = raw_origin.trim();
        if trimmed.is_empty() {
            continue;
        }
        let origin = canonical_origin(trimmed).map_err(|_| {
            SchedulerError::InvalidSpec(format!("invalid allowed origin '{trimmed}'"))
        })?;
        if !allowed_origins.contains(&origin) {
            allowed_origins.push(origin);
        }
    }

    Ok(ScheduledPilotTask {
        id: id.to_string(),
        name,
        skill_id,
        schedule_expr: task.schedule_expr.trim().to_string(),
        workspace_id,
        max_steps: task.max_steps,
        max_duration_secs: task.max_duration_secs,
        allowed_origins,
        enabled: task.enabled,
        last_run_status: task.last_run_status,
        last_run_at_unix: task.last_run_at_unix,
        pending_checkpoint_reason: task.pending_checkpoint_reason,
    })
}

/// In-memory store and policy-gated state machine for bounded recurring Pilot tasks.
#[derive(Debug, Default, Clone)]
pub struct BoundedScheduler {
    tasks: HashMap<String, ScheduledPilotTask>,
}

impl BoundedScheduler {
    /// Creates an empty [`BoundedScheduler`] (performs zero heap allocations).
    pub fn new() -> Self {
        Self::default()
    }

    /// Validates and inserts or updates a scheduled task.
    pub fn upsert(
        &mut self,
        task: ScheduledPilotTask,
    ) -> Result<ScheduledPilotTask, SchedulerError> {
        let validated = validate_task(task)?;
        if !self.tasks.contains_key(&validated.id) && self.tasks.len() >= MAX_SCHEDULED_TASKS {
            return Err(SchedulerError::InvalidSpec(format!(
                "maximum of {MAX_SCHEDULED_TASKS} scheduled tasks reached"
            )));
        }
        self.tasks.insert(validated.id.clone(), validated.clone());
        Ok(validated)
    }

    /// Deletes a scheduled task by ID.
    pub fn delete(&mut self, id: &str) -> Result<ScheduledPilotTask, SchedulerError> {
        self.tasks
            .remove(id)
            .ok_or_else(|| SchedulerError::NotFound(id.to_string()))
    }

    /// Pauses or resumes a scheduled task.
    pub fn set_paused(
        &mut self,
        id: &str,
        paused: bool,
    ) -> Result<ScheduledPilotTask, SchedulerError> {
        let task = self
            .tasks
            .get_mut(id)
            .ok_or_else(|| SchedulerError::NotFound(id.to_string()))?;
        if paused {
            task.enabled = false;
            task.last_run_status = ScheduledTaskStatus::Paused;
        } else {
            task.enabled = true;
            if matches!(
                task.last_run_status,
                ScheduledTaskStatus::Paused | ScheduledTaskStatus::PausedForCheckpoint
            ) {
                task.last_run_status = ScheduledTaskStatus::Idle;
                task.pending_checkpoint_reason = None;
            }
        }
        Ok(task.clone())
    }

    /// Lists all scheduled tasks sorted deterministically by ID.
    pub fn list(&self) -> Vec<ScheduledPilotTask> {
        let mut items: Vec<ScheduledPilotTask> = self.tasks.values().cloned().collect();
        items.sort_by(|a, b| a.id.cmp(&b.id));
        items
    }

    /// Looks up a task by ID.
    pub fn get(&self, id: &str) -> Option<&ScheduledPilotTask> {
        self.tasks.get(id)
    }

    /// Returns tasks due at `now_unix`. Always empty unless `posture == PilotPosture::Pilot`.
    pub fn evaluate_due_tasks(
        &self,
        now_unix: u64,
        posture: PilotPosture,
    ) -> Vec<ScheduledPilotTask> {
        if posture != PilotPosture::Pilot {
            return Vec::new();
        }
        let mut due = Vec::new();
        for task in self.list() {
            if !task.enabled
                || matches!(
                    task.last_run_status,
                    ScheduledTaskStatus::Running
                        | ScheduledTaskStatus::Paused
                        | ScheduledTaskStatus::PausedForCheckpoint
                )
            {
                continue;
            }
            let Ok(cadence_secs) = validate_schedule_expr(&task.schedule_expr) else {
                continue;
            };
            let elapsed_ok = task
                .last_run_at_unix
                .is_none_or(|prev| now_unix.saturating_sub(prev) >= cadence_secs);
            if elapsed_ok {
                due.push(task);
            }
        }
        due
    }

    /// Marks an enabled, non-running task as [`ScheduledTaskStatus::Running`].
    pub fn begin_run(
        &mut self,
        id: &str,
        now_unix: u64,
    ) -> Result<ScheduledPilotTask, SchedulerError> {
        let task = self
            .tasks
            .get_mut(id)
            .ok_or_else(|| SchedulerError::NotFound(id.to_string()))?;
        if !task.enabled
            || matches!(
                task.last_run_status,
                ScheduledTaskStatus::Running
                    | ScheduledTaskStatus::Paused
                    | ScheduledTaskStatus::PausedForCheckpoint
            )
        {
            return Err(SchedulerError::InvalidState(task.last_run_status));
        }
        task.last_run_status = ScheduledTaskStatus::Running;
        task.last_run_at_unix = Some(now_unix);
        task.pending_checkpoint_reason = None;
        Ok(task.clone())
    }

    /// Applies a headless [`UnifiedPolicyDecision`] to task `id`, pausing immediately on any
    /// checkpoint requirement so no Tier-2/Tier-3 action is ever silently auto-approved.
    pub fn apply_headless_policy_decision(
        &mut self,
        id: &str,
        decision: &UnifiedPolicyDecision,
    ) -> Result<ScheduledTaskStatus, SchedulerError> {
        let task = self
            .tasks
            .get_mut(id)
            .ok_or_else(|| SchedulerError::NotFound(id.to_string()))?;
        match decision {
            UnifiedPolicyDecision::Allowed => Ok(task.last_run_status),
            UnifiedPolicyDecision::PauseForCheckpoint { reason, .. }
            | UnifiedPolicyDecision::RequiresCheckpoint { reason, .. } => {
                task.last_run_status = ScheduledTaskStatus::PausedForCheckpoint;
                task.pending_checkpoint_reason = Some(reason.clone());
                Ok(ScheduledTaskStatus::PausedForCheckpoint)
            }
            UnifiedPolicyDecision::Denied { reason } => {
                task.last_run_status = ScheduledTaskStatus::Failed;
                task.pending_checkpoint_reason = Some(reason.clone());
                Ok(ScheduledTaskStatus::Failed)
            }
        }
    }

    /// Transitions task `id` to its finished run status.
    pub fn finish_run(
        &mut self,
        id: &str,
        status: ScheduledTaskStatus,
        now_unix: u64,
    ) -> Result<ScheduledPilotTask, SchedulerError> {
        let task = self
            .tasks
            .get_mut(id)
            .ok_or_else(|| SchedulerError::NotFound(id.to_string()))?;
        task.last_run_status = status;
        task.last_run_at_unix = Some(now_unix);
        if matches!(
            status,
            ScheduledTaskStatus::Completed | ScheduledTaskStatus::Idle
        ) {
            task.pending_checkpoint_reason = None;
        }
        Ok(task.clone())
    }

    /// Stops all currently running tasks (e.g. on downgrade to `Pure`).
    pub fn stop_all(&mut self) {
        for task in self.tasks.values_mut() {
            if task.last_run_status == ScheduledTaskStatus::Running {
                task.last_run_status = ScheduledTaskStatus::Paused;
            }
        }
    }

    /// Exports all scheduled tasks as deterministic JSON.
    pub fn export_json(&self) -> Result<String, SchedulerError> {
        serde_json::to_string_pretty(&self.list())
            .map_err(|e| SchedulerError::Serialization(e.to_string()))
    }

    /// Atomically validates and imports scheduled tasks from JSON.
    pub fn import_json(&mut self, raw: &str) -> Result<usize, SchedulerError> {
        if raw.trim().is_empty() {
            return Ok(0);
        }
        let entries: Vec<ScheduledPilotTask> =
            serde_json::from_str(raw).map_err(|e| SchedulerError::Serialization(e.to_string()))?;
        let mut staged = Self::new();
        for entry in entries {
            staged.upsert(entry)?;
        }
        let count = staged.tasks.len();
        self.tasks = staged.tasks;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checkpoints::RiskTier;

    fn sample_task(id: &str, schedule_expr: &str) -> ScheduledPilotTask {
        ScheduledPilotTask {
            id: id.to_string(),
            name: "Daily Digest".to_string(),
            skill_id: "research-brief".to_string(),
            schedule_expr: schedule_expr.to_string(),
            workspace_id: "ws-default".to_string(),
            max_steps: 6,
            max_duration_secs: 120,
            allowed_origins: vec!["HTTPS://example.com/path".to_string()],
            enabled: true,
            last_run_status: ScheduledTaskStatus::Idle,
            last_run_at_unix: None,
            pending_checkpoint_reason: None,
        }
    }

    #[test]
    fn schedule_expr_validates_intervals_and_cron_floor() {
        assert_eq!(validate_schedule_expr("every:5m").unwrap(), 300);
        assert_eq!(validate_schedule_expr("every:10080m").unwrap(), 604_800);
        assert_eq!(validate_schedule_expr("every:1h").unwrap(), 3_600);
        assert_eq!(validate_schedule_expr("every:168h").unwrap(), 604_800);
        assert_eq!(validate_schedule_expr("*/5 * * * *").unwrap(), 300);
        assert_eq!(validate_schedule_expr("0 9 * * 1-5").unwrap(), 86_400);
        assert_eq!(validate_schedule_expr("0,30 * * * *").unwrap(), 1_800);

        assert!(validate_schedule_expr("every:4m").is_err());
        assert!(validate_schedule_expr("every:10081m").is_err());
        assert!(validate_schedule_expr("every:0h").is_err());
        assert!(validate_schedule_expr("every:169h").is_err());
        assert!(validate_schedule_expr("* * * * *").is_err());
        assert!(validate_schedule_expr("*/2 * * * *").is_err());
        assert!(validate_schedule_expr("0 9 * *").is_err());
        assert!(validate_schedule_expr("60 9 * * *").is_err());
    }

    #[test]
    fn status_serializes_paused_checkpoint_and_scheduler_enforces_bounds() {
        let val = serde_json::to_value(ScheduledTaskStatus::PausedForCheckpoint).unwrap();
        assert_eq!(val, serde_json::json!("paused-checkpoint"));

        let mut sched = BoundedScheduler::new();
        let saved = sched.upsert(sample_task("daily-1", "every:10m")).unwrap();
        assert_eq!(saved.allowed_origins, vec!["https://example.com"]);

        let mut bad_steps = sample_task("bad-steps", "every:10m");
        bad_steps.max_steps = 13;
        assert!(sched.upsert(bad_steps).is_err());

        let mut bad_dur = sample_task("bad-dur", "every:10m");
        bad_dur.max_duration_secs = 9;
        assert!(sched.upsert(bad_dur).is_err());

        let mut priv_ws = sample_task("priv-ws", "every:10m");
        priv_ws.workspace_id = "ws-private".to_string();
        assert!(sched.upsert(priv_ws).is_err());

        assert!(sched
            .evaluate_due_tasks(1000, PilotPosture::Pure)
            .is_empty());
        assert!(sched
            .evaluate_due_tasks(1000, PilotPosture::Assist)
            .is_empty());
        assert_eq!(sched.evaluate_due_tasks(1000, PilotPosture::Pilot).len(), 1);

        let running = sched.begin_run("daily-1", 1000).unwrap();
        assert_eq!(running.last_run_status, ScheduledTaskStatus::Running);
        let paused_st = sched
            .apply_headless_policy_decision(
                "daily-1",
                &UnifiedPolicyDecision::PauseForCheckpoint {
                    tier: RiskTier::Tier2MediumConfirm,
                    reason: "Needs approval".into(),
                },
            )
            .unwrap();
        assert_eq!(paused_st, ScheduledTaskStatus::PausedForCheckpoint);
        let snap = sched.get("daily-1").unwrap();
        assert_eq!(
            snap.pending_checkpoint_reason.as_deref(),
            Some("Needs approval")
        );
        assert!(sched
            .evaluate_due_tasks(5000, PilotPosture::Pilot)
            .is_empty());

        sched.set_paused("daily-1", false).unwrap();
        assert_eq!(
            sched.get("daily-1").unwrap().last_run_status,
            ScheduledTaskStatus::Idle
        );
        assert!(sched
            .get("daily-1")
            .unwrap()
            .pending_checkpoint_reason
            .is_none());

        sched.begin_run("daily-1", 5000).unwrap();
        sched.stop_all();
        assert_eq!(
            sched.get("daily-1").unwrap().last_run_status,
            ScheduledTaskStatus::Paused
        );

        let json = sched.export_json().unwrap();
        let mut reloaded = BoundedScheduler::new();
        assert_eq!(reloaded.import_json(&json).unwrap(), 1);
        assert_eq!(reloaded.list().len(), 1);
    }
}
