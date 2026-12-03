use super::{
    arg_str, partition_profile_dir, queue_partition_wipe, safely_remove_unmounted_partition_files,
    BrowserEngine, PendingPartitionWipe,
};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::{effective_global_theme, BrowserSettings, Workspace, INTERNAL_PROTOCOL};
#[cfg(test)]
use aether_core::models::resolve_scheduled_theme_at;
use serde_json::{json, Value};
use std::collections::HashSet;
use tao::window::Window;
use uuid::Uuid;

fn resolve_workspace_theme_with_global(
    workspaces: &[Workspace],
    workspace_id: &str,
    global_theme: String,
) -> String {
    workspaces
        .iter()
        .find(|w| w.id == workspace_id)
        .and_then(|w| w.theme_override.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or(global_theme)
}

/// Resolves the effective theme for `workspace_id`, falling back to `effective_global_theme(settings)`
/// (which evaluates the day/night schedule when enabled) if the workspace has no `theme_override`.
pub(crate) fn resolve_effective_theme_for_workspace(
    workspaces: &[Workspace],
    settings: &BrowserSettings,
    workspace_id: &str,
) -> String {
    let global_theme = effective_global_theme(settings);
    resolve_workspace_theme_with_global(workspaces, workspace_id, global_theme)
}

/// Deterministic variant of [`resolve_effective_theme_for_workspace`] at a given minute of the day.
#[cfg(test)]
pub(crate) fn resolve_effective_theme_for_workspace_at(
    workspaces: &[Workspace],
    settings: &BrowserSettings,
    workspace_id: &str,
    minutes_of_day: u16,
) -> String {
    let global_theme = resolve_scheduled_theme_at(settings, minutes_of_day);
    resolve_workspace_theme_with_global(workspaces, workspace_id, global_theme)
}

impl BrowserEngine {
    pub(super) fn workspace_partition(&self, workspace_id: &str) -> String {
        self.workspaces
            .iter()
            .find(|w| w.id == workspace_id)
            .map(|w| w.partition.clone())
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| format!("persist:{workspace_id}"))
    }

    pub fn effective_theme_for_workspace(&self, workspace_id: &str) -> String {
        resolve_effective_theme_for_workspace(
            &self.workspaces,
            self.storage.settings_ref(),
            workspace_id,
        )
    }

    pub(super) fn clear_or_queue_all_workspaces(&mut self, wipe: PendingPartitionWipe) {
        if wipe.is_empty() {
            return;
        }
        let mut cleared_partitions: HashSet<String> = HashSet::new();
        for tab in &self.tabs {
            let Some(wv) = self.tab_webviews.get(&tab.id) else {
                continue;
            };
            let part = if tab.is_private {
                "private:ephemeral".to_string()
            } else {
                self.workspace_partition(&tab.workspace_id)
            };
            if cleared_partitions.insert(part) {
                if wipe.full_burn {
                    webview2_hooks::clear_webview2_browsing_data(wv);
                } else {
                    webview2_hooks::clear_webview2_browsing_data_granular(
                        wv,
                        wipe.cookies,
                        wipe.cache,
                        wipe.local_storage,
                        wipe.range_ms,
                    );
                }
            }
        }

        let is_full_disk_wipe =
            wipe.full_burn || (wipe.cookies && wipe.cache && wipe.local_storage && wipe.range_ms.is_none());
        let data_dir = self.storage.data_dir().to_path_buf();
        let non_private_ws_ids: Vec<String> = self
            .workspaces
            .iter()
            .filter(|w| !w.is_private)
            .map(|w| w.id.clone())
            .collect();

        let mut dirs_to_wipe: Vec<std::path::PathBuf> = Vec::new();
        for ws_id in non_private_ws_ids {
            let part = self.workspace_partition(&ws_id);
            if !cleared_partitions.contains(&part) {
                queue_partition_wipe(&mut self.pending_partition_wipes, &part, wipe.clone());
                if is_full_disk_wipe {
                    dirs_to_wipe.push(partition_profile_dir(&data_dir, &part));
                }
            }
        }
        if !dirs_to_wipe.is_empty() {
            std::thread::spawn(move || {
                for profile_dir in dirs_to_wipe {
                    safely_remove_unmounted_partition_files(&profile_dir);
                }
            });
        }
    }

    pub(super) fn move_tab_to_workspace_container(
        &mut self,
        tab_id: &str,
        ws_id: &str,
        window: &Window,
    ) -> bool {
        let Some(target_ws) = self.workspaces.iter().find(|w| w.id == ws_id).cloned() else {
            return false;
        };
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return false;
        };
        let old_ws_id = self.tabs[idx].workspace_id.clone();
        let old_private = self.tabs[idx].is_private;
        let url = self.tabs[idx].url.clone();
        let was_hibernated = self.tabs[idx].is_hibernated;

        self.tabs[idx].workspace_id = target_ws.id.clone();
        self.tabs[idx].is_private = target_ws.is_private;
        self.tabs[idx].group_id = None;

        if old_ws_id != target_ws.id {
            self.remove_tab_webview(tab_id);
            if old_private && !target_ws.is_private {
                self.wipe_private_context_if_empty();
            }
            if !was_hibernated && !url.starts_with(INTERNAL_PROTOCOL) {
                self.ensure_tab_webview(tab_id, &url, window);
            }
        }

        self.layout_webviews(window);
        self.emit_tabs_now();
        self.persist_session();
        true
    }

    pub(super) fn handle_ipc_workspaces(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "tab:move-to-workspace" | "tab:reopen-in-workspace" => {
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
                };
                self.workspaces.push(ws.clone());
                self.storage.save_workspaces(self.workspaces.clone());
                self.emit(
                    "event:workspaces-updated",
                    json!({ "workspaces": self.workspaces, "activeWorkspaceId": self.active_workspace_id }),
                );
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
                let updated = self.workspaces.iter_mut().find(|w| w.id == id).map(|w| {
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
                    w.clone()
                });
                if updated.is_some() {
                    self.storage.save_workspaces(self.workspaces.clone());
                    let effective = self.effective_theme_for_workspace(&id);
                    for tab in &self.tabs {
                        if tab.workspace_id == id {
                            if let Some(wv) = self.tab_webviews.get(&tab.id) {
                                webview2_hooks::set_preferred_color_scheme(wv, &effective);
                            }
                        }
                    }
                    if id == self.active_workspace_id {
                        self.last_applied_chrome_theme = effective.clone();
                        let _ = self
                            .proxy
                            .send_event(UserEvent::ThemeChanged(effective));
                    }
                    self.emit(
                        "event:workspaces-updated",
                        json!({ "workspaces": self.workspaces, "activeWorkspaceId": self.active_workspace_id }),
                    );
                    self.persist_session();
                }
                Ok(json!(updated))
            }
            "workspace:switch" => {
                let ws_id = arg_str(args, 0);
                if self.workspaces.iter().any(|w| w.id == ws_id) {
                    self.active_workspace_id = ws_id.clone();
                    let effective = self.effective_theme_for_workspace(&ws_id);
                    for tab in &self.tabs {
                        if tab.workspace_id == ws_id {
                            if let Some(wv) = self.tab_webviews.get(&tab.id) {
                                webview2_hooks::set_preferred_color_scheme(wv, &effective);
                            }
                        }
                    }
                    self.last_applied_chrome_theme = effective.clone();
                    let _ = self
                        .proxy
                        .send_event(UserEvent::ThemeChanged(effective));
                    if let Some(tab_id) = self
                        .tabs
                        .iter()
                        .find(|t| t.workspace_id == ws_id)
                        .map(|t| t.id.clone())
                    {
                        self.activate_tab(&tab_id, window);
                    } else {
                        self.create_tab(None, Some(ws_id), None, true, false, None, None, window);
                    }
                    self.emit(
                        "event:workspaces-updated",
                        json!({ "workspaces": self.workspaces, "activeWorkspaceId": self.active_workspace_id }),
                    );
                }
                Ok(Value::Null)
            }
            "workspace:delete" => {
                self.delete_workspace_by_id(&arg_str(args, 0), window);
                Ok(Value::Null)
            }
            _ => return None,
        };
        Some(res)
    }

    fn delete_workspace_by_id(&mut self, ws_id: &str, window: &Window) {
        if self.workspaces.len() <= 1 {
            return;
        }
        let removed_partition = self
            .workspaces
            .iter()
            .find(|w| w.id == ws_id)
            .map(|w| w.partition.clone());

        let doomed_ids: Vec<String> = self
            .tabs
            .iter()
            .filter(|t| t.workspace_id == ws_id)
            .map(|t| t.id.clone())
            .collect();
        let active_doomed = self
            .active_tab_id
            .as_ref()
            .map(|a| doomed_ids.contains(a))
            .unwrap_or(false);

        self.burn_forgetful_origins_for_closing_tabs(&doomed_ids);
        for tid in &doomed_ids {
            webview2_hooks::cancel_pending_permissions_for_tab(tid);
            self.remove_tab_webview(tid);
            self.password_form_tabs.remove(tid);
        }
        if self.split_view.enabled
            && (self
                .split_view
                .left_tab_id
                .as_ref()
                .map(|id| doomed_ids.contains(id))
                .unwrap_or(false)
                || self
                    .split_view
                    .right_tab_id
                    .as_ref()
                    .map(|id| doomed_ids.contains(id))
                    .unwrap_or(false))
        {
            self.split_view.enabled = false;
            self.split_view.left_tab_id = None;
            self.split_view.right_tab_id = None;
            self.emit("event:split-view-updated", json!(self.split_view));
        }

        self.workspaces.retain(|w| w.id != ws_id);
        self.tabs.retain(|t| t.workspace_id != ws_id);
        self.tab_groups.retain(|g| g.workspace_id != ws_id);
        if let Some(part) = removed_partition {
            self.workspace_contexts.remove(&part);
        }
        self.wipe_private_context_if_empty();
        self.storage.save_workspaces(self.workspaces.clone());
        self.storage.save_tab_groups(self.tab_groups.clone());

        if self.active_workspace_id == ws_id {
            self.active_workspace_id = self.workspaces[0].id.clone();
            self.sync_scheduled_themes_if_changed();
        }
        if active_doomed {
            if let Some(next_id) = self
                .tabs
                .iter()
                .find(|t| t.workspace_id == self.active_workspace_id)
                .or_else(|| self.tabs.first())
                .map(|t| t.id.clone())
            {
                self.activate_tab(&next_id, window);
            } else {
                self.create_tab(
                    None,
                    Some(self.active_workspace_id.clone()),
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

        self.emit("event:groups-updated", json!(self.tab_groups));
        self.emit(
            "event:workspaces-updated",
            json!({ "workspaces": self.workspaces, "activeWorkspaceId": self.active_workspace_id }),
        );
    }
}
