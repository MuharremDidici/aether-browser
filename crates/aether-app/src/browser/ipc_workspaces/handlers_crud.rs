//! Workspace create, update, switch, delete, and tab move IPC handlers.

use super::super::{arg_str, BrowserEngine};
use super::helpers::{parse_workspace_switch_args, safely_delete_workspace_profile_dir};
use crate::webview2_hooks;
use aether_core::models::Workspace;
use serde_json::{json, Value};
use tao::window::Window;
use uuid::Uuid;

pub(super) const MAX_BIOMETRIC_AUTO_LOCK_MINUTES: u32 = 1440;

/// Validates `biometricAutoLockMinutes` from a `workspace:update` patch:
/// rejects negative values and non-integers, and caps valid positive integers to `0..=1440`.
pub(super) fn parse_optional_biometric_auto_lock_minutes(
    patch: &Value,
) -> Result<Option<u32>, String> {
    let Some(val) = patch.get("biometricAutoLockMinutes") else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    if let Some(signed) = val.as_i64() {
        if signed < 0 {
            return Err(format!(
                "Invalid biometricAutoLockMinutes: negative value {signed} is not allowed (valid range 0..={MAX_BIOMETRIC_AUTO_LOCK_MINUTES})"
            ));
        }
        return Ok(Some(
            (signed as u64).min(u64::from(MAX_BIOMETRIC_AUTO_LOCK_MINUTES)) as u32,
        ));
    }
    if let Some(unsigned) = val.as_u64() {
        return Ok(Some(
            unsigned.min(u64::from(MAX_BIOMETRIC_AUTO_LOCK_MINUTES)) as u32,
        ));
    }
    Err(format!(
        "Invalid biometricAutoLockMinutes: expected non-negative integer in 0..={MAX_BIOMETRIC_AUTO_LOCK_MINUTES}"
    ))
}

/// Validates `externalAgentPolicy` against the canonical workspace policy allowlist.
/// Private workspaces are ALWAYS forced to `"blocked"`.
pub(super) fn sanitize_external_agent_policy(raw: &str, is_private: bool) -> Option<&'static str> {
    if is_private {
        return Some("blocked");
    }
    match raw.trim().to_ascii_lowercase().as_str() {
        "blocked" => Some("blocked"),
        "read-only" => Some("read-only"),
        "interactive-with-checkpoints" => Some("interactive-with-checkpoints"),
        "autonomous-localhost" => Some("autonomous-localhost"),
        _ => None,
    }
}

impl BrowserEngine {
    pub(super) fn handle_ipc_workspaces_crud(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "tab:move-to-workspace" => {
                let (id, ws_id) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    (
                        obj.get("tabId")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        obj.get("workspaceId")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    )
                } else {
                    (arg_str(args, 0), arg_str(args, 1))
                };
                self.move_tab_to_workspace_container(&id, &ws_id, window);
                Ok(Value::Null)
            }
            "workspace:create" => {
                let id = format!("ws-{}", &Uuid::new_v4().to_string()[..8]);
                let is_private = args.get(3).and_then(|v| v.as_bool()).unwrap_or(false);
                let strict_isolation = if is_private {
                    false
                } else {
                    args.get(4).and_then(|v| v.as_bool()).unwrap_or(false)
                };
                let theme_override = args
                    .get(5)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                let accent_override = args
                    .get(6)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                let ws = Workspace {
                    id: id.clone(),
                    name: arg_str(args, 0),
                    icon: arg_str(args, 1),
                    color: arg_str(args, 2),
                    partition: if is_private {
                        format!("private:{id}")
                    } else {
                        format!("persist:{id}")
                    },
                    is_private,
                    strict_isolation,
                    theme_override,
                    accent_override,
                    route_mode: "direct".into(),
                    locked_by_biometric: false,
                    biometric_auto_lock_minutes: 0,
                    biometric_lock_on_blur: false,
                    external_agent_policy: if is_private {
                        "blocked".into()
                    } else {
                        "read-only".into()
                    },
                    routing_rules: Vec::new(),
                };
                let mut next_ws = self.tab_state.workspaces.clone();
                next_ws.push(ws.clone());
                if let Err(err) = self.storage_lock().save_workspaces(next_ws.clone()) {
                    return Some(Err(format!("Failed to persist workspace: {err}")));
                }
                self.tab_state.workspaces = next_ws;
                self.emit_and_broadcast_workspaces_updated(None);
                Ok(json!(ws))
            }
            "workspace:update" => {
                let (id, patch) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    let wid = obj
                        .get("id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    (wid, Value::Object(obj.clone()))
                } else {
                    (arg_str(args, 0), args.get(1).cloned().unwrap_or(json!({})))
                };
                let target_is_private = self
                    .tab_state
                    .workspaces
                    .iter()
                    .find(|w| w.id == id)
                    .map(|w| w.is_private);
                let parsed_external_agent_policy = if target_is_private == Some(false) {
                    if let Some(policy_val) = patch.get("externalAgentPolicy") {
                        let Some(raw_policy) = policy_val.as_str() else {
                            return Some(Err(
                                "Invalid externalAgentPolicy: expected string".to_string()
                            ));
                        };
                        let Some(valid_policy) = sanitize_external_agent_policy(raw_policy, false)
                        else {
                            return Some(Err(format!("Invalid externalAgentPolicy: {raw_policy}")));
                        };
                        Some(valid_policy.to_string())
                    } else {
                        None
                    }
                } else {
                    None
                };
                let parsed_route_mode =
                    match super::handlers_lock_routing::parse_optional_route_mode_patch(&patch) {
                        Ok(mode) => mode,
                        Err(e) => return Some(Err(e)),
                    };
                let parsed_biometric_auto_lock_minutes =
                    match parse_optional_biometric_auto_lock_minutes(&patch) {
                        Ok(mins) => mins,
                        Err(e) => return Some(Err(e)),
                    };
                if target_is_private.is_some() {
                    if let Some(mode) = parsed_route_mode {
                        if let Err(e) = self.apply_workspace_route_mode_to_tunnel(&id, mode) {
                            return Some(Err(e));
                        }
                    }
                }
                let updated = self
                    .tab_state
                    .workspaces
                    .iter_mut()
                    .find(|w| w.id == id)
                    .map(|w| {
                        if let Some(n) = patch.get("name").and_then(|v| v.as_str()) {
                            if !n.trim().is_empty() {
                                w.name = n.trim().to_string();
                            }
                        }
                        if let Some(i) = patch.get("icon").and_then(|v| v.as_str()) {
                            if !i.trim().is_empty() {
                                w.icon = i.trim().to_string();
                            }
                        }
                        if let Some(c) = patch.get("color").and_then(|v| v.as_str()) {
                            if !c.trim().is_empty() {
                                w.color = c.trim().to_string();
                            }
                        }
                        if !w.is_private {
                            if let Some(strict) =
                                patch.get("strictIsolation").and_then(|v| v.as_bool())
                            {
                                w.strict_isolation = strict;
                            }
                        }
                        if w.is_private {
                            w.external_agent_policy = "blocked".to_string();
                        } else if let Some(ref policy) = parsed_external_agent_policy {
                            w.external_agent_policy = policy.clone();
                        }
                        if let Some(mode) = parsed_route_mode {
                            w.route_mode = mode.as_str().to_string();
                        }
                        if let Some(theme_val) = patch.get("themeOverride") {
                            w.theme_override = theme_val
                                .as_str()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(String::from);
                        }
                        if let Some(accent_val) = patch.get("accentOverride") {
                            w.accent_override = accent_val
                                .as_str()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(String::from);
                        }
                        if let Some(mins) = parsed_biometric_auto_lock_minutes {
                            w.biometric_auto_lock_minutes = mins;
                        }
                        if let Some(lock_blur) =
                            patch.get("biometricLockOnBlur").and_then(|v| v.as_bool())
                        {
                            w.biometric_lock_on_blur = lock_blur;
                        }
                        w.clone()
                    });
                if updated.is_some() {
                    let _ = self
                        .storage_lock()
                        .save_workspaces(self.tab_state.workspaces.clone())
                        .map_err(|err| {
                            eprintln!(
                                "[aether-workspaces] warning: failed to persist workspaces: {err}"
                            );
                        });
                    let effective = self.effective_theme_for_workspace(&id);
                    for tab in &self.tabs {
                        if tab.workspace_id == id {
                            if let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) {
                                webview2_hooks::set_preferred_color_scheme(wv, &effective);
                                webview2_hooks::update_selection_toolbar_theme(
                                    wv, &tab.id, &effective,
                                );
                            }
                        }
                    }
                    if id == self.tab_state.active_workspace_id {
                        self.sync_scheduled_themes_if_changed();
                    }
                    if parsed_route_mode.is_some() {
                        let (mode, port) = self.current_tunnel_mode_and_port();
                        self.set_effective_proxy_port(port);
                        self.runtime.sync_translator_proxy();
                        self.reconcile_tunnel_tab_migration(mode, port, window);
                    }
                    self.emit_and_broadcast_workspaces_updated(None);
                    self.persist_session();
                }
                Ok(json!(updated))
            }
            "workspace:switch" => {
                let (ws_id, target_tab_id) = parse_workspace_switch_args(args);
                if self.tab_state.workspaces.iter().any(|w| w.id == ws_id) {
                    self.validate_split_during_workspace_switch();

                    self.tab_state.active_workspace_id = ws_id.clone();
                    self.on_window_focus_biometric_touch();
                    let effective = self.effective_theme_for_workspace(&ws_id);
                    for tab in &self.tabs {
                        if tab.workspace_id == ws_id {
                            if let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) {
                                webview2_hooks::set_preferred_color_scheme(wv, &effective);
                                webview2_hooks::update_selection_toolbar_theme(
                                    wv, &tab.id, &effective,
                                );
                            }
                        }
                    }
                    self.sync_scheduled_themes_if_changed();

                    let split_ids = self.split_pane_tab_ids();
                    let chosen_tab = target_tab_id
                        .filter(|tid| {
                            self.tabs
                                .iter()
                                .any(|t| t.id == *tid && t.workspace_id == ws_id)
                        })
                        .or_else(|| {
                            self.tabs
                                .iter()
                                .find(|t| t.workspace_id == ws_id && split_ids.contains(&t.id))
                                .map(|t| t.id.clone())
                        })
                        .or_else(|| {
                            self.tabs
                                .iter()
                                .find(|t| t.workspace_id == ws_id)
                                .map(|t| t.id.clone())
                        });

                    if let Some(tab_id) = chosen_tab {
                        self.activate_tab(&tab_id, window);
                    } else {
                        self.create_tab(None, Some(ws_id), None, true, false, None, None, window);
                    }
                    self.emit_workspaces_updated();
                }
                Ok(Value::Null)
            }
            "workspace:delete" => self
                .delete_workspace_by_id(&arg_str(args, 0), window)
                .map(|()| Value::Null),
            _ => return None,
        };
        Some(res)
    }

    fn delete_workspace_by_id(&mut self, ws_id: &str, window: &Window) -> Result<(), String> {
        if self.tab_state.workspaces.len() <= 1 {
            return Ok(());
        }
        let Some((part, is_private, route_mode)) = self
            .tab_state
            .workspaces
            .iter()
            .find(|w| w.id == ws_id)
            .map(|w| (w.partition.clone(), w.is_private, w.route_mode.clone()))
        else {
            return Ok(());
        };

        let doomed_ids: Vec<String> = self
            .tabs
            .iter()
            .filter(|t| t.workspace_id == ws_id)
            .map(|t| t.id.clone())
            .collect();
        let active_doomed = self
            .tab_state
            .active_tab_id
            .as_ref()
            .map(|a| doomed_ids.contains(a))
            .unwrap_or(false);

        if active_doomed {
            self.exit_html_fullscreen_if_active(window);
        }
        if self
            .vault_ui
            .pending_password_prompt
            .as_ref()
            .is_some_and(|p| doomed_ids.contains(&p.tab_id))
        {
            self.clear_pending_password_prompt();
        }
        self.burn_forgetful_origins_for_closing_tabs(&doomed_ids);
        for tid in &doomed_ids {
            self.teardown_tab_resources(tid);
        }
        let doomed_refs: Vec<&str> = doomed_ids.iter().map(String::as_str).collect();
        self.handle_removed_tabs_in_split(&doomed_refs);

        self.tab_state.workspaces.retain(|w| w.id != ws_id);
        super::handlers_lock_routing::clear_biometric_unlock_time(ws_id);
        if let Some(ref tunnel) = self.tunnel {
            let removed = tunnel.remove_workspace_lane(ws_id);
            tunnel.remove_workspace_proxy_password(ws_id);
            if !removed && route_mode != "direct" {
                eprintln!(
                    "[aether-workspaces] warning: no tunnel lane found to remove for deleted workspace {ws_id} (route_mode={route_mode})"
                );
            }
        } else if route_mode != "direct" {
            eprintln!(
                "[aether-workspaces] warning: tunnel subsystem unavailable while deleting workspace {ws_id} (route_mode={route_mode})"
            );
        }
        {
            let (mode, port) = self.current_tunnel_mode_and_port();
            self.set_effective_proxy_port(port);
            self.runtime.sync_translator_proxy();
            self.reconcile_tunnel_tab_migration(mode, port, window);
        }
        self.prune_folders_for_workspace(ws_id);
        self.tabs.retain(|t| t.workspace_id != ws_id);
        self.tab_state
            .tab_groups
            .retain(|g| g.workspace_id != ws_id);
        self.tab_state
            .closed_tabs
            .retain(|c| c.workspace_id != ws_id);
        let data_dir = self.storage_lock().data_dir().to_path_buf();
        self.security.pending_partition_wipes.remove(&part);
        self.runtime.remove_pending_partition_wipe(&part);
        if self.security.mounted_partitions.remove(&part) {
            self.runtime.unmount_partition(&part);
        }
        if !is_private && !self.runtime.is_partition_mounted_anywhere(&part) {
            if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
                safely_delete_workspace_profile_dir(&data_dir, &part);
            }) {
                eprintln!(
                    "[aether-workspaces] failed to queue workspace profile dir cleanup: {err}"
                );
            }
        }
        self.wipe_private_context_if_empty();
        self.purge_private_downloads_if_empty();
        let mut persist_err: Option<String> = None;
        {
            let mut storage = self.storage_lock();
            if let Err(err) = storage.save_workspaces(self.tab_state.workspaces.clone()) {
                eprintln!("[aether-workspaces] warning: failed to persist workspaces: {err}");
                persist_err = Some(format!("Failed to persist workspaces: {err}"));
            }
            if let Err(err) = storage.save_tab_groups(self.tab_state.tab_groups.clone()) {
                eprintln!("[aether-workspaces] warning: failed to persist tab groups: {err}");
                if persist_err.is_none() {
                    persist_err = Some(format!("Failed to persist tab groups: {err}"));
                }
            }
        }

        if self.tab_state.active_workspace_id == ws_id {
            self.tab_state.active_workspace_id = self.tab_state.workspaces[0].id.clone();
            self.sync_scheduled_themes_if_changed();
        }
        if active_doomed {
            if let Some(next_id) = super::super::tab_lifecycle::select_next_tab_in_workspace(
                &self.tabs,
                0,
                &self.tab_state.active_workspace_id,
            ) {
                self.activate_tab(&next_id, window);
            } else {
                self.create_tab(
                    None,
                    Some(self.tab_state.active_workspace_id.clone()),
                    None,
                    true,
                    false,
                    None,
                    None,
                    window,
                );
            }
        } else {
            self.layout_webviews(window);
            self.emit_tabs_now();
            self.persist_session();
        }

        self.sync_telemetry_active();
        self.emit("event:groups-updated", json!(self.tab_state.tab_groups));
        self.emit_and_broadcast_workspaces_updated(Some(ws_id.to_string()));
        if let Some(err) = persist_err {
            Err(err)
        } else {
            Ok(())
        }
    }
}
