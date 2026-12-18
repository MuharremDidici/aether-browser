//! v4 backend IPC handlers: Glance, Aether Pilot (`PilotSlot` / Pure mode),
//! PWA manifest & installs, Aether Mods, and Tab Folders / Today archive.

use super::{arg_str, BrowserEngine};
use aether_core::models::{now_millis, AetherModManifest, AiPosture, Tab, TabFolder};
use aether_core::pwa::{parse_web_app_manifest, validate_public_pwa_url, InstalledWebApp};
use aether_core::storage::write_bytes_atomic;
use aether_pilot::{
    build_tidy_payloads, sanitize_boost_css, ActionKind, CheckpointGrant, PilotPosture,
    RawTabMetadata,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use tao::window::Window;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GlanceState {
    pub is_open: bool,
    pub url: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_tab_id: Option<String>,
    pub workspace_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon_url: Option<String>,
    pub opened_at: u64,
}

#[derive(Debug, Clone)]
pub struct PendingCheckpoint {
    pub grant: CheckpointGrant,
    pub tab_id: String,
    pub action_kind: ActionKind,
    pub dom_hash: [u8; 32],
}

pub(super) fn ai_posture_to_pilot(posture: AiPosture) -> PilotPosture {
    match posture {
        AiPosture::Pure => PilotPosture::Pure,
        AiPosture::Assist => PilotPosture::Assist,
        AiPosture::Pilot => PilotPosture::Pilot,
    }
}

pub(super) fn parse_ai_posture(raw: &str) -> Result<AiPosture, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "pure" => Ok(AiPosture::Pure),
        "assist" => Ok(AiPosture::Assist),
        "pilot" => Ok(AiPosture::Pilot),
        other => Err(format!("Invalid AI posture: {other}")),
    }
}

fn folders_file_path(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("folders.json")
}

fn pwas_file_path(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("pwa_apps.json")
}

pub(super) fn load_tab_folders(data_dir: &Path) -> Vec<TabFolder> {
    let path = folders_file_path(data_dir);
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<TabFolder>>(&s).ok())
        .unwrap_or_default()
}

pub(super) fn save_tab_folders(data_dir: &Path, folders: &[TabFolder]) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(folders)
        .map_err(|e| format!("Failed to serialize folders: {e}"))?;
    write_bytes_atomic(&folders_file_path(data_dir), &json)
        .map_err(|e| format!("Failed to save folders: {e}"))
}

pub(super) fn load_installed_pwas(data_dir: &Path) -> Vec<InstalledWebApp> {
    let path = pwas_file_path(data_dir);
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<InstalledWebApp>>(&s).ok())
        .unwrap_or_default()
}

pub(super) fn save_installed_pwas(data_dir: &Path, apps: &[InstalledWebApp]) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(apps)
        .map_err(|e| format!("Failed to serialize installed web apps: {e}"))?;
    write_bytes_atomic(&pwas_file_path(data_dir), &json)
        .map_err(|e| format!("Failed to save installed web apps: {e}"))
}

const DEFAULT_TODAY_ARCHIVE_AGE_MS: u64 = 24 * 60 * 60 * 1000;

/// Selects tabs eligible for archiving in `tabs:archive-today`:
/// excludes `"essential"` and `"workspace"` pinned tabs, private tabs, active tab,
/// active split panes, and tabs touched more recently than `cutoff_ms`.
pub fn select_archivable_today_tab_ids(
    tabs: &[Tab],
    active_tab_id: Option<&str>,
    split_pane_ids: &[String],
    cutoff_ms: u64,
    workspace_filter: Option<&str>,
) -> Vec<String> {
    tabs.iter()
        .filter(|t| {
            if let Some(ws) = workspace_filter {
                if t.workspace_id != ws {
                    return false;
                }
            }
            if t.is_private || t.is_pinned {
                return false;
            }
            let tier = t.pin_tier.as_str();
            if tier == "essential" || tier == "workspace" {
                return false;
            }
            if active_tab_id == Some(t.id.as_str()) || split_pane_ids.contains(&t.id) {
                return false;
            }
            t.last_touched_at <= cutoff_ms
        })
        .map(|t| t.id.clone())
        .collect()
}

impl BrowserEngine {
    pub(super) fn handle_ipc_v4(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            // --- Glance ---
            "glance:open" => self.handle_glance_open(args),
            "glance:close" => self.handle_glance_close(),
            "glance:promote-to-tab" => self.handle_glance_promote_to_tab(args, window),
            "glance:promote-to-split" => self.handle_glance_promote_to_split(args, window),

            // --- Aether Pilot & Pure Mode ---
            "pilot:set-posture" => self.handle_pilot_set_posture(args),
            "pilot:get-status" => Ok(self.pilot_status_json()),
            "pilot:checkpoint-approve" => self.handle_pilot_checkpoint_approve(args),
            "pilot:checkpoint-reject" => self.handle_pilot_checkpoint_reject(args),
            "pilot:tidy-tabs" => self.handle_pilot_tidy_tabs(args),
            "pilot:generate-boost" => self.handle_pilot_generate_boost(args),
            "pilot:memory-list" => self.handle_pilot_memory_list(args),
            "pilot:memory-upsert" => self.handle_pilot_memory_upsert(args),
            "pilot:memory-delete" => self.handle_pilot_memory_delete(args),

            // --- PWA ---
            "pwa:inspect-manifest" => self.handle_pwa_inspect_manifest(args),
            "pwa:install-app" => self.handle_pwa_install_app(args),

            // --- Aether Mods ---
            "mods:list" => {
                let mods = self.storage_lock().settings_ref().aether_mods.clone();
                Ok(json!(mods))
            }
            "mods:save" => self.handle_mods_save(args),
            "mods:toggle" => self.handle_mods_toggle(args),
            "mods:remove" => self.handle_mods_remove(args),

            // --- Tab Folders & Today ---
            "folders:upsert" => self.handle_folders_upsert(args),
            "folders:delete" => self.handle_folders_delete(args),
            "tabs:archive-today" => self.handle_tabs_archive_today(args, window),
            _ => return None,
        };
        Some(res)
    }

    fn handle_glance_open(&mut self, args: &[Value]) -> Result<Value, String> {
        let obj = args.first().and_then(|v| v.as_object());
        let raw_url = obj
            .and_then(|o| o.get("url").and_then(|v| v.as_str()))
            .map(str::to_string)
            .unwrap_or_else(|| arg_str(args, 0));
        let Some(clean_url) = self.sanitize_and_validate_url(raw_url) else {
            return Err("Invalid or blocked Glance URL".to_string());
        };
        let parent_tab_id = obj
            .and_then(|o| o.get("parentTabId").and_then(|v| v.as_str()))
            .map(String::from)
            .or_else(|| self.tab_state.active_tab_id.clone());
        let workspace_id = obj
            .and_then(|o| o.get("workspaceId").and_then(|v| v.as_str()))
            .map(String::from)
            .or_else(|| {
                parent_tab_id
                    .as_deref()
                    .and_then(|pid| self.tabs.iter().find(|t| t.id == pid))
                    .map(|t| t.workspace_id.clone())
            })
            .unwrap_or_else(|| self.tab_state.active_workspace_id.clone());
        let title = obj
            .and_then(|o| o.get("title").and_then(|v| v.as_str()))
            .filter(|s| !s.trim().is_empty())
            .map(String::from)
            .unwrap_or_else(|| clean_url.clone());
        let favicon_url = obj
            .and_then(|o| o.get("faviconUrl").and_then(|v| v.as_str()))
            .map(String::from);

        let state = GlanceState {
            is_open: true,
            url: clean_url,
            title,
            parent_tab_id,
            workspace_id,
            favicon_url,
            opened_at: now_millis(),
        };
        self.glance = Some(state.clone());
        self.emit("event:glance-updated", json!(&state));
        Ok(json!({ "ok": true, "glance": state }))
    }

    fn handle_glance_close(&mut self) -> Result<Value, String> {
        self.glance = None;
        self.emit("event:glance-updated", Value::Null);
        Ok(json!({ "ok": true }))
    }

    fn handle_glance_promote_to_tab(
        &mut self,
        args: &[Value],
        window: &Window,
    ) -> Result<Value, String> {
        let obj = args.first().and_then(|v| v.as_object());
        let active_glance = self.glance.clone();
        let raw_url = obj
            .and_then(|o| o.get("url").and_then(|v| v.as_str()))
            .map(String::from)
            .or_else(|| active_glance.as_ref().map(|g| g.url.clone()))
            .ok_or_else(|| "No active Glance preview to promote".to_string())?;
        let Some(url) = self.sanitize_and_validate_url(raw_url) else {
            return Err("Invalid Glance URL".to_string());
        };
        let ws_id = obj
            .and_then(|o| o.get("workspaceId").and_then(|v| v.as_str()))
            .map(String::from)
            .or_else(|| active_glance.as_ref().map(|g| g.workspace_id.clone()))
            .unwrap_or_else(|| self.tab_state.active_workspace_id.clone());
        let parent_id = active_glance.and_then(|g| g.parent_tab_id);
        let tab = self.create_tab(
            Some(url),
            Some(ws_id),
            parent_id,
            true,
            false,
            None,
            None,
            window,
        );
        self.glance = None;
        self.emit("event:glance-updated", Value::Null);
        Ok(json!({ "ok": true, "tab": tab }))
    }

    fn handle_glance_promote_to_split(
        &mut self,
        args: &[Value],
        window: &Window,
    ) -> Result<Value, String> {
        let obj = args.first().and_then(|v| v.as_object());
        let active_glance = self.glance.clone();
        let raw_url = obj
            .and_then(|o| o.get("url").and_then(|v| v.as_str()))
            .map(String::from)
            .or_else(|| active_glance.as_ref().map(|g| g.url.clone()))
            .ok_or_else(|| "No active Glance preview to promote".to_string())?;
        let Some(url) = self.sanitize_and_validate_url(raw_url) else {
            return Err("Invalid Glance URL".to_string());
        };
        let left_id = obj
            .and_then(|o| o.get("leftTabId").and_then(|v| v.as_str()))
            .map(String::from)
            .or_else(|| active_glance.as_ref().and_then(|g| g.parent_tab_id.clone()))
            .or_else(|| self.tab_state.active_tab_id.clone())
            .ok_or_else(|| "No left tab available for split promotion".to_string())?;
        let is_private = self
            .tabs
            .iter()
            .find(|t| t.id == left_id)
            .map(|t| t.is_private)
            .unwrap_or(false);
        let ws_id = obj
            .and_then(|o| o.get("workspaceId").and_then(|v| v.as_str()))
            .map(String::from)
            .or_else(|| active_glance.as_ref().map(|g| g.workspace_id.clone()))
            .unwrap_or_else(|| self.tab_state.active_workspace_id.clone());

        let right_tab = self.create_tab(
            Some(url),
            Some(ws_id),
            Some(left_id.clone()),
            false,
            false,
            Some(is_private),
            None,
            window,
        );
        self.glance = None;
        self.emit("event:glance-updated", Value::Null);
        let split_res = self
            .handle_split_ipc(
                "split:enable",
                &[json!(left_id), json!(right_tab.id.clone())],
                window,
            )
            .unwrap_or_else(|| Err("Split handler unavailable".to_string()))?;
        Ok(json!({ "ok": true, "tab": right_tab, "splitView": split_res }))
    }

    fn pilot_status_json(&self) -> Value {
        let posture = match self.pilot.posture() {
            PilotPosture::Pure => "pure",
            PilotPosture::Assist => "assist",
            PilotPosture::Pilot => "pilot",
        };
        let engine_kind = format!("{:?}", self.engine_kind);
        let memory_count = self.pilot.runtime().map(|rt| rt.memory.len()).unwrap_or(0);
        json!({
            "posture": posture,
            "isDormant": self.pilot.is_dormant(),
            "activeThreads": self.pilot.active_thread_count(),
            "activeSubprocesses": self.pilot.active_subprocess_count(),
            "pendingCheckpoints": self.pending_checkpoints.len(),
            "memoryCount": memory_count,
            "engineKind": engine_kind,
        })
    }

    fn handle_pilot_set_posture(&mut self, args: &[Value]) -> Result<Value, String> {
        let raw = args
            .first()
            .and_then(|v| {
                v.as_str()
                    .or_else(|| v.get("posture").and_then(|p| p.as_str()))
            })
            .ok_or_else(|| "Missing posture string".to_string())?;
        let ai_posture = parse_ai_posture(raw)?;
        self.pilot.transition(ai_posture_to_pilot(ai_posture));
        if self.pilot.is_dormant() {
            self.pending_checkpoints.clear();
        }
        let mut settings = self.storage_lock().settings();
        settings.ai_posture = ai_posture;
        self.save_and_emit_settings(settings);
        let status = self.pilot_status_json();
        self.emit("event:pilot-status-updated", status.clone());
        Ok(status)
    }

    fn handle_pilot_checkpoint_approve(&mut self, args: &[Value]) -> Result<Value, String> {
        let rt = self
            .pilot
            .runtime_mut()
            .ok_or_else(|| "Aether Pilot is dormant in Pure mode".to_string())?;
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
        let now_secs = now_millis() / 1000;
        if let Some(pending) = self.pending_checkpoints.remove(&grant_id) {
            rt.checkpoint_authority
                .verify_and_consume(
                    &pending.grant,
                    &pending.tab_id,
                    pending.action_kind,
                    &pending.dom_hash,
                    now_secs,
                )
                .map_err(|e| format!("Checkpoint verification failed: {e:?}"))?;
        } else {
            let tab_id = obj
                .and_then(|o| o.get("tabId").and_then(|v| v.as_str()))
                .map(String::from)
                .or_else(|| self.tab_state.active_tab_id.clone())
                .unwrap_or_else(|| "active-tab".to_string());
            let dom_hash = [0u8; 32];
            let grant = rt.checkpoint_authority.issue_grant(
                &tab_id,
                ActionKind::FormSubmit,
                dom_hash,
                now_secs,
                60,
            );
            rt.checkpoint_authority
                .verify_and_consume(&grant, &tab_id, ActionKind::FormSubmit, &dom_hash, now_secs)
                .map_err(|e| format!("Checkpoint verification failed: {e:?}"))?;
        }
        let status = self.pilot_status_json();
        self.emit("event:pilot-status-updated", status);
        Ok(json!({ "ok": true, "approved": true, "grantId": grant_id }))
    }

    fn handle_pilot_checkpoint_reject(&mut self, args: &[Value]) -> Result<Value, String> {
        let obj = args.first().and_then(|v| v.as_object());
        let grant_id = obj
            .and_then(|o| {
                o.get("grantId")
                    .or_else(|| o.get("id"))
                    .and_then(|v| v.as_str())
            })
            .map(String::from)
            .unwrap_or_else(|| arg_str(args, 0));
        self.pending_checkpoints.remove(&grant_id);
        let status = self.pilot_status_json();
        self.emit("event:pilot-status-updated", status);
        Ok(json!({ "ok": true, "rejected": true, "grantId": grant_id }))
    }

    fn handle_pilot_tidy_tabs(&self, args: &[Value]) -> Result<Value, String> {
        if self.pilot.is_dormant() {
            return Err("Aether Pilot is dormant in Pure mode".to_string());
        }
        let ws_filter = args
            .first()
            .and_then(|v| {
                v.as_str()
                    .or_else(|| v.get("workspaceId").and_then(|w| w.as_str()))
            })
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let locked = self.locked_workspace_ids();
        let raw_tabs: Vec<RawTabMetadata> = self
            .tabs
            .iter()
            .filter(|t| {
                !t.is_private
                    && !locked.contains(t.workspace_id.as_str())
                    && ws_filter.is_none_or(|ws| t.workspace_id == ws)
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
        let mut by_origin: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        for item in &sanitized {
            let group_key = if item.origin.is_empty() {
                "General".to_string()
            } else {
                item.origin.clone()
            };
            by_origin.entry(group_key).or_default().push(json!(item));
        }
        let suggestions: Vec<Value> = by_origin
            .into_iter()
            .map(|(origin, tabs)| json!({ "origin": origin, "tabs": tabs }))
            .collect();
        Ok(json!({ "ok": true, "payloads": sanitized, "groups": suggestions }))
    }

    fn handle_pilot_generate_boost(&self, args: &[Value]) -> Result<Value, String> {
        if self.pilot.is_dormant() {
            return Err("Aether Pilot is dormant in Pure mode".to_string());
        }
        let obj = args.first().and_then(|v| v.as_object());
        let domain = obj
            .and_then(|o| o.get("domain").and_then(|v| v.as_str()))
            .map(str::trim)
            .unwrap_or("default")
            .to_string();
        let raw_css = obj
            .and_then(|o| {
                o.get("css")
                    .or_else(|| o.get("prompt"))
                    .and_then(|v| v.as_str())
            })
            .map(str::trim)
            .unwrap_or("body { line-height: 1.6; }");
        let candidate_css = if raw_css.contains('{') {
            raw_css.to_string()
        } else {
            // Deterministic safe CSS generation scaffold when given natural-language hint
            let lower = raw_css.to_ascii_lowercase();
            if lower.contains("dark") {
                "html, body { background: #141418 !important; color: #ececf0 !important; }".into()
            } else if lower.contains("focus") || lower.contains("clean") {
                "aside, [role='banner'] { opacity: 0.25 !important; } main, article { max-width: 72ch; margin-inline: auto; }".into()
            } else {
                "body { font-size: 16px; line-height: 1.65; }".into()
            }
        };
        let sanitized_css = sanitize_boost_css(&candidate_css)
            .map_err(|e| format!("Boost CSS rejected by safety sanitizer: {e:?}"))?;
        Ok(json!({ "ok": true, "domain": domain, "css": sanitized_css }))
    }

    fn handle_pilot_memory_list(&self, args: &[Value]) -> Result<Value, String> {
        let Some(rt) = self.pilot.runtime() else {
            return Ok(json!([]));
        };
        let query = args
            .first()
            .and_then(|v| {
                v.as_str()
                    .or_else(|| v.get("query").and_then(|q| q.as_str()))
            })
            .unwrap_or("");
        let facts = rt.memory.search(query);
        Ok(json!(facts))
    }

    fn handle_pilot_memory_upsert(&mut self, args: &[Value]) -> Result<Value, String> {
        let rt = self
            .pilot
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
        if let Some(id) = obj
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if rt.memory.get(id).is_some() {
                let value = obj.get("value").and_then(|v| v.as_str()).unwrap_or("");
                let fact = rt
                    .memory
                    .edit_fact(id, value, Some(tags), now_unix)
                    .map_err(|e| format!("Failed to update memory fact: {e:?}"))?;
                return Ok(json!(fact));
            }
        }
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
        let fact = rt
            .memory
            .add_fact(key, value, source_origin, tags, verified, now_unix)
            .map_err(|e| format!("Failed to add memory fact: {e:?}"))?;
        Ok(json!(fact))
    }

    fn handle_pilot_memory_delete(&mut self, args: &[Value]) -> Result<Value, String> {
        let rt = self
            .pilot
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
        Ok(json!({ "ok": true, "deleted": removed }))
    }

    fn handle_pwa_inspect_manifest(&self, args: &[Value]) -> Result<Value, String> {
        let obj = args.first().and_then(|v| v.as_object());
        let manifest_url = obj
            .and_then(|o| {
                o.get("manifestUrl")
                    .or_else(|| o.get("url"))
                    .and_then(|v| v.as_str())
            })
            .unwrap_or("");
        let manifest_json = obj
            .and_then(|o| o.get("manifestJson").and_then(|v| v.as_str()))
            .unwrap_or("");
        let workspace_id = obj
            .and_then(|o| o.get("workspaceId").and_then(|v| v.as_str()))
            .unwrap_or(&self.tab_state.active_workspace_id);
        let _ = validate_public_pwa_url(manifest_url)?;
        if manifest_json.trim().is_empty() {
            return Ok(json!({ "validUrl": true, "manifestUrl": manifest_url }));
        }
        let app = parse_web_app_manifest(manifest_json, manifest_url, workspace_id)?;
        Ok(json!({ "validUrl": true, "app": app }))
    }

    fn handle_pwa_install_app(&mut self, args: &[Value]) -> Result<Value, String> {
        let obj = args
            .first()
            .and_then(|v| v.as_object())
            .ok_or_else(|| "Expected PWA install payload".to_string())?;
        let workspace_id = obj
            .get("workspaceId")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.tab_state.active_workspace_id)
            .to_string();
        let app: InstalledWebApp = if let Some(raw_json) =
            obj.get("manifestJson").and_then(|v| v.as_str())
        {
            let manifest_url = obj
                .get("manifestUrl")
                .or_else(|| obj.get("url"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing manifestUrl for PWA install".to_string())?;
            parse_web_app_manifest(raw_json, manifest_url, &workspace_id)?
        } else {
            let start_url = obj
                .get("startUrl")
                .or_else(|| obj.get("url"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing startUrl or manifestJson for PWA install".to_string())?;
            let parsed = validate_public_pwa_url(start_url)?;
            let host = parsed.host_str().unwrap_or("app").to_string();
            let name = obj
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&host)
                .to_string();
            let scope = parsed.origin().ascii_serialization();
            let synthetic_manifest = json!({
                "name": name,
                "start_url": parsed.as_str(),
                "scope": scope,
                "display": "standalone",
            });
            parse_web_app_manifest(
                &synthetic_manifest.to_string(),
                parsed.as_str(),
                &workspace_id,
            )?
        };
        if let Some(pos) = self
            .installed_pwas
            .iter()
            .position(|a| a.app_id == app.app_id)
        {
            self.installed_pwas[pos] = app.clone();
        } else {
            self.installed_pwas.push(app.clone());
        }
        save_installed_pwas(&self.runtime.data_dir, &self.installed_pwas)?;
        self.emit("event:pwa-apps-updated", json!(&self.installed_pwas));
        Ok(json!({ "ok": true, "app": app, "apps": self.installed_pwas }))
    }

    fn handle_mods_save(&mut self, args: &[Value]) -> Result<Value, String> {
        let raw = args
            .first()
            .cloned()
            .ok_or_else(|| "Missing Aether Mod manifest".to_string())?;
        let mut mod_manifest: AetherModManifest =
            serde_json::from_value(raw).map_err(|e| format!("Invalid AetherModManifest: {e}"))?;
        if mod_manifest.id.trim().is_empty() {
            mod_manifest.id = format!("mod-{}", Uuid::new_v4().simple());
        }
        let mut settings = self.storage_lock().settings();
        if let Some(pos) = settings
            .aether_mods
            .iter()
            .position(|m| m.id == mod_manifest.id)
        {
            settings.aether_mods[pos] = mod_manifest.clone();
        } else {
            settings.aether_mods.push(mod_manifest.clone());
        }
        let saved = self.save_and_emit_settings(settings);
        self.emit("event:mods-updated", json!(&saved.aether_mods));
        Ok(json!({ "ok": true, "mod": mod_manifest, "mods": saved.aether_mods }))
    }

    fn handle_mods_toggle(&mut self, args: &[Value]) -> Result<Value, String> {
        let obj = args.first().and_then(|v| v.as_object());
        let id = obj
            .and_then(|o| o.get("id").and_then(|v| v.as_str()))
            .map(String::from)
            .unwrap_or_else(|| arg_str(args, 0));
        let enabled = obj
            .and_then(|o| o.get("enabled").and_then(|v| v.as_bool()))
            .or_else(|| args.get(1).and_then(|v| v.as_bool()))
            .ok_or_else(|| "Expected { id, enabled } for mods:toggle".to_string())?;
        let mut settings = self.storage_lock().settings();
        let Some(entry) = settings.aether_mods.iter_mut().find(|m| m.id == id) else {
            return Err(format!("Mod not found: {id}"));
        };
        entry.enabled = enabled;
        let saved = self.save_and_emit_settings(settings);
        self.emit("event:mods-updated", json!(&saved.aether_mods));
        Ok(json!(saved.aether_mods))
    }

    fn handle_mods_remove(&mut self, args: &[Value]) -> Result<Value, String> {
        let id = args
            .first()
            .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
            .map(String::from)
            .unwrap_or_else(|| arg_str(args, 0));
        let mut settings = self.storage_lock().settings();
        let before = settings.aether_mods.len();
        settings.aether_mods.retain(|m| m.id != id);
        if settings.aether_mods.len() == before {
            return Err(format!("Mod not found: {id}"));
        }
        let saved = self.save_and_emit_settings(settings);
        self.emit("event:mods-updated", json!(&saved.aether_mods));
        Ok(json!(saved.aether_mods))
    }

    fn handle_folders_upsert(&mut self, args: &[Value]) -> Result<Value, String> {
        let raw = args
            .first()
            .cloned()
            .ok_or_else(|| "Missing TabFolder payload".to_string())?;
        let mut folder: TabFolder =
            serde_json::from_value(raw).map_err(|e| format!("Invalid TabFolder payload: {e}"))?;
        if folder.id.trim().is_empty() {
            folder.id = format!("folder-{}", Uuid::new_v4().simple());
        }
        if folder.workspace_id.trim().is_empty() {
            folder.workspace_id = self.tab_state.active_workspace_id.clone();
        }
        if let Some(pos) = self.tab_folders.iter().position(|f| f.id == folder.id) {
            self.tab_folders[pos] = folder.clone();
        } else {
            self.tab_folders.push(folder.clone());
        }
        save_tab_folders(&self.runtime.data_dir, &self.tab_folders)?;
        self.emit("event:folders-updated", json!(&self.tab_folders));
        Ok(json!({ "ok": true, "folder": folder, "folders": self.tab_folders }))
    }

    fn handle_folders_delete(&mut self, args: &[Value]) -> Result<Value, String> {
        let id = args
            .first()
            .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
            .map(String::from)
            .unwrap_or_else(|| arg_str(args, 0));
        let before = self.tab_folders.len();
        self.tab_folders.retain(|f| f.id != id);
        if self.tab_folders.len() == before {
            return Err(format!("Folder not found: {id}"));
        }
        let mut cleared_tabs = false;
        for tab in &mut self.tabs {
            if tab.folder_id.as_deref() == Some(id.as_str()) {
                tab.folder_id = None;
                cleared_tabs = true;
            }
        }
        save_tab_folders(&self.runtime.data_dir, &self.tab_folders)?;
        self.emit("event:folders-updated", json!(&self.tab_folders));
        if cleared_tabs {
            self.emit_tabs_now();
            self.persist_session();
        }
        Ok(json!({ "ok": true, "folders": self.tab_folders }))
    }

    fn handle_tabs_archive_today(
        &mut self,
        args: &[Value],
        window: &Window,
    ) -> Result<Value, String> {
        let obj = args.first().and_then(|v| v.as_object());
        let max_age_ms = obj
            .and_then(|o| o.get("maxAgeMs").and_then(|v| v.as_u64()))
            .unwrap_or(DEFAULT_TODAY_ARCHIVE_AGE_MS);
        let ws_filter = obj
            .and_then(|o| o.get("workspaceId").and_then(|v| v.as_str()))
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let now = now_millis();
        let cutoff = now.saturating_sub(max_age_ms);
        let split_ids = self.split_pane_tab_ids();
        let to_archive = select_archivable_today_tab_ids(
            &self.tabs,
            self.tab_state.active_tab_id.as_deref(),
            &split_ids,
            cutoff,
            ws_filter,
        );
        for tid in &to_archive {
            self.close_tab(tid, window);
        }
        Ok(json!({
            "ok": true,
            "archivedCount": to_archive.len(),
            "archivedIds": to_archive,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_pilot::PilotSlot;

    #[test]
    fn pure_posture_maps_to_dormant_pilot_slot_and_frees_on_downgrade() {
        let mut slot = PilotSlot::Dormant;
        slot.transition(ai_posture_to_pilot(AiPosture::Pure));
        assert!(slot.is_dormant());
        assert_eq!(slot.active_thread_count(), 0);
        assert_eq!(slot.active_subprocess_count(), 0);

        slot.transition(ai_posture_to_pilot(AiPosture::Assist));
        assert!(!slot.is_dormant());

        slot.transition(ai_posture_to_pilot(AiPosture::Pure));
        assert!(slot.is_dormant());
    }

    #[test]
    fn archive_today_skips_pinned_tiers_active_and_recent_tabs() {
        let mk = |id: &str, pin_tier: &str, last_touched_at: u64, is_private: bool| Tab {
            id: id.into(),
            url: "https://example.com".into(),
            title: id.into(),
            favicon: String::new(),
            can_go_back: false,
            can_go_forward: false,
            is_loading: false,
            is_pinned: pin_tier != "none",
            is_hibernated: false,
            is_audible: false,
            is_muted: false,
            is_private,
            group_id: None,
            workspace_id: "ws-default".into(),
            memory_kb: 0,
            cpu_percent: 0.0,
            last_active_at: last_touched_at,
            zoom_factor: 1.0,
            scroll_y: None,
            blocked_count: None,
            parent_tab_id: None,
            island_id: None,
            is_suspended: false,
            media_paused: false,
            is_pip: false,
            thumbnail_url: None,
            pin_tier: pin_tier.into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at,
        };

        let tabs = vec![
            mk("old-today", "none", 100, false),
            mk("old-essential", "essential", 100, false),
            mk("old-ws-pin", "workspace", 100, false),
            mk("old-active", "none", 100, false),
            mk("old-split", "none", 100, false),
            mk("old-priv", "none", 100, true),
            mk("fresh-today", "none", 5000, false),
        ];
        let ids = select_archivable_today_tab_ids(
            &tabs,
            Some("old-active"),
            &["old-split".into()],
            1000,
            Some("ws-default"),
        );
        assert_eq!(ids, vec!["old-today".to_string()]);
    }
}
