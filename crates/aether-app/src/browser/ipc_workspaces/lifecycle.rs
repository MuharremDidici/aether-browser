//! Workspace container state sync, partition wipes, theme lookup, and tab container moves.

use super::super::{
    partition_profile_dir, queue_partition_wipe, safely_remove_unmounted_partition_files,
    BrowserEngine, PendingPartitionWipe,
};
use super::helpers::{resolve_effective_theme_for_workspace, safely_delete_workspace_profile_dir};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::{Workspace, INTERNAL_PROTOCOL};
use serde_json::json;
use std::collections::HashSet;
use tao::window::Window;

impl BrowserEngine {
    pub(in crate::browser) fn workspace_partition(&self, workspace_id: &str) -> String {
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

    pub(in crate::browser) fn emit_workspaces_updated(&self) {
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
            }
        }
        for tab in &self.tabs {
            if let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) {
                let effective = self.effective_theme_for_workspace(&tab.workspace_id);
                webview2_hooks::set_preferred_color_scheme(wv, &effective);
                webview2_hooks::update_selection_toolbar_theme(wv, &tab.id, &effective);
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

    pub(in crate::browser) fn clear_or_queue_all_workspaces_inner(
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
                if let Some(next_id) = super::super::tab_lifecycle::select_next_tab_in_workspace(
                    &self.tabs, idx, &source_ws,
                ) {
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
}
