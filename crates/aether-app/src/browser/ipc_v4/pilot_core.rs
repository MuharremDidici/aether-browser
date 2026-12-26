//! Aether Pilot posture transitions, HITL checkpoints, tidy-tabs grouping, and memory CRUD.

use super::{DeferredMcpAction, DeferredMcpCommand, PendingCheckpoint, ERR_CHECKPOINT_REQUIRED};
use crate::browser::{arg_str, BrowserEngine};
use aether_core::models::{now_millis, AiPosture, TabGroup};
use aether_core::storage::{harden_sensitive_file, write_bytes_atomic};
use aether_pilot::{build_tidy_payloads, ActionKind, MemoryStore, PilotPosture, RawTabMetadata};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use tao::window::Window;
use uuid::Uuid;

pub(super) use aether_pilot::{tidy_group_color, tidy_group_display_name};

const MAX_PENDING_CHECKPOINTS: usize = 32;
const MAX_PILOT_MEMORY_FILE_BYTES: u64 = 1024 * 1024;

/// Reads a regular, non-symlink file capped at `max_bytes` to prevent symlink escapes and OOM.
pub(in crate::browser) fn read_bounded_regular_file(
    path: &Path,
    max_bytes: u64,
    label: &str,
) -> Result<Option<String>, String> {
    use std::io::Read;
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("Failed to inspect {label}: {err}")),
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(format!("Refusing symlink or non-regular {label} file"));
    }
    if meta.len() > max_bytes {
        return Err(format!("{label} exceeded maximum size ({max_bytes} bytes)"));
    }
    let file = std::fs::File::open(path).map_err(|e| format!("Failed to open {label}: {e}"))?;
    let mut buf = Vec::with_capacity((meta.len() as usize).min(max_bytes as usize));
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed to read {label}: {e}"))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!("{label} exceeded maximum size ({max_bytes} bytes)"));
    }
    let text = String::from_utf8(buf).map_err(|e| format!("{label} is not valid UTF-8: {e}"))?;
    Ok(Some(text))
}

pub(super) fn pilot_memory_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join("pilot_memory.json")
}

pub(super) fn load_pilot_memory_from_disk(
    data_dir: &Path,
    store: &mut MemoryStore,
) -> Result<usize, String> {
    let path = pilot_memory_file_path(data_dir);
    let Some(raw) = read_bounded_regular_file(&path, MAX_PILOT_MEMORY_FILE_BYTES, "pilot memory")?
    else {
        return Ok(0);
    };
    if raw.trim().is_empty() {
        return Ok(0);
    }
    store
        .import_json(&raw)
        .map_err(|e| format!("Failed to import pilot memory: {e}"))
}

pub(super) fn save_pilot_memory_to_disk(
    data_dir: &Path,
    store: &MemoryStore,
) -> Result<(), String> {
    let path = pilot_memory_file_path(data_dir);
    let json = store
        .export_json()
        .map_err(|e| format!("Failed to export pilot memory: {e}"))?;
    write_bytes_atomic(&path, json.as_bytes())
        .map_err(|e| format!("Failed to save pilot memory: {e}"))?;
    harden_sensitive_file(&path).map_err(|err| {
        let _ = std::fs::remove_file(&path);
        format!(
            "Refusing to persist pilot memory without hardened ACL on {}: {err}",
            path.display()
        )
    })?;
    Ok(())
}

pub(crate) fn ai_posture_to_pilot(posture: AiPosture) -> PilotPosture {
    match posture {
        AiPosture::Pure => PilotPosture::Pure,
        AiPosture::Assist => PilotPosture::Assist,
        AiPosture::Pilot => PilotPosture::Pilot,
    }
}

fn parse_ai_posture(raw: &str) -> Result<AiPosture, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "pure" => Ok(AiPosture::Pure),
        "assist" => Ok(AiPosture::Assist),
        "pilot" => Ok(AiPosture::Pilot),
        other => Err(format!("Invalid AI posture: {other}")),
    }
}

impl BrowserEngine {
    /// Loads persisted `<data_dir>/pilot_memory.json` when Aether Pilot is active.
    pub(crate) fn load_pilot_memory_if_active(&mut self) {
        let data_dir = self.runtime.data_dir.clone();
        let mut slot = self.pilot_lock();
        if let Some(rt) = slot.runtime_mut() {
            if let Err(err) = load_pilot_memory_from_disk(&data_dir, &mut rt.memory) {
                eprintln!("[aether-pilot] warning: {err}");
            }
        }
    }

    fn active_pending_checkpoint_json(&self) -> Value {
        self.pending_checkpoints
            .values()
            .min_by_key(|p| (p.grant.issued_at_unix, p.grant.grant_id.as_str()))
            .map(PendingCheckpoint::to_challenge_json)
            .unwrap_or(Value::Null)
    }

    /// Issues a real HMAC-signed `CheckpointGrant`, stores it as pending, and notifies the shell modal.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn request_pilot_checkpoint(
        &mut self,
        tab_id: &str,
        origin: &str,
        action_kind: ActionKind,
        dom_hash: [u8; 32],
        summary: &str,
        target_label: Option<String>,
        ttl_secs: u64,
        responder: Option<Sender<bool>>,
        deferred_mcp: Option<DeferredMcpAction>,
    ) -> Result<Value, String> {
        let now_secs = now_millis() / 1000;
        if self.pending_checkpoints.len() >= MAX_PENDING_CHECKPOINTS {
            return Err(format!(
                "Too many pending HITL checkpoints (max {MAX_PENDING_CHECKPOINTS}); resolve or wait for expiry"
            ));
        }
        let grant = {
            let mut slot = self.pilot_lock();
            let rt = slot
                .runtime_mut()
                .ok_or_else(|| "Aether Pilot is dormant in Pure mode".to_string())?;
            if rt.checkpoint_authority.is_replay_cache_full(now_secs) {
                return Err(
                    "Checkpoint replay cache is saturated with unexpired grants; try again later"
                        .to_string(),
                );
            }
            rt.checkpoint_authority.issue_grant_for_origin(
                tab_id,
                origin,
                action_kind,
                dom_hash,
                now_secs,
                ttl_secs,
            )
        };
        let grant_id = grant.grant_id.clone();
        let canonical_origin = grant.origin.clone();
        let pending = PendingCheckpoint {
            grant,
            tab_id: tab_id.to_string(),
            origin: canonical_origin,
            action_kind,
            dom_hash,
            summary: summary.to_string(),
            target_label,
            responder,
            deferred_mcp,
            pilot_run_id: None,
        };
        let challenge_json = pending.to_challenge_json();
        self.pending_checkpoints.insert(grant_id, pending);
        self.emit("event:pilot-checkpoint", challenge_json.clone());
        self.emit("event:pilot-status-updated", self.pilot_status_json());
        Ok(challenge_json)
    }

    pub(super) fn pilot_status_json(&self) -> Value {
        let (
            posture_enum,
            dormant,
            active_subprocs,
            active_threads,
            memory_count,
            active_expeditions,
        ) = {
            let slot = self.pilot_lock();
            let (mc, ae) = slot
                .runtime()
                .map(|rt| (rt.memory.len(), rt.expeditions.active_count()))
                .unwrap_or((0, 0));
            (
                slot.posture(),
                slot.is_dormant(),
                slot.active_subprocess_count(),
                slot.active_thread_count(),
                mc,
                ae,
            )
        };
        let posture = match posture_enum {
            PilotPosture::Pure => "pure",
            PilotPosture::Assist => "assist",
            PilotPosture::Pilot => "pilot",
        };
        let engine_kind = format!("{:?}", self.engine_kind);
        json!({
            "posture": posture,
            "dormant": dormant,
            "activeSubprocessCount": active_subprocs,
            "activeExpeditions": active_expeditions,
            "pendingCheckpoint": self.active_pending_checkpoint_json(),
            "memoryCount": memory_count,
            "engineKind": engine_kind,
            "activeThreads": active_threads,
        })
    }

    pub(in crate::browser) fn apply_ai_posture_transition(
        &mut self,
        ai_posture: AiPosture,
        persist_settings: bool,
        broadcast_to_siblings: bool,
    ) -> Value {
        let (was_dormant, is_now_dormant) = {
            let mut slot = self.pilot_lock();
            let was = slot.is_dormant();
            slot.transition(ai_posture_to_pilot(ai_posture));
            (was, slot.is_dormant())
        };
        if ai_posture != AiPosture::Pilot {
            super::super::pilot_runner::cancel_all_pilot_runs();
            if !is_now_dormant {
                self.reject_all_pending_checkpoints("Pilot posture downgraded from Pilot");
            }
        }
        crate::webview2_hooks::context_menu::set_ai_context_menu_enabled(!is_now_dormant);
        if is_now_dormant {
            self.cancel_all_work_expeditions();
            self.stop_all_scheduled_tasks();
            crate::voice_local::shutdown_voice_on_pure();
            self.clear_in_memory_rag_on_pure();
            BrowserEngine::ai_reset_session_firewall();
            for (_, pending) in self.pending_checkpoints.drain() {
                if let Some(tx) = pending.responder {
                    let _ = tx.send(false);
                }
                if let Some(deferred) = pending.deferred_mcp {
                    let _ = deferred.mcp_responder.send(Err((
                        ERR_CHECKPOINT_REQUIRED,
                        "Aether Pilot entered Pure mode".to_string(),
                        Some(json!({ "decision": "rejected" })),
                    )));
                }
            }
            self.emit("event:pilot-checkpoint", Value::Null);
        } else if was_dormant {
            self.load_pilot_memory_if_active();
            self.load_pilot_skills_from_disk();
            self.load_pilot_tasks_from_disk();
        }
        if persist_settings {
            let mut settings = self.storage_lock().settings();
            settings.ai_posture = ai_posture;
            self.save_and_emit_settings(settings);
        }
        self.runtime
            .sync_mcp_bridge_for_posture(ai_posture, &self.proxy);
        let status = self.pilot_status_json();
        self.emit("event:pilot-status-updated", status.clone());
        if broadcast_to_siblings {
            let _ = self
                .proxy
                .send_event(crate::events::UserEvent::BroadcastEvent {
                    source_window_id: self.window_id,
                    channel: "event:pilot-status-updated".to_string(),
                    payload: status.clone(),
                });
        }
        status
    }

    pub(crate) fn reload_pilot_state_from_sibling(&mut self, kind: &str) {
        match kind {
            "memory" => self.load_pilot_memory_if_active(),
            "skills" => self.load_pilot_skills_from_disk(),
            "tasks" => self.load_pilot_tasks_from_disk(),
            _ => {
                self.load_pilot_memory_if_active();
                self.load_pilot_skills_from_disk();
                self.load_pilot_tasks_from_disk();
            }
        }
    }

    pub(super) fn handle_pilot_set_posture(&mut self, args: &[Value]) -> Result<Value, String> {
        let raw = args
            .first()
            .and_then(|v| {
                v.as_str()
                    .or_else(|| v.get("posture").and_then(|p| p.as_str()))
            })
            .ok_or_else(|| "Missing posture string".to_string())?;
        let ai_posture = parse_ai_posture(raw)?;
        Ok(self.apply_ai_posture_transition(ai_posture, true, true))
    }

    pub(in crate::browser) fn attach_run_id_to_checkpoint(
        &mut self,
        challenge_json: &Value,
        run_id: &str,
    ) {
        if let Some(id) = challenge_json.get("id").and_then(|v| v.as_str()) {
            if let Some(pending) = self.pending_checkpoints.get_mut(id) {
                pending.pilot_run_id = Some(run_id.to_string());
            }
        }
    }

    pub(in crate::browser) fn reject_all_pending_checkpoints(&mut self, reason: &str) {
        if self.pending_checkpoints.is_empty() {
            return;
        }
        for (_, pending) in self.pending_checkpoints.drain() {
            if let Some(tx) = pending.responder {
                let _ = tx.send(false);
            }
            if let Some(deferred) = pending.deferred_mcp {
                let _ = deferred.mcp_responder.send(Err((
                    crate::mcp_bridge::BRIDGE_ERR_POLICY_DENIED,
                    reason.to_string(),
                    Some(json!({ "decision": "cancelled" })),
                )));
            }
        }
        self.emit("event:pilot-checkpoint", Value::Null);
        self.emit("event:pilot-status-updated", self.pilot_status_json());
    }

    pub(crate) fn reject_checkpoints_for_run(&mut self, run_id: Option<&str>) {
        let remove_ids: Vec<String> = self
            .pending_checkpoints
            .iter()
            .filter(|(_, p)| match run_id {
                Some(target) => p.pilot_run_id.as_deref() == Some(target),
                None => p.pilot_run_id.is_some(),
            })
            .map(|(id, _)| id.clone())
            .collect();
        if remove_ids.is_empty() {
            return;
        }
        for id in remove_ids {
            if let Some(pending) = self.pending_checkpoints.remove(&id) {
                if let Some(tx) = pending.responder {
                    let _ = tx.send(false);
                }
                if let Some(deferred) = pending.deferred_mcp {
                    let _ = deferred.mcp_responder.send(Err((
                        crate::mcp_bridge::BRIDGE_ERR_POLICY_DENIED,
                        "Pilot run cancelled".to_string(),
                        Some(json!({ "decision": "cancelled" })),
                    )));
                }
            }
        }
        self.emit(
            "event:pilot-checkpoint",
            self.active_pending_checkpoint_json(),
        );
        self.emit("event:pilot-status-updated", self.pilot_status_json());
    }

    pub(super) fn handle_pilot_checkpoint_approve(
        &mut self,
        args: &[Value],
        window: &Window,
    ) -> Result<Value, String> {
        if self.pilot_is_dormant() {
            return Err("Aether Pilot is dormant in Pure mode".to_string());
        }
        let obj = args.first().and_then(|v| v.as_object());
        let grant_id = obj
            .and_then(|o| {
                o.get("grantId")
                    .or_else(|| o.get("id"))
                    .and_then(|v| v.as_str())
            })
            .map(String::from)
            .unwrap_or_else(|| arg_str(args, 0));
        if grant_id.trim().is_empty() {
            return Err("Missing checkpoint grantId".to_string());
        }
        let Some(pending) = self.pending_checkpoints.remove(&grant_id) else {
            return Err(format!("Unknown or expired checkpoint grantId: {grant_id}"));
        };
        if self.pilot_posture() != PilotPosture::Pilot {
            if let Some(tx) = pending.responder {
                let _ = tx.send(false);
            }
            if let Some(deferred) = pending.deferred_mcp {
                let _ = deferred.mcp_responder.send(Err((
                    crate::mcp_bridge::BRIDGE_ERR_POLICY_DENIED,
                    "Checkpoint requires Pilot posture".to_string(),
                    Some(json!({ "decision": "denied" })),
                )));
            }
            self.emit(
                "event:pilot-checkpoint",
                self.active_pending_checkpoint_json(),
            );
            self.emit("event:pilot-status-updated", self.pilot_status_json());
            return Err("Checkpoint approval requires Pilot posture".to_string());
        }
        // Re-verify live tab origin and workspace policy for tab-bound checkpoints (SEC-31).
        let is_non_tab_scope = matches!(
            pending.deferred_mcp.as_ref().map(|d| &d.command),
            Some(DeferredMcpCommand::OpenUrl { .. } | DeferredMcpCommand::TidyTabs { .. })
        );
        let nav_target_url = match pending.deferred_mcp.as_ref().map(|d| &d.command) {
            Some(DeferredMcpCommand::Navigate { url, .. }) => Some(url.clone()),
            _ => None,
        };
        if !is_non_tab_scope && !pending.tab_id.is_empty() {
            let live_tab = self.tabs.iter().find(|t| t.id == pending.tab_id);
            let live_origin = live_tab
                .map(|t| aether_pilot::CheckpointAuthority::canonicalize_origin(&t.url))
                .unwrap_or_default();
            let effective_origin = nav_target_url
                .as_deref()
                .map(aether_pilot::CheckpointAuthority::canonicalize_origin)
                .unwrap_or(live_origin);
            let locked = self.locked_workspace_ids();
            let ws_blocked = live_tab.is_none_or(|t| {
                t.is_private
                    || t.workspace_id == "ws-private"
                    || locked.contains(&t.workspace_id.as_str())
                    || self
                        .tab_state
                        .workspaces
                        .iter()
                        .find(|w| w.id == t.workspace_id)
                        .is_none_or(|w| {
                            w.is_private
                                || w.strict_isolation
                                || super::mcp_classify::parse_mcp_external_policy(
                                    &w.external_agent_policy,
                                ) == aether_pilot::ExternalAgentPolicy::Blocked
                        })
            });
            let forgetful_domains = self
                .storage_lock()
                .settings_ref()
                .shield
                .forgetful_domains
                .clone();
            let is_forgetful = live_tab.is_some_and(|t| {
                super::mcp_classify::compute_mcp_target_is_forgetful(
                    &pending.origin,
                    nav_target_url.as_deref().or(Some(&t.url)),
                    Some(&t.url),
                    &forgetful_domains,
                )
            });
            if ws_blocked || is_forgetful || effective_origin != pending.origin {
                if let Some(tx) = pending.responder {
                    let _ = tx.send(false);
                }
                if let Some(deferred) = pending.deferred_mcp {
                    let _ = deferred.mcp_responder.send(Err((
                        crate::mcp_bridge::BRIDGE_ERR_POLICY_DENIED,
                        "Live tab origin or workspace policy changed before approval".to_string(),
                        Some(json!({ "decision": "checkpoint_invalid" })),
                    )));
                }
                self.emit(
                    "event:pilot-checkpoint",
                    self.active_pending_checkpoint_json(),
                );
                self.emit("event:pilot-status-updated", self.pilot_status_json());
                return Err(
                    "Live tab origin or workspace policy changed; checkpoint rejected".to_string(),
                );
            }
        }
        if let Some(ref run_id) = pending.pilot_run_id {
            if super::super::pilot_runner::is_run_cancelled(run_id) {
                if let Some(tx) = pending.responder {
                    let _ = tx.send(false);
                }
                if let Some(deferred) = pending.deferred_mcp {
                    let _ = deferred.mcp_responder.send(Err((
                        crate::mcp_bridge::BRIDGE_ERR_POLICY_DENIED,
                        "Pilot run cancelled".to_string(),
                        Some(json!({ "decision": "cancelled" })),
                    )));
                }
                self.emit(
                    "event:pilot-checkpoint",
                    self.active_pending_checkpoint_json(),
                );
                self.emit("event:pilot-status-updated", self.pilot_status_json());
                return Err("Pilot run was cancelled; checkpoint expired".to_string());
            }
        }
        let now_secs = now_millis() / 1000;
        let verify_res = {
            let mut slot = self.pilot_lock();
            slot.runtime_mut()
                .ok_or_else(|| "Aether Pilot is dormant in Pure mode".to_string())?
                .checkpoint_authority
                .verify_and_consume_for_origin(
                    &pending.grant,
                    &pending.tab_id,
                    &pending.origin,
                    pending.action_kind,
                    &pending.dom_hash,
                    now_secs,
                )
        };
        match verify_res {
            Ok(()) => {
                if let Some(tx) = pending.responder {
                    let _ = tx.send(true);
                }
                let mut async_dispatched = false;
                let exec_res = pending
                    .deferred_mcp
                    .and_then(|deferred| match deferred.command {
                        DeferredMcpCommand::Click {
                            tab_id,
                            handle,
                            dom_hash,
                            tree_path,
                        } => {
                            async_dispatched = true;
                            self.execute_mcp_ax_action_async(
                                &tab_id,
                                &handle,
                                dom_hash,
                                None,
                                Some(&tree_path),
                                deferred.mcp_responder,
                            );
                            None
                        }
                        DeferredMcpCommand::Type {
                            tab_id,
                            handle,
                            text,
                            dom_hash,
                            tree_path,
                        } => {
                            async_dispatched = true;
                            self.execute_mcp_ax_action_async(
                                &tab_id,
                                &handle,
                                dom_hash,
                                Some(&text),
                                Some(&tree_path),
                                deferred.mcp_responder,
                            );
                            None
                        }
                        other => {
                            let res = self.execute_deferred_mcp_action(other, window);
                            let _ = deferred.mcp_responder.send(res.clone());
                            Some(res)
                        }
                    });
                self.emit(
                    "event:pilot-checkpoint",
                    self.active_pending_checkpoint_json(),
                );
                let status = self.pilot_status_json();
                self.emit("event:pilot-status-updated", status);
                match exec_res {
                    Some(Ok(result)) => Ok(json!({
                        "ok": true,
                        "approved": true,
                        "grantId": grant_id,
                        "result": result,
                    })),
                    Some(Err((_, msg, _))) => Err(msg),
                    None if async_dispatched => Ok(json!({
                        "ok": true,
                        "approved": true,
                        "grantId": grant_id,
                        "pendingDomAction": true,
                    })),
                    None => Ok(json!({ "ok": true, "approved": true, "grantId": grant_id })),
                }
            }
            Err(e) => {
                if let Some(tx) = pending.responder {
                    let _ = tx.send(false);
                }
                if let Some(deferred) = pending.deferred_mcp {
                    let _ = deferred.mcp_responder.send(Err((
                        crate::mcp_bridge::BRIDGE_ERR_POLICY_DENIED,
                        format!("Checkpoint verification failed: {e:?}"),
                        Some(json!({ "decision": "checkpoint_invalid" })),
                    )));
                }
                self.emit(
                    "event:pilot-checkpoint",
                    self.active_pending_checkpoint_json(),
                );
                let status = self.pilot_status_json();
                self.emit("event:pilot-status-updated", status);
                Err(format!("Checkpoint verification failed: {e:?}"))
            }
        }
    }

    pub(super) fn handle_pilot_checkpoint_reject(
        &mut self,
        args: &[Value],
    ) -> Result<Value, String> {
        let obj = args.first().and_then(|v| v.as_object());
        let grant_id = obj
            .and_then(|o| {
                o.get("grantId")
                    .or_else(|| o.get("id"))
                    .and_then(|v| v.as_str())
            })
            .map(String::from)
            .unwrap_or_else(|| arg_str(args, 0));
        if let Some(pending) = self.pending_checkpoints.remove(&grant_id) {
            if let Some(tx) = pending.responder {
                let _ = tx.send(false);
            }
            if let Some(deferred) = pending.deferred_mcp {
                let _ = deferred.mcp_responder.send(Err((
                    ERR_CHECKPOINT_REQUIRED,
                    "Checkpoint rejected by user".to_string(),
                    Some(json!({ "decision": "rejected" })),
                )));
            }
        }
        self.emit(
            "event:pilot-checkpoint",
            self.active_pending_checkpoint_json(),
        );
        let status = self.pilot_status_json();
        self.emit("event:pilot-status-updated", status);
        Ok(json!({ "ok": true, "rejected": true, "grantId": grant_id }))
    }

    pub(crate) fn tidy_tabs_with_apply(
        &mut self,
        ws_filter: Option<&str>,
        apply: bool,
    ) -> Result<Value, String> {
        if self.pilot_is_dormant() {
            return Err("Aether Pilot is dormant in Pure mode".to_string());
        }
        let locked: HashSet<String> = self
            .locked_workspace_ids()
            .into_iter()
            .map(String::from)
            .collect();
        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();
        if apply {
            if let Some(ws_id) = ws_filter {
                let ws_forbidden = ws_id == "ws-private"
                    || locked.contains(ws_id)
                    || self
                        .tab_state
                        .workspaces
                        .iter()
                        .find(|w| w.id == ws_id)
                        .is_none_or(|w| {
                            w.is_private
                                || w.strict_isolation
                                || matches!(
                                    super::mcp_classify::parse_mcp_external_policy(
                                        &w.external_agent_policy
                                    ),
                                    aether_pilot::ExternalAgentPolicy::Blocked
                                        | aether_pilot::ExternalAgentPolicy::ReadOnly
                                )
                        });
                if ws_forbidden {
                    return Err(format!(
                        "Workspace '{ws_id}' policy forbids mutating tidy_tabs(apply=true)"
                    ));
                }
            }
        }
        let raw_tabs: Vec<RawTabMetadata> = self
            .tabs
            .iter()
            .filter(|t| {
                if t.is_private
                    || t.workspace_id == "ws-private"
                    || locked.contains(t.workspace_id.as_str())
                    || crate::browser::forgetful::is_url_forgetful(&t.url, &forgetful_domains)
                {
                    return false;
                }
                let ws_disallowed = self
                    .tab_state
                    .workspaces
                    .iter()
                    .find(|w| w.id == t.workspace_id)
                    .is_none_or(|w| {
                        let policy = super::mcp_classify::parse_mcp_external_policy(
                            &w.external_agent_policy,
                        );
                        w.is_private
                            || w.strict_isolation
                            || policy == aether_pilot::ExternalAgentPolicy::Blocked
                            || (apply && policy == aether_pilot::ExternalAgentPolicy::ReadOnly)
                    });
                !ws_disallowed && ws_filter.is_none_or(|ws| t.workspace_id == ws)
            })
            .map(|t| RawTabMetadata {
                tab_id: t.id.clone(),
                full_url: t.url.clone(),
                title: t.title.clone(),
                dom_snippet: None,
                has_auth_cookies: false,
            })
            .collect();
        let sanitized = build_tidy_payloads(&raw_tabs);
        let tab_ws_map: BTreeMap<String, String> = self
            .tabs
            .iter()
            .map(|t| (t.id.clone(), t.workspace_id.clone()))
            .collect();

        let mut grouped: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
        for item in &sanitized {
            let ws_id = tab_ws_map
                .get(&item.tab_id)
                .cloned()
                .unwrap_or_else(|| self.tab_state.active_workspace_id.clone());
            let name = tidy_group_display_name(&item.origin);
            grouped
                .entry((ws_id, name))
                .or_default()
                .push(item.tab_id.clone());
        }

        let mut groups_json: Vec<Value> = Vec::with_capacity(grouped.len());
        let mut groups_changed = false;
        let mut tabs_changed = false;

        for ((ws_id, name), tab_ids) in grouped {
            let color = tidy_group_color(&name).to_string();
            groups_json.push(json!({
                "name": name,
                "color": color,
                "tabIds": tab_ids,
            }));
            if apply && !tab_ids.is_empty() {
                let group_id = if let Some(existing) = self
                    .tab_state
                    .tab_groups
                    .iter()
                    .find(|g| g.workspace_id == ws_id && g.name.eq_ignore_ascii_case(&name))
                {
                    existing.id.clone()
                } else {
                    let gid = Uuid::new_v4().to_string();
                    self.tab_state.tab_groups.push(TabGroup {
                        id: gid.clone(),
                        name: name.clone(),
                        color,
                        collapsed: false,
                        workspace_id: ws_id.clone(),
                    });
                    groups_changed = true;
                    gid
                };
                for tab in &mut self.tabs {
                    if tab.workspace_id == ws_id
                        && tab_ids.iter().any(|tid| tid == &tab.id)
                        && tab.group_id.as_deref() != Some(group_id.as_str())
                    {
                        tab.group_id = Some(group_id.clone());
                        tabs_changed = true;
                    }
                }
            }
        }

        if apply && (groups_changed || tabs_changed) {
            if groups_changed {
                let _ = self
                    .storage_lock()
                    .save_tab_groups(self.tab_state.tab_groups.clone());
                self.emit_and_broadcast_tab_groups_updated(None);
            }
            if tabs_changed {
                self.emit_tabs_now();
            }
            self.persist_session();
        }

        Ok(json!({
            "ok": true,
            "applied": apply,
            "groups": groups_json,
            "payloads": sanitized,
        }))
    }

    pub(super) fn handle_pilot_tidy_tabs(&mut self, args: &[Value]) -> Result<Value, String> {
        let ws_filter = args
            .first()
            .and_then(|v| {
                v.as_str()
                    .or_else(|| v.get("workspaceId").and_then(|w| w.as_str()))
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let apply = args
            .first()
            .and_then(|v| v.get("apply").and_then(|b| b.as_bool()))
            .unwrap_or(false);
        self.tidy_tabs_with_apply(ws_filter.as_deref(), apply)
    }

    pub(super) fn handle_pilot_memory_list(&self, args: &[Value]) -> Result<Value, String> {
        let query = args
            .first()
            .and_then(|v| {
                v.as_str()
                    .or_else(|| v.get("query").and_then(|q| q.as_str()))
            })
            .unwrap_or("");
        let slot = self.pilot_lock();
        let Some(rt) = slot.runtime() else {
            return Ok(json!([]));
        };
        let facts = rt.memory.search(query);
        Ok(json!(facts))
    }

    pub(super) fn handle_pilot_memory_upsert(&mut self, args: &[Value]) -> Result<Value, String> {
        let data_dir = self.runtime.data_dir.clone();
        let fact = {
            let mut slot = self.pilot_lock();
            let rt = slot
                .runtime_mut()
                .ok_or_else(|| "Aether Pilot is dormant in Pure mode".to_string())?;
            let obj = args
                .first()
                .and_then(|v| v.as_object())
                .ok_or_else(|| "Expected memory fact object".to_string())?;
            let now_unix = now_millis() / 1000;
            let tags: Vec<String> = obj
                .get("tags")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::trim))
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .collect()
                })
                .unwrap_or_default();
            let fact = if let Some(id) = obj
                .get("id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if rt.memory.get(id).is_some() {
                    let value = obj.get("value").and_then(|v| v.as_str()).unwrap_or("");
                    rt.memory
                        .edit_fact(id, value, Some(tags), now_unix)
                        .map_err(|e| format!("Failed to update memory fact: {e:?}"))?
                } else {
                    let key = obj.get("key").and_then(|v| v.as_str()).unwrap_or("");
                    let value = obj.get("value").and_then(|v| v.as_str()).unwrap_or("");
                    let source_origin = obj
                        .get("sourceOrigin")
                        .or_else(|| obj.get("source_origin"))
                        .and_then(|v| v.as_str())
                        .map(String::from);
                    let verified = obj
                        .get("userVerified")
                        .or_else(|| obj.get("user_verified"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true);
                    rt.memory
                        .add_fact(key, value, source_origin, tags, verified, now_unix)
                        .map_err(|e| format!("Failed to add memory fact: {e:?}"))?
                }
            } else {
                let key = obj.get("key").and_then(|v| v.as_str()).unwrap_or("");
                let value = obj.get("value").and_then(|v| v.as_str()).unwrap_or("");
                let source_origin = obj
                    .get("sourceOrigin")
                    .or_else(|| obj.get("source_origin"))
                    .and_then(|v| v.as_str())
                    .map(String::from);
                let verified = obj
                    .get("userVerified")
                    .or_else(|| obj.get("user_verified"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                rt.memory
                    .add_fact(key, value, source_origin, tags, verified, now_unix)
                    .map_err(|e| format!("Failed to add memory fact: {e:?}"))?
            };
            save_pilot_memory_to_disk(&data_dir, &rt.memory)?;
            fact
        };
        let _ = self
            .proxy
            .send_event(crate::events::UserEvent::PilotStateReloadBroadcast {
                source_window_id: self.window_id,
                kind: "memory".to_string(),
            });
        Ok(json!(fact))
    }

    pub(super) fn handle_pilot_memory_delete(&mut self, args: &[Value]) -> Result<Value, String> {
        let data_dir = self.runtime.data_dir.clone();
        let removed = {
            let mut slot = self.pilot_lock();
            let rt = slot
                .runtime_mut()
                .ok_or_else(|| "Aether Pilot is dormant in Pure mode".to_string())?;
            let id = args
                .first()
                .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|i| i.as_str())))
                .unwrap_or("");
            let removed = rt
                .memory
                .delete_fact(id)
                .map_err(|e| format!("Failed to delete memory fact: {e:?}"))?;
            save_pilot_memory_to_disk(&data_dir, &rt.memory)?;
            removed
        };
        let _ = self
            .proxy
            .send_event(crate::events::UserEvent::PilotStateReloadBroadcast {
                source_window_id: self.window_id,
                kind: "memory".to_string(),
            });
        Ok(json!({ "ok": true, "deleted": removed }))
    }
}
