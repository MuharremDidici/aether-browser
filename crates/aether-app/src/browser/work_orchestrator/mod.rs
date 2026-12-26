//! Aether Work multi-tab expedition orchestrator, cited `WorkCanvas` builder,
//! and declarative Pilot skill runtime/persistence handlers.

mod canvas;
mod expedition;
mod skills;
mod worker;

#[cfg(test)]
mod tests;

use crate::webview2_hooks::WorkExtractedLink;
use aether_pilot::{
    sanitize_hidden_unicode_and_beacons, Expedition, ExpeditionStatus, LlmEndpointKind,
    PilotSkillManifest, TabPrivacyContext, WorkCanvas,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;
use zeroize::Zeroizing;

/// DOM extraction request prefix routed through `extract_translatable_nodes_async`.
/// Carries the `__aether_ai__:` gate prefix so the extractor accepts it without altering
/// non-AI legacy extraction fail-closed guards.
pub(crate) const WORK_EXTRACT_PREFIX: &str = "__aether_ai__:__aether_work__:";

const MAX_WORK_TABS: usize = 6;
const MAX_RETAINED_CANVASES: usize = 20;
const SINGLE_WORK_TAB_TEXT_CHARS: usize = 12_000;
const MULTI_WORK_TAB_TEXT_CHARS: usize = 6_000;
const MAX_CANVAS_COLUMNS: usize = 8;
const MAX_CANVAS_ROWS: usize = 30;
const MAX_GOAL_CHARS: usize = 2_000;
const MAX_CELL_CHARS: usize = 600;
const MAX_QUOTE_CHARS: usize = 280;
const SKILLS_FILE_NAME: &str = "pilot_skills.json";

#[derive(Debug, Clone)]
pub(super) struct StoredWorkCanvas {
    canvas: WorkCanvas,
    created_at_unix: u64,
}

#[derive(Debug, Clone)]
pub(super) struct WorkSourceMeta {
    tab_id: String,
    title: String,
    url: String,
    links: Vec<WorkExtractedLink>,
}

#[derive(Debug, Clone)]
struct WorkTabSlot {
    tab_id: String,
    title: String,
    url: String,
    text: String,
    links: Vec<WorkExtractedLink>,
    extracted_chars: usize,
    privacy: TabPrivacyContext,
    received: bool,
}

pub(super) struct PendingWorkCollector {
    expedition_id: String,
    goal: String,
    cancel_flag: Arc<AtomicBool>,
    provider: String,
    endpoint: String,
    model: String,
    api_key: Zeroizing<String>,
    endpoint_kind: LlmEndpointKind,
    slots: Vec<WorkTabSlot>,
    received_count: usize,
    deadline: Instant,
    max_duration_secs: u64,
}

/// Per-window in-memory state for Aether Work expeditions and cached canvases.
/// Performs zero heap allocations when empty (e.g., in `Pure` mode).
#[derive(Default)]
pub(crate) struct WorkOrchestratorState {
    canvases: HashMap<String, StoredWorkCanvas>,
    canvas_order: Vec<String>,
    active_cancels: HashMap<String, Arc<AtomicBool>>,
    pending_collectors: HashMap<String, PendingWorkCollector>,
    pending_load_extractions: HashMap<String, Vec<String>>,
    active_expedition_id: Option<String>,
}

impl WorkOrchestratorState {
    fn store_canvas(&mut self, expedition_id: String, canvas: WorkCanvas, created_at_unix: u64) {
        if self.canvases.contains_key(&expedition_id) {
            self.canvas_order.retain(|id| id != &expedition_id);
        }
        self.canvases.insert(
            expedition_id.clone(),
            StoredWorkCanvas {
                canvas,
                created_at_unix,
            },
        );
        self.canvas_order.push(expedition_id);
        while self.canvas_order.len() > MAX_RETAINED_CANVASES {
            let evicted = self.canvas_order.remove(0);
            self.canvases.remove(&evicted);
        }
    }

    fn clear_canvases(&mut self) {
        self.canvases.clear();
        self.canvas_order.clear();
        self.active_expedition_id = None;
    }
}

pub(super) fn pilot_skills_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join(SKILLS_FILE_NAME)
}

fn expedition_status_wire(status: ExpeditionStatus) -> &'static str {
    match status {
        ExpeditionStatus::Pending => "pending",
        ExpeditionStatus::Running => "running",
        ExpeditionStatus::PausedForCheckpoint => "paused-checkpoint",
        ExpeditionStatus::Completed => "completed",
        ExpeditionStatus::BudgetExhausted => "budget-exhausted",
        ExpeditionStatus::Cancelled => "cancelled",
    }
}

pub(super) fn expedition_to_json(exp: &Expedition) -> Value {
    let steps: Vec<Value> = exp
        .steps
        .iter()
        .map(|s| {
            json!({
                "stepIndex": s.step_index,
                "action": format!("{:?}", s.action),
                "targetUrl": s.target_url,
                "summary": s.summary,
                "timestampUnix": s.timestamp_unix,
            })
        })
        .collect();
    json!({
        "id": exp.id,
        "containerId": exp.container_id,
        "goal": exp.goal,
        "maxSteps": exp.max_steps,
        "stepsUsed": exp.steps_used,
        "status": expedition_status_wire(exp.status),
        "visitedOrigins": exp.visited_origins,
        "steps": steps,
    })
}

pub(super) fn canvas_to_json(canvas: &WorkCanvas, created_at_unix: u64) -> Value {
    let rows: Vec<Value> = canvas
        .rows
        .iter()
        .map(|row| {
            let cells: Vec<Value> = row
                .cells
                .iter()
                .map(|cell| {
                    let citations: Vec<Value> = cell
                        .citations
                        .iter()
                        .map(|c| {
                            json!({
                                "tabId": c.tab_id,
                                "url": c.url,
                                "title": c.title,
                                "quote": c.excerpt,
                            })
                        })
                        .collect();
                    json!({
                        "value": cell.value,
                        "citations": citations,
                    })
                })
                .collect();
            let mut row_obj = json!({
                "entity": row.criterion,
                "cells": cells,
            });
            if let Some(ref url) = row.url {
                row_obj["url"] = json!(url);
            }
            row_obj
        })
        .collect();
    json!({
        "title": canvas.title,
        "columns": canvas.columns,
        "rows": rows,
        "createdAtUnix": created_at_unix,
    })
}

pub(super) fn skill_to_json(skill: &PilotSkillManifest) -> Value {
    serde_json::to_value(skill).unwrap_or(Value::Null)
}

pub(super) fn sanitize_single_line(raw: &str, max_chars: usize) -> String {
    let (cleaned, _, _) = sanitize_hidden_unicode_and_beacons(raw);
    let collapsed: String = cleaned
        .chars()
        .map(|ch| match ch {
            '\r' | '\n' | '\t' => ' ',
            '|' => '/',
            other => other,
        })
        .collect();
    let trimmed = collapsed.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&trimmed, max_chars)
}

pub(super) fn truncate_chars(raw: &str, max_chars: usize) -> String {
    if raw.chars().count() <= max_chars {
        raw.to_string()
    } else {
        raw.chars().take(max_chars).collect()
    }
}

pub(super) fn parse_work_extract_token(token: &str) -> Option<(&str, usize)> {
    let rest = token.strip_prefix(WORK_EXTRACT_PREFIX)?;
    let (exp_id, idx_str) = rest.rsplit_once("::")?;
    let idx = idx_str.parse::<usize>().ok()?;
    Some((exp_id, idx))
}
