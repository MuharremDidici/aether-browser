//! v4 backend IPC handlers: Glance, Aether Pilot (`PilotSlot` / Pure mode),
//! external MCP bridge, async Boost CSS generation, PWA installs, Aether Mods,
//! and Tab Folders / Today archive.

mod boost_css_gen;
mod folders_archive;
mod glance_webview;
mod mcp_ax;
mod mcp_classify;
mod mods_ipc;
mod pilot_core;
mod pwa_ipc;

#[cfg(test)]
mod tests;

pub use mcp_classify::{DeferredMcpAction, DeferredMcpCommand};

pub(crate) use folders_archive::load_tab_folders;
pub(crate) use mcp_classify::clear_ax_snapshot;
pub(super) use mcp_classify::{
    cache_ax_snapshot, derive_mcp_click_action_kind, get_cached_ax_snapshot,
    is_password_ax_binding, parse_mcp_ax_action_result, parse_mcp_external_policy,
    resolve_binding_tree_path,
};
pub(crate) use pilot_core::ai_posture_to_pilot;
pub(in crate::browser) use pilot_core::read_bounded_regular_file;
pub(crate) use pwa_ipc::load_installed_pwas;

use super::{arg_str, BrowserEngine, IpcMessage, IpcReply};
use aether_core::models::now_millis;
use aether_pilot::{classify_action, ActionKind, CheckpointGrant};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::mpsc::Sender;
use tao::window::Window;

const ERR_CHECKPOINT_REQUIRED: i64 = -32004;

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

impl GlanceState {
    fn to_ipc_json(&self) -> Value {
        json!({
            "open": self.is_open,
            "isOpen": self.is_open,
            "url": self.url,
            "title": self.title,
            "sourceTabId": self.parent_tab_id,
            "parentTabId": self.parent_tab_id,
            "workspaceId": self.workspace_id,
            "faviconUrl": self.favicon_url,
            "openedAt": self.opened_at,
            "loading": false,
        })
    }

    fn closed_ipc_json() -> Value {
        json!({
            "open": false,
            "isOpen": false,
            "url": Value::Null,
            "title": Value::Null,
            "sourceTabId": Value::Null,
            "parentTabId": Value::Null,
            "workspaceId": Value::Null,
            "faviconUrl": Value::Null,
            "loading": false,
        })
    }
}

#[derive(Debug)]
pub struct PendingCheckpoint {
    pub grant: CheckpointGrant,
    pub tab_id: String,
    pub origin: String,
    pub action_kind: ActionKind,
    pub dom_hash: [u8; 32],
    pub summary: String,
    pub target_label: Option<String>,
    pub responder: Option<Sender<bool>>,
    pub deferred_mcp: Option<DeferredMcpAction>,
    pub pilot_run_id: Option<String>,
}

impl PendingCheckpoint {
    pub fn to_challenge_json(&self) -> Value {
        let mut obj = json!({
            "id": self.grant.grant_id,
            "tabId": self.tab_id,
            "origin": self.origin,
            "actionKind": format!("{:?}", self.action_kind),
            "riskTier": classify_action(self.action_kind) as u8,
            "summary": self.summary,
            "domNodeHash": bytes_to_hex(&self.dom_hash),
            "createdAt": self.grant.issued_at_unix.saturating_mul(1000),
            "expiresAt": self.grant.expires_at_unix.saturating_mul(1000),
        });
        if let Some(ref label) = self.target_label {
            obj["targetLabel"] = json!(label);
        }
        obj
    }
}

pub(super) fn bytes_to_hex(bytes: &[u8]) -> String {
    aether_core::crypto_util::hex_encode(bytes)
}

impl BrowserEngine {
    pub(super) fn handle_ipc_v4_deferred(&self, msg: &IpcMessage) -> Option<IpcReply> {
        match msg.channel.as_str() {
            "pilot:generate-boost" => Some(self.handle_pilot_generate_boost_deferred(msg)),
            "pwa:inspect-manifest" => Some(self.handle_pwa_inspect_manifest_deferred(msg)),
            "folders:refresh-live" => Some(self.handle_folders_refresh_live_deferred(msg)),
            _ => None,
        }
    }

    pub(super) fn handle_ipc_v4(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            // --- Glance ---
            "glance:open" => self.handle_glance_open(args, window),
            "glance:close" => self.handle_glance_close(),
            "glance:promote-to-tab" => self.handle_glance_promote_to_tab(args, window),
            "glance:promote-to-split" => self.handle_glance_promote_to_split(args, window),

            // --- Aether Pilot & Pure Mode ---
            "pilot:set-posture" => self.handle_pilot_set_posture(args),
            "pilot:get-status" => Ok(self.pilot_status_json()),
            "pilot:checkpoint-approve" => self.handle_pilot_checkpoint_approve(args, window),
            "pilot:checkpoint-reject" => self.handle_pilot_checkpoint_reject(args),
            "pilot:tidy-tabs" => self.handle_pilot_tidy_tabs(args),
            "pilot:memory-list" => self.handle_pilot_memory_list(args),
            "pilot:memory-upsert" => self.handle_pilot_memory_upsert(args),
            "pilot:memory-delete" => self.handle_pilot_memory_delete(args),
            "pilot:run-start" => self.handle_pilot_run_start(args),
            "pilot:run-cancel" => self.handle_pilot_run_cancel(args),
            "pilot:run-status" => self.handle_pilot_run_status(args),
            "pilot:skills-list" => Ok(self.handle_pilot_skills_list()),
            "pilot:skills-upsert" => Ok(self.handle_pilot_skills_upsert(args)),
            "pilot:skills-delete" => Ok(self.handle_pilot_skills_delete(args)),
            "pilot:skills-run" => Ok(self.handle_pilot_skills_run(args, Some(window))),
            "pilot:tasks-list" => Ok(self.handle_pilot_tasks_list()),
            "pilot:tasks-upsert" => Ok(self.handle_pilot_tasks_upsert(args)),
            "pilot:tasks-delete" => Ok(self.handle_pilot_tasks_delete(args)),
            "pilot:tasks-pause" => Ok(self.handle_pilot_tasks_pause(args)),

            // --- Aether Work ---
            "work:expedition-start" => Ok(self.handle_work_expedition_start(args, Some(window))),
            "work:expedition-cancel" => Ok(self.handle_work_expedition_cancel(args)),
            "work:canvas-get" => Ok(self.handle_work_canvas_get(args)),
            "work:canvas-export-md" => Ok(self.handle_work_canvas_export_md(args)),

            // --- PWA ---
            "pwa:list" => Ok(json!(self
                .runtime
                .installed_pwas
                .lock()
                .map(|p| p.clone())
                .unwrap_or_default())),
            "pwa:inspect-manifest" => self.handle_pwa_inspect_manifest(args),
            "pwa:install-app" => self.handle_pwa_install_app(args),
            "pwa:launch-app" => self.handle_pwa_launch_app(args),
            "pwa:remove-app" => self.handle_pwa_remove_app(args),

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
            "folders:refresh-live" => Ok(self.runtime.folders_with_live_items_json()),
            "tabs:archive-today" => self.handle_tabs_archive_today(args, window),
            _ => return None,
        };
        Some(res)
    }

    fn handle_glance_open(&mut self, args: &[Value], window: &Window) -> Result<Value, String> {
        let obj = args.first().and_then(|v| v.as_object());
        let raw_url = obj
            .and_then(|o| o.get("url").and_then(|v| v.as_str()))
            .map(str::to_string)
            .unwrap_or_else(|| arg_str(args, 0));
        let Some(clean_url) = self.sanitize_and_validate_url(raw_url) else {
            return Err("Invalid or blocked Glance URL".to_string());
        };
        let parent_tab_id = obj
            .and_then(|o| {
                o.get("parentTabId")
                    .or_else(|| o.get("sourceTabId"))
                    .and_then(|v| v.as_str())
            })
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
        let parent_ws_id = parent_tab_id
            .as_deref()
            .and_then(|pid| self.tabs.iter().find(|t| t.id == pid))
            .map(|t| t.workspace_id.as_str());
        {
            let locked_ws = self.locked_workspace_ids();
            if locked_ws.contains(workspace_id.as_str())
                || parent_ws_id.is_some_and(|pws| locked_ws.contains(pws))
            {
                return Err("Workspace is locked; unlock it before opening Glance".to_string());
            }
        }
        let parent_is_private = parent_tab_id
            .as_deref()
            .and_then(|pid| self.tabs.iter().find(|t| t.id == pid))
            .is_some_and(|t| t.is_private)
            || self.workspace_is_private(&workspace_id);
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
            url: clean_url.clone(),
            title,
            parent_tab_id,
            workspace_id: workspace_id.clone(),
            favicon_url,
            opened_at: now_millis(),
        };
        let ipc_state = state.to_ipc_json();
        self.glance = Some(state);
        if let Err(err) =
            self.ensure_glance_webview(&clean_url, &workspace_id, parent_is_private, window)
        {
            eprintln!("[aether-glance] falling back to metadata preview: {err}");
            self.hide_glance_webview();
        } else {
            self.layout_webviews(window);
        }
        self.emit("event:glance-updated", ipc_state.clone());
        Ok(json!({ "ok": true, "glance": ipc_state }))
    }

    fn workspace_is_private(&self, ws_id: &str) -> bool {
        ws_id == "ws-private"
            || self
                .tab_state
                .workspaces
                .iter()
                .find(|w| w.id == ws_id)
                .is_some_and(|w| w.is_private || w.id == "ws-private")
    }

    fn handle_glance_close(&mut self) -> Result<Value, String> {
        self.close_glance_webview();
        self.glance = None;
        let closed = GlanceState::closed_ipc_json();
        self.emit("event:glance-updated", closed.clone());
        Ok(json!({ "ok": true, "glance": closed }))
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
        let parent_id = active_glance.as_ref().and_then(|g| g.parent_tab_id.clone());
        let glance_ws_id = active_glance.as_ref().map(|g| g.workspace_id.as_str());
        let parent_ws_id = parent_id
            .as_deref()
            .and_then(|pid| self.tabs.iter().find(|t| t.id == pid))
            .map(|t| t.workspace_id.as_str());
        {
            let locked_ws = self.locked_workspace_ids();
            if locked_ws.contains(ws_id.as_str())
                || glance_ws_id.is_some_and(|gws| locked_ws.contains(gws))
                || parent_ws_id.is_some_and(|pws| locked_ws.contains(pws))
            {
                return Err("Workspace is locked; unlock it before promoting Glance".to_string());
            }
        }
        let parent_is_private = parent_id
            .as_deref()
            .and_then(|pid| self.tabs.iter().find(|t| t.id == pid))
            .is_some_and(|t| t.is_private)
            || self.workspace_is_private(&ws_id)
            || glance_ws_id.is_some_and(|gws| self.workspace_is_private(gws));
        let tab = self.create_tab(
            Some(url),
            Some(ws_id),
            parent_id,
            true,
            false,
            Some(parent_is_private),
            None,
            window,
        );
        self.close_glance_webview();
        self.glance = None;
        self.emit("event:glance-updated", GlanceState::closed_ipc_json());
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
        let ws_id = obj
            .and_then(|o| o.get("workspaceId").and_then(|v| v.as_str()))
            .map(String::from)
            .or_else(|| active_glance.as_ref().map(|g| g.workspace_id.clone()))
            .unwrap_or_else(|| self.tab_state.active_workspace_id.clone());
        let parent_id = active_glance.as_ref().and_then(|g| g.parent_tab_id.clone());
        let glance_ws_id = active_glance.as_ref().map(|g| g.workspace_id.as_str());
        let left_ws_id = self
            .tabs
            .iter()
            .find(|t| t.id == left_id)
            .map(|t| t.workspace_id.as_str());
        let parent_ws_id = parent_id
            .as_deref()
            .and_then(|pid| self.tabs.iter().find(|t| t.id == pid))
            .map(|t| t.workspace_id.as_str());
        {
            let locked_ws = self.locked_workspace_ids();
            if locked_ws.contains(ws_id.as_str())
                || glance_ws_id.is_some_and(|gws| locked_ws.contains(gws))
                || left_ws_id.is_some_and(|lws| locked_ws.contains(lws))
                || parent_ws_id.is_some_and(|pws| locked_ws.contains(pws))
            {
                return Err("Workspace is locked; unlock it before promoting Glance".to_string());
            }
        }
        let is_private = self
            .tabs
            .iter()
            .find(|t| t.id == left_id)
            .is_some_and(|t| t.is_private)
            || parent_id
                .as_deref()
                .and_then(|pid| self.tabs.iter().find(|t| t.id == pid))
                .is_some_and(|t| t.is_private)
            || self.workspace_is_private(&ws_id)
            || glance_ws_id.is_some_and(|gws| self.workspace_is_private(gws));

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
        self.close_glance_webview();
        self.glance = None;
        self.emit("event:glance-updated", GlanceState::closed_ipc_json());
        let split_res = self
            .handle_split_ipc(
                "split:enable",
                &[json!(left_id), json!(right_tab.id.clone())],
                window,
            )
            .unwrap_or_else(|| Err("Split handler unavailable".to_string()))?;
        Ok(json!({ "ok": true, "tab": right_tab, "splitView": split_res }))
    }
}
