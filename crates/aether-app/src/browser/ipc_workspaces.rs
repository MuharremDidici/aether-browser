use super::{
    arg_str, partition_profile_dir, queue_partition_wipe, remove_dir_with_retry,
    safely_remove_unmounted_partition_files, sanitize_partition_dir, BrowserEngine,
    PendingPartitionWipe,
};
use crate::events::UserEvent;
use crate::webview2_hooks;
#[cfg(test)]
use aether_core::models::resolve_scheduled_theme_at;
use aether_core::models::{effective_global_theme, BrowserSettings, Workspace, INTERNAL_PROTOCOL};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::Path;
use tao::window::Window;
use uuid::Uuid;

/// Parses `(workspace_id, optional_target_tab_id)` for `workspace:switch` across positional and object arg shapes.
pub(crate) fn parse_workspace_switch_args(args: &[Value]) -> (String, Option<String>) {
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        let ws_id = obj
            .get("workspaceId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let target_tab_id = obj
            .get("targetTabId")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        (ws_id, target_tab_id)
    } else {
        let ws_id = arg_str(args, 0);
        let target_tab_id = args
            .get(1)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        (ws_id, target_tab_id)
    }
}

/// Safely removes the on-disk `Profiles/<partition>` directory for a deleted non-default,
/// non-private workspace after its `WebContext` has been dropped, strictly boundary-checked
/// within `<data_dir>/Profiles`.
pub(crate) fn safely_delete_workspace_profile_dir(data_dir: &Path, partition: &str) -> bool {
    let trimmed = partition.trim();
    if trimmed.is_empty()
        || trimmed == "persist:personal"
        || trimmed == "persist:ws-default"
        || trimmed == "private:ephemeral"
        || trimmed.starts_with("private:")
    {
        return false;
    }

    let sanitized = sanitize_partition_dir(trimmed);
    if sanitized.is_empty()
        || sanitized == "."
        || sanitized == ".."
        || sanitized.contains('/')
        || sanitized.contains('\\')
    {
        return false;
    }

    let profiles_root = data_dir.join("Profiles");
    if !profiles_root.is_dir() {
        return false;
    }
    let expected_target = partition_profile_dir(data_dir, trimmed);
    if expected_target.parent() != Some(profiles_root.as_path()) {
        return false;
    }
    if !expected_target.exists() {
        return false;
    }
    if let Ok(meta) = std::fs::symlink_metadata(&expected_target) {
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return false;
        }
    }
    let Ok(canon_root) = std::fs::canonicalize(&profiles_root) else {
        return false;
    };
    let Ok(canon_target) = std::fs::canonicalize(&expected_target) else {
        return false;
    };
    if canon_target == canon_root || canon_target.parent() != Some(canon_root.as_path()) {
        return false;
    }

    remove_dir_with_retry(canon_target);
    true
}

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
        self.tab_state
            .workspaces
            .iter()
            .find(|w| w.id == workspace_id)
            .map(|w| w.partition.clone())
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| format!("persist:{workspace_id}"))
    }

    pub fn effective_theme_for_workspace(&self, workspace_id: &str) -> String {
        let storage = self.storage_lock();
        resolve_effective_theme_for_workspace(
            &self.tab_state.workspaces,
            storage.settings_ref(),
            workspace_id,
        )
    }

    pub(super) fn emit_workspaces_updated(&self) {
        self.emit(
            "event:workspaces-updated",
            json!({
                "workspaces": self.tab_state.workspaces,
                "activeWorkspaceId": self.tab_state.active_workspace_id,
            }),
        );
    }

    pub(super) fn emit_and_broadcast_workspaces_updated(
        &self,
        deleted_workspace_id: Option<String>,
    ) {
        self.emit_workspaces_updated();
        let _ = self
            .proxy
            .send_event(UserEvent::WorkspacesUpdatedBroadcast {
                source_window_id: self.window_id,
                workspaces: self.tab_state.workspaces.clone(),
                deleted_workspace_id,
            });
    }

    pub fn on_workspaces_synced_from_sibling(
        &mut self,
        workspaces: &[Workspace],
        deleted_workspace_id: Option<&str>,
        window: &Window,
    ) {
        self.tab_state.workspaces = workspaces.to_vec();
        if self.tab_state.workspaces.is_empty() {
            self.tab_state.workspaces = aether_core::models::default_workspaces();
        }
        let mut tabs_changed = false;
        let mut groups_changed = false;
        if let Some(ws_id) = deleted_workspace_id {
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
                .is_some_and(|a| doomed_ids.contains(a));
            if !doomed_ids.is_empty() {
                tabs_changed = true;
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
                    webview2_hooks::cancel_pending_permissions_for_tab(tid);
                    self.remove_tab_webview(tid);
                    self.vault_ui.password_form_tabs.remove(tid);
                    self.tab_state.tab_nav_history.remove(tid);
                    self.security.pending_allowed_local_files.remove(tid);
                    if let Ok(mut sh) = self.shield.lock() {
                        sh.prune_tab(tid);
                    }
                }
                if self.tab_state.split_view.enabled
                    && (self
                        .tab_state
                        .split_view
                        .left_tab_id
                        .as_ref()
                        .is_some_and(|id| doomed_ids.contains(id))
                        || self
                            .tab_state
                            .split_view
                            .right_tab_id
                            .as_ref()
                            .is_some_and(|id| doomed_ids.contains(id)))
                {
                    self.tab_state.split_view.enabled = false;
                    self.tab_state.split_view.left_tab_id = None;
                    self.tab_state.split_view.right_tab_id = None;
                    self.emit("event:split-view-updated", json!(self.tab_state.split_view));
                }
                self.tabs.retain(|t| t.workspace_id != ws_id);
                self.tab_state
                    .closed_tabs
                    .retain(|c| c.workspace_id != ws_id);
            }
            let prev_groups_len = self.tab_state.tab_groups.len();
            self.tab_state
                .tab_groups
                .retain(|g| g.workspace_id != ws_id);
            groups_changed = self.tab_state.tab_groups.len() != prev_groups_len;

            let part = format!("persist:{ws_id}");
            let is_priv = ws_id.starts_with("private:")
                || self
                    .tabs
                    .iter()
                    .any(|t| t.workspace_id == ws_id && t.is_private);
            if self.security.mounted_partitions.remove(&part) {
                self.runtime.unmount_partition(&part);
            }
            self.runtime.remove_pending_partition_wipe(&part);
            if !is_priv && !self.runtime.is_partition_mounted_anywhere(&part) {
                let data_dir = self.storage_lock().data_dir().to_path_buf();
                safely_delete_workspace_profile_dir(&data_dir, &part);
            }
            self.wipe_private_context_if_empty();
            self.purge_private_downloads_if_empty();
            if self.tab_state.active_workspace_id == ws_id {
                self.tab_state.active_workspace_id = self.tab_state.workspaces[0].id.clone();
                self.sync_scheduled_themes_if_changed();
            }
            if active_doomed {
                if let Some(next_id) = super::tab_lifecycle::select_next_tab_in_workspace(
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
            }
        }
        for tab in &self.tabs {
            if let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) {
                let effective = self.effective_theme_for_workspace(&tab.workspace_id);
                webview2_hooks::set_preferred_color_scheme(wv, &effective);
            }
        }
        self.sync_scheduled_themes_if_changed();
        if tabs_changed {
            self.layout_webviews(window);
            self.emit_tabs_now();
            self.sync_telemetry_active();
        }
        if groups_changed {
            self.emit("event:groups-updated", json!(self.tab_state.tab_groups));
        }
        self.emit_workspaces_updated();
    }

    pub(super) fn clear_or_queue_all_workspaces_inner(
        &mut self,
        wipe: PendingPartitionWipe,
        skip_disk_wipe: bool,
    ) -> HashSet<String> {
        let mut cleared_partitions: HashSet<String> = HashSet::new();
        if wipe.is_empty() {
            return cleared_partitions;
        }
        for tab in &self.tabs {
            let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) else {
                continue;
            };
            let part = if tab.is_private {
                "private:ephemeral".to_string()
            } else {
                self.workspace_partition(&tab.workspace_id)
            };
            if cleared_partitions.insert(part) {
                webview2_hooks::clear_server_certificate_error_actions(wv);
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

        if skip_disk_wipe {
            return cleared_partitions;
        }

        let is_full_disk_wipe = wipe.full_burn
            || (wipe.cookies && wipe.cache && wipe.local_storage && wipe.range_ms.is_none());
        let data_dir = self.storage_lock().data_dir().to_path_buf();
        let non_private_ws_ids: Vec<String> = self
            .tab_state
            .workspaces
            .iter()
            .filter(|w| !w.is_private)
            .map(|w| w.id.clone())
            .collect();

        let mut dirs_to_wipe: Vec<std::path::PathBuf> = Vec::new();
        for ws_id in non_private_ws_ids {
            let part = self.workspace_partition(&ws_id);
            if !cleared_partitions.contains(&part) {
                queue_partition_wipe(
                    &mut self.security.pending_partition_wipes,
                    &part,
                    wipe.clone(),
                );
                if is_full_disk_wipe && !self.security.mounted_partitions.contains(&part) {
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
        cleared_partitions
    }

    pub(super) fn move_tab_to_workspace_container(
        &mut self,
        tab_id: &str,
        ws_id: &str,
        window: &Window,
    ) -> bool {
        let Some(target_ws) = self
            .tab_state
            .workspaces
            .iter()
            .find(|w| w.id == ws_id)
            .cloned()
        else {
            return false;
        };
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return false;
        };
        let old_ws_id = self.tabs[idx].workspace_id.clone();
        let old_private = self.tabs[idx].is_private;
        let url = self.tabs[idx].url.clone();
        let was_hibernated = self.tabs[idx].is_hibernated;
        let was_active = self.tab_state.active_tab_id.as_deref() == Some(tab_id);

        if old_ws_id != target_ws.id {
            if was_active {
                self.exit_html_fullscreen_if_active(window);
            }
            if self.tab_state.split_view.enabled
                && (self.tab_state.split_view.left_tab_id.as_deref() == Some(tab_id)
                    || self.tab_state.split_view.right_tab_id.as_deref() == Some(tab_id))
            {
                self.tab_state.split_view.enabled = false;
                self.tab_state.split_view.left_tab_id = None;
                self.tab_state.split_view.right_tab_id = None;
                self.emit("event:split-view-updated", json!(self.tab_state.split_view));
            }

            self.maybe_burn_origin_on_leave_with_closing(
                tab_id,
                &url,
                aether_core::models::INTERNAL_NEW_TAB_URL,
                true,
            );
            webview2_hooks::cancel_pending_permissions_for_tab(tab_id);
            self.vault_ui.password_form_tabs.remove(tab_id);
            self.security.tab_certificates.remove(tab_id);
            self.tab_state.tab_media_states.remove(tab_id);
            self.tab_state.tab_nav_history.remove(tab_id);
            let preserved_local_file = self
                .security
                .pending_allowed_local_files
                .remove(tab_id)
                .or_else(|| aether_shield::is_safe_local_file_url(&url).then(|| url.clone()));
            if self
                .vault_ui
                .pending_password_prompt
                .as_ref()
                .map(|p| p.tab_id.as_str())
                == Some(tab_id)
            {
                self.clear_pending_password_prompt();
            }

            self.tabs[idx].workspace_id = target_ws.id.clone();
            self.tabs[idx].is_private = target_ws.is_private;
            self.tabs[idx].group_id = None;
            self.tabs[idx].island_id = None;
            self.tabs[idx].is_loading = false;
            self.tabs[idx].is_audible = false;
            self.tabs[idx].media_paused = false;
            self.tabs[idx].is_pip = false;
            self.tabs[idx].is_suspended = false;
            self.tabs[idx].can_go_back = false;
            self.tabs[idx].can_go_forward = false;
            self.tabs[idx].memory_kb = 0;
            self.tabs[idx].cpu_percent = 0.0;
            self.tabs[idx].scroll_y = None;

            self.remove_tab_webview(tab_id);
            webview2_hooks::register_tab_workspace_id(tab_id, &target_ws.id);
            if let Some(local_url) = preserved_local_file {
                self.security
                    .pending_allowed_local_files
                    .insert(tab_id.to_string(), local_url.clone());
                webview2_hooks::set_allowed_local_file_for_tab(tab_id, Some(local_url));
            }
            if old_private && !target_ws.is_private {
                self.wipe_private_context_if_empty();
                self.purge_private_downloads_if_empty();
            }
            if self.tab_state.active_workspace_id == target_ws.id
                && !was_hibernated
                && !url.starts_with(INTERNAL_PROTOCOL)
            {
                self.ensure_tab_webview(tab_id, &url, window);
            }

            if was_active && self.tab_state.active_workspace_id != target_ws.id {
                let source_ws = self.tab_state.active_workspace_id.clone();
                if let Some(next_id) =
                    super::tab_lifecycle::select_next_tab_in_workspace(&self.tabs, idx, &source_ws)
                {
                    self.activate_tab(&next_id, window);
                    return true;
                } else {
                    self.create_tab(None, Some(source_ws), None, true, false, None, None, window);
                    return true;
                }
            } else if self.tab_state.active_tab_id.is_none()
                && self.tab_state.active_workspace_id == target_ws.id
            {
                self.activate_tab(tab_id, window);
                return true;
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
                self.tab_state.workspaces.push(ws.clone());
                self.storage_lock()
                    .save_workspaces(self.tab_state.workspaces.clone());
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
                    self.storage_lock()
                        .save_workspaces(self.tab_state.workspaces.clone());
                    let effective = self.effective_theme_for_workspace(&id);
                    for tab in &self.tabs {
                        if tab.workspace_id == id {
                            if let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) {
                                webview2_hooks::set_preferred_color_scheme(wv, &effective);
                            }
                        }
                    }
                    if id == self.tab_state.active_workspace_id {
                        self.sync_scheduled_themes_if_changed();
                    }
                    self.emit_and_broadcast_workspaces_updated(None);
                    self.persist_session();
                }
                Ok(json!(updated))
            }
            "workspace:switch" => {
                let (ws_id, target_tab_id) = parse_workspace_switch_args(args);
                if self.tab_state.workspaces.iter().any(|w| w.id == ws_id) {
                    if self.tab_state.split_view.enabled {
                        let left_in_ws = self
                            .tab_state
                            .split_view
                            .left_tab_id
                            .as_deref()
                            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
                            .map(|t| t.workspace_id == ws_id)
                            .unwrap_or(false);
                        let right_in_ws = self
                            .tab_state
                            .split_view
                            .right_tab_id
                            .as_deref()
                            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
                            .map(|t| t.workspace_id == ws_id)
                            .unwrap_or(false);
                        if !left_in_ws || !right_in_ws {
                            self.tab_state.split_view.enabled = false;
                            self.tab_state.split_view.left_tab_id = None;
                            self.tab_state.split_view.right_tab_id = None;
                            self.emit("event:split-view-updated", json!(self.tab_state.split_view));
                        }
                    }

                    self.tab_state.active_workspace_id = ws_id.clone();
                    let effective = self.effective_theme_for_workspace(&ws_id);
                    for tab in &self.tabs {
                        if tab.workspace_id == ws_id {
                            if let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) {
                                webview2_hooks::set_preferred_color_scheme(wv, &effective);
                            }
                        }
                    }
                    self.sync_scheduled_themes_if_changed();

                    let chosen_tab = target_tab_id
                        .filter(|tid| {
                            self.tabs
                                .iter()
                                .any(|t| t.id == *tid && t.workspace_id == ws_id)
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
            "workspace:delete" => {
                self.delete_workspace_by_id(&arg_str(args, 0), window);
                Ok(Value::Null)
            }
            _ => return None,
        };
        Some(res)
    }

    fn delete_workspace_by_id(&mut self, ws_id: &str, window: &Window) {
        if self.tab_state.workspaces.len() <= 1 {
            return;
        }
        let Some((part, is_private)) = self
            .tab_state
            .workspaces
            .iter()
            .find(|w| w.id == ws_id)
            .map(|w| (w.partition.clone(), w.is_private))
        else {
            return;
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
            webview2_hooks::cancel_pending_permissions_for_tab(tid);
            self.remove_tab_webview(tid);
            self.vault_ui.password_form_tabs.remove(tid);
            self.tab_state.tab_nav_history.remove(tid);
            self.security.pending_allowed_local_files.remove(tid);
            if let Ok(mut sh) = self.shield.lock() {
                sh.prune_tab(tid);
            }
        }
        if self.tab_state.split_view.enabled
            && (self
                .tab_state
                .split_view
                .left_tab_id
                .as_ref()
                .map(|id| doomed_ids.contains(id))
                .unwrap_or(false)
                || self
                    .tab_state
                    .split_view
                    .right_tab_id
                    .as_ref()
                    .map(|id| doomed_ids.contains(id))
                    .unwrap_or(false))
        {
            self.tab_state.split_view.enabled = false;
            self.tab_state.split_view.left_tab_id = None;
            self.tab_state.split_view.right_tab_id = None;
            self.emit("event:split-view-updated", json!(self.tab_state.split_view));
        }

        self.tab_state.workspaces.retain(|w| w.id != ws_id);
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
            safely_delete_workspace_profile_dir(&data_dir, &part);
        }
        self.wipe_private_context_if_empty();
        self.purge_private_downloads_if_empty();
        {
            let mut storage = self.storage_lock();
            storage.save_workspaces(self.tab_state.workspaces.clone());
            storage.save_tab_groups(self.tab_state.tab_groups.clone());
        }

        if self.tab_state.active_workspace_id == ws_id {
            self.tab_state.active_workspace_id = self.tab_state.workspaces[0].id.clone();
            self.sync_scheduled_themes_if_changed();
        }
        if active_doomed {
            if let Some(next_id) = super::tab_lifecycle::select_next_tab_in_workspace(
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_workspace_switch_args_accepts_positional_and_object_target_tab() {
        assert_eq!(
            parse_workspace_switch_args(&[json!("ws-work")]),
            ("ws-work".into(), None)
        );
        assert_eq!(
            parse_workspace_switch_args(&[json!("ws-work"), json!("tab-42")]),
            ("ws-work".into(), Some("tab-42".into()))
        );
        assert_eq!(
            parse_workspace_switch_args(&[json!("ws-work"), json!("   ")]),
            ("ws-work".into(), None)
        );
        assert_eq!(
            parse_workspace_switch_args(&[json!({
                "workspaceId": "ws-research",
                "targetTabId": "tab-99"
            })]),
            ("ws-research".into(), Some("tab-99".into()))
        );
    }

    #[test]
    fn safely_delete_workspace_profile_dir_enforces_profiles_boundary() {
        let root = std::env::temp_dir().join(format!("aether-ws-del-{}", Uuid::new_v4()));
        let default_prof = root.join("WebView2Profile");
        let work_prof = partition_profile_dir(&root, "persist:ws-work");
        let sibling_prof = partition_profile_dir(&root, "persist:ws-other");

        std::fs::create_dir_all(default_prof.join("EBWebView")).unwrap();
        std::fs::create_dir_all(work_prof.join("EBWebView")).unwrap();
        std::fs::create_dir_all(sibling_prof.join("EBWebView")).unwrap();

        // Default/private partitions must never be deleted
        assert!(!safely_delete_workspace_profile_dir(
            &root,
            "persist:personal"
        ));
        assert!(!safely_delete_workspace_profile_dir(
            &root,
            "persist:ws-default"
        ));
        assert!(!safely_delete_workspace_profile_dir(
            &root,
            "private:ephemeral"
        ));
        assert!(!safely_delete_workspace_profile_dir(
            &root,
            "private:ws-123"
        ));
        assert!(default_prof.exists());

        // Valid custom workspace profile inside Profiles/ is deleted, sibling untouched
        assert!(safely_delete_workspace_profile_dir(
            &root,
            "persist:ws-work"
        ));
        assert!(!work_prof.exists());
        assert!(sibling_prof.exists());

        let _ = std::fs::remove_dir_all(&root);
    }
}
