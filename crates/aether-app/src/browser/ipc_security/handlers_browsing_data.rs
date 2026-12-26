//! Clear browsing data IPC, sibling broadcast sync, and multi-window panic burn phases.

use super::super::{
    partition_profile_dir, queue_partition_wipe, safely_remove_unmounted_partition_files,
    BrowserEngine, IpcMessage, IpcReply, PendingPartitionWipe,
};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::{ClearBrowsingDataOptions, SplitViewState};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Arc;
use tao::window::Window;

impl BrowserEngine {
    fn clear_downloads_for_browsing_data(&mut self, effective_range: Option<u64>) -> Option<u64> {
        let download_cutoff =
            effective_range.map(|ms| aether_core::models::now_millis().saturating_sub(ms));
        let keep_download = |d: &aether_core::models::DownloadItem| {
            d.state == "progressing"
                || d.state == "paused"
                || download_cutoff.is_some_and(|ts| d.completed_at.unwrap_or(d.started_at) < ts)
        };
        let mut deleted_ids: Vec<String> = {
            let mut dls = self
                .runtime
                .shared_downloads
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let ids = dls
                .iter()
                .filter(|d| !keep_download(d))
                .map(|d| d.id.clone())
                .collect();
            dls.retain(keep_download);
            self.session
                .private_download_ids
                .retain(|pid| dls.iter().any(|d| &d.id == pid));
            ids
        };
        {
            let mut storage = self.storage_lock();
            let mut stored = storage.list_downloads();
            for d in &stored {
                if !keep_download(d) && !deleted_ids.iter().any(|id| id == &d.id) {
                    deleted_ids.push(d.id.clone());
                }
            }
            stored.retain(keep_download);
            let _ = storage.save_downloads(stored);
        }
        super::super::ipc_data::mark_downloads_deleted(deleted_ids);
        self.emit_and_broadcast_downloads_updated();
        download_cutoff
    }

    fn queue_unmounted_wipes_for_clear_data(
        &self,
        target_part: Option<&str>,
        seen_parts: &HashSet<String>,
        live_tabs_empty: bool,
        wipe: &PendingPartitionWipe,
    ) {
        let is_full_disk_wipe =
            wipe.cookies && wipe.cache && wipe.local_storage && wipe.range_ms.is_none();
        if let Some(part) = target_part {
            if live_tabs_empty && !part.starts_with("private:") {
                let scope = webview2_hooks::security_cert::cert_scope_for_tab(false, part);
                webview2_hooks::security_cert::clear_temp_cert_bypasses_for_scope(&scope);
                if !self.runtime.is_partition_mounted_anywhere(part) {
                    self.runtime.queue_partition_wipe(part, wipe.clone());
                    if is_full_disk_wipe {
                        let data_dir = self.storage_lock().data_dir().to_path_buf();
                        let profile_dir = partition_profile_dir(&data_dir, part);
                        if let Err(err) =
                            crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
                                safely_remove_unmounted_partition_files(&profile_dir);
                            })
                        {
                            eprintln!("[aether-security] failed to queue partition wipe: {err}");
                        }
                    }
                }
            }
            return;
        }
        webview2_hooks::security_cert::clear_all_temp_cert_bypasses();
        let data_dir = self.storage_lock().data_dir().to_path_buf();
        let non_private_ws_ids: Vec<String> = self
            .tab_state
            .workspaces
            .iter()
            .filter(|w| !w.is_private)
            .map(|w| w.id.clone())
            .collect();
        let mut dirs_to_wipe = Vec::new();
        for ws_id in non_private_ws_ids {
            let part = self.workspace_partition(&ws_id);
            if !seen_parts.contains(&part) && !self.runtime.is_partition_mounted_anywhere(&part) {
                self.runtime.queue_partition_wipe(&part, wipe.clone());
                if is_full_disk_wipe && !self.security.mounted_partitions.contains(&part) {
                    dirs_to_wipe.push(partition_profile_dir(&data_dir, &part));
                }
            }
        }
        if !dirs_to_wipe.is_empty() {
            if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
                for profile_dir in dirs_to_wipe {
                    safely_remove_unmounted_partition_files(&profile_dir);
                }
            }) {
                eprintln!("[aether-security] failed to queue partition wipes: {err}");
            }
        }
    }

    pub(super) fn handle_clear_browsing_data_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let opts = match msg.args.first() {
            None | Some(Value::Null) => ClearBrowsingDataOptions::default(),
            Some(val) => match serde_json::from_value::<ClearBrowsingDataOptions>(val.clone()) {
                Ok(parsed) => parsed,
                Err(e) => {
                    return IpcReply::Immediate(
                        msg.id.clone(),
                        false,
                        json!(format!("Invalid ClearBrowsingDataOptions payload: {e}")),
                    );
                }
            },
        };
        let effective_range = opts.effective_range_ms();
        let effective_storage = opts.effective_local_storage();
        if opts.cache || opts.history {
            crate::translator::clear_translation_cache();
        }
        if opts.history {
            self.storage_lock().clear_history_since(effective_range);
        }
        if opts.closed_tabs {
            self.tab_state.closed_tabs.clear();
        }
        let download_cutoff = if opts.downloads {
            self.clear_downloads_for_browsing_data(effective_range)
        } else {
            None
        };
        if !(opts.cookies || opts.cache || effective_storage) {
            if opts.downloads {
                let _ = self
                    .proxy
                    .send_event(UserEvent::ClearBrowsingDataBroadcast {
                        source_window_id: self.window_id,
                        target_partition: None,
                        wipe: PendingPartitionWipe::default(),
                        cleared_downloads: true,
                        download_cutoff,
                    });
            }
            return IpcReply::Immediate(msg.id.clone(), true, json!(true));
        }

        let wipe = PendingPartitionWipe::granular(
            opts.cookies,
            opts.cache,
            effective_storage,
            effective_range,
        );
        let target_part = opts
            .partition
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let (seen_parts, live_tab_ids) =
            self.collect_live_tabs_for_clear_data(target_part.as_deref());
        self.queue_unmounted_wipes_for_clear_data(
            target_part.as_deref(),
            &seen_parts,
            live_tab_ids.is_empty(),
            &wipe,
        );
        let _ = self
            .proxy
            .send_event(UserEvent::ClearBrowsingDataBroadcast {
                source_window_id: self.window_id,
                target_partition: target_part,
                wipe: wipe.clone(),
                cleared_downloads: opts.downloads,
                download_cutoff,
            });
        if live_tab_ids.is_empty() {
            return IpcReply::Immediate(msg.id.clone(), true, json!(true));
        }
        let remaining = Arc::new(AtomicUsize::new(live_tab_ids.len()));
        for tid in live_tab_ids {
            if let Some(wv) = self.tab_state.tab_webviews.get(&tid) {
                webview2_hooks::clear_server_certificate_error_actions(wv);
                let rem = Arc::clone(&remaining);
                let prx = self.proxy.clone();
                let id = msg.id.clone();
                webview2_hooks::clear_webview2_browsing_data_granular_with_done(
                    wv,
                    wipe.cookies,
                    wipe.cache,
                    wipe.local_storage,
                    wipe.range_ms,
                    move |_ok| {
                        if rem.fetch_sub(1, Ordering::AcqRel) == 1 {
                            let _ = prx.send_event(UserEvent::ResolveIpc {
                                id,
                                ok: true,
                                payload: json!(true),
                            });
                        }
                    },
                );
            } else if remaining.fetch_sub(1, Ordering::AcqRel) == 1 {
                let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                    id: msg.id.clone(),
                    ok: true,
                    payload: json!(true),
                });
            }
        }
        IpcReply::Deferred
    }

    fn collect_live_tabs_for_clear_data(
        &self,
        target_part: Option<&str>,
    ) -> (HashSet<String>, Vec<String>) {
        let mut seen_parts = HashSet::new();
        let mut live_tab_ids = Vec::new();
        for tab in &self.tabs {
            if !self.tab_state.tab_webviews.contains_key(&tab.id) {
                continue;
            }
            let tab_part = if tab.is_private {
                "private:ephemeral".to_string()
            } else {
                self.workspace_partition(&tab.workspace_id)
            };
            if target_part.is_some_and(|p| p != tab_part) {
                continue;
            }
            if seen_parts.insert(tab_part.clone()) {
                let scope =
                    webview2_hooks::security_cert::cert_scope_for_tab(tab.is_private, &tab_part);
                webview2_hooks::security_cert::clear_temp_cert_bypasses_for_scope(&scope);
                live_tab_ids.push(tab.id.clone());
            }
        }
        (seen_parts, live_tab_ids)
    }

    /// Phase 1 of panic burn for a single window: clears local tabs/webviews/metadata,
    /// closes private WebView2 controllers, and clears live workspace WebViews without
    /// spawning on-disk partition deletion yet. Returns the set of partitions cleared live.
    pub fn panic_burn_window_phase1(
        &mut self,
        window: &Window,
        vault_status_json: &Value,
    ) -> HashSet<String> {
        self.exit_html_fullscreen_if_active(window);
        self.close_glance_webview();
        self.glance = None;
        self.emit("event:vault-status", vault_status_json.clone());
        crate::browser::cancel_all_pilot_runs();
        self.cancel_all_work_expeditions();
        self.stop_all_scheduled_tasks();
        self.reject_all_pending_checkpoints("Cancelled by Panic Burn");
        let cancelled_ai_ids = super::super::ipc_media_ai::cancel_active_ai_requests(
            &mut self.session.active_ai_requests,
            &mut self.session.pending_ai_jobs,
            None,
        );
        for ipc_id in cancelled_ai_ids {
            super::super::ipc_media_ai::clear_ai_attachments(&ipc_id);
        }
        let translate_tab_ids: Vec<String> = self.translate_jobs.keys().cloned().collect();
        for tid in translate_tab_ids {
            self.on_tab_closed_cancel_translate(&tid);
        }
        self.clear_in_memory_rag_on_pure();
        if let Ok(mut live_items) = self.runtime.live_folder_items.lock() {
            live_items.clear();
        }
        self.emit(
            "event:sync-status-updated",
            json!(aether_core::sync::SyncLocalState::default().to_status(false)),
        );
        self.clear_pending_password_prompt();
        self.vault_ui.password_form_tabs.clear();
        self.tab_state.tab_nav_history.clear();
        self.security.pending_allowed_local_files.clear();

        {
            let mut dls = self
                .runtime
                .shared_downloads
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            for dl in dls.iter() {
                if dl.state == "progressing" || dl.state == "paused" {
                    let _ = webview2_hooks::cancel_download(&dl.id);
                }
            }
            super::super::ipc_data::mark_downloads_deleted(dls.iter().map(|d| d.id.clone()));
            dls.clear();
        }
        self.session.private_download_ids.clear();
        self.tab_state.closed_tabs.clear();

        if self.tab_state.split_view.enabled
            || self.tab_state.split_view.left_tab_id.is_some()
            || self.tab_state.split_view.right_tab_id.is_some()
        {
            self.tab_state.split_view = SplitViewState::default();
            self.emit("event:split-view-updated", json!(self.tab_state.split_view));
        }

        let cleared_partitions =
            self.clear_or_queue_all_workspaces_inner(PendingPartitionWipe::full(), true);
        webview2_hooks::navigation_gate::clear_bounce_tracker();
        for wv in self.tab_state.tab_webviews.values() {
            webview2_hooks::clear_server_certificate_error_actions(wv);
        }

        let priv_ids: Vec<String> = self
            .tabs
            .iter()
            .filter(|t| t.is_private)
            .map(|t| t.id.clone())
            .collect();
        for pid in &priv_ids {
            self.remove_tab_webview(pid);
            if let Ok(mut sh) = self.shield.write() {
                sh.prune_tab(pid);
            }
        }
        self.tabs.retain(|t| !t.is_private);
        self.wipe_private_context_if_empty_with_mode(true);
        cleared_partitions
    }

    /// Queues `PendingPartitionWipe::full()` for every non-private workspace partition not in
    /// `all_cleared` and returns the subset of those partitions not mounted in any window's
    /// `workspace_contexts` (`all_mounted`).
    pub fn queue_panic_burn_for_unmounted(
        &mut self,
        all_cleared: &HashSet<String>,
        all_mounted: &HashSet<String>,
    ) -> Vec<String> {
        let non_private_ws_ids: Vec<String> = self
            .tab_state
            .workspaces
            .iter()
            .filter(|w| !w.is_private)
            .map(|w| w.id.clone())
            .collect();
        let mut unmounted = Vec::new();
        for ws_id in non_private_ws_ids {
            let part = self.workspace_partition(&ws_id);
            if !all_cleared.contains(&part) {
                queue_partition_wipe(
                    &mut self.security.pending_partition_wipes,
                    &part,
                    PendingPartitionWipe::full(),
                );
                self.runtime
                    .queue_partition_wipe(&part, PendingPartitionWipe::full());
                if !all_mounted.contains(&part)
                    && !self.runtime.is_partition_mounted_anywhere(&part)
                {
                    unmounted.push(part);
                }
            }
        }
        unmounted
    }

    pub fn on_clear_browsing_data_from_sibling(
        &mut self,
        target_partition: Option<&str>,
        wipe: &PendingPartitionWipe,
        cleared_downloads: bool,
        download_cutoff: Option<u64>,
    ) {
        if cleared_downloads {
            let mut dls = self
                .runtime
                .shared_downloads
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            dls.retain(|d| {
                d.state == "progressing"
                    || d.state == "paused"
                    || download_cutoff.is_some_and(|ts| d.completed_at.unwrap_or(d.started_at) < ts)
            });
            self.session
                .private_download_ids
                .retain(|pid| dls.iter().any(|d| &d.id == pid));
            drop(dls);
            self.emit_and_broadcast_downloads_updated();
        }

        if wipe.is_empty() {
            return;
        }

        let mut cleared_parts = HashSet::new();
        for tab in &self.tabs {
            let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) else {
                continue;
            };
            let tab_part = if tab.is_private {
                "private:ephemeral".to_string()
            } else {
                self.workspace_partition(&tab.workspace_id)
            };
            if let Some(only_part) = target_partition {
                if tab_part != only_part {
                    continue;
                }
            }
            if cleared_parts.insert(tab_part.clone()) {
                let scope =
                    webview2_hooks::security_cert::cert_scope_for_tab(tab.is_private, &tab_part);
                webview2_hooks::security_cert::clear_temp_cert_bypasses_for_scope(&scope);
                webview2_hooks::clear_server_certificate_error_actions(wv);
                webview2_hooks::clear_webview2_browsing_data_granular(
                    wv,
                    wipe.cookies,
                    wipe.cache,
                    wipe.local_storage,
                    wipe.range_ms,
                );
            }
        }

        if let Some(only_part) = target_partition {
            if !cleared_parts.contains(only_part)
                && self.security.mounted_partitions.contains(only_part)
            {
                self.runtime.queue_partition_wipe(only_part, wipe.clone());
            }
        } else {
            for mounted_part in &self.security.mounted_partitions {
                if !cleared_parts.contains(mounted_part) {
                    self.runtime
                        .queue_partition_wipe(mounted_part, wipe.clone());
                }
            }
        }
    }

    /// Returns all currently mounted workspace partition keys in this window.
    pub fn mounted_workspace_partitions(&self) -> HashSet<String> {
        self.security.mounted_partitions.clone()
    }

    /// Phase 2 of panic burn for a single window: guarantees a non-private workspace & active tab
    /// and syncs Chrome UI state after all windows' partitions have been cleared.
    pub fn panic_burn_window_phase2(&mut self, window: &Window) {
        let prev_ws = self.tab_state.active_workspace_id.clone();
        let default_non_private_ws = self
            .tab_state
            .workspaces
            .iter()
            .find(|w| !w.is_private)
            .map(|w| w.id.clone())
            .unwrap_or_else(|| "ws-default".into());
        let active_ws_is_private = self
            .tab_state
            .workspaces
            .iter()
            .find(|w| w.id == self.tab_state.active_workspace_id)
            .map(|w| w.is_private)
            .unwrap_or(false);

        if self.tabs.is_empty() {
            self.tab_state.active_workspace_id = default_non_private_ws;
            self.sync_scheduled_themes_if_changed();
            self.create_tab(
                None,
                Some(self.tab_state.active_workspace_id.clone()),
                None,
                true,
                false,
                Some(false),
                None,
                window,
            );
        } else {
            let active_missing = self
                .tab_state
                .active_tab_id
                .as_deref()
                .map(|id| !self.tabs.iter().any(|t| t.id == id))
                .unwrap_or(true);
            if active_missing || active_ws_is_private {
                if active_ws_is_private {
                    self.tab_state.active_workspace_id = default_non_private_ws;
                }
                if let Some(next) = self
                    .tabs
                    .iter()
                    .find(|t| t.workspace_id == self.tab_state.active_workspace_id)
                    .or_else(|| self.tabs.first())
                    .map(|t| t.id.clone())
                {
                    self.activate_tab(&next, window);
                }
            } else {
                self.layout_webviews(window);
                self.emit_tabs_now();
            }
        }

        if self.tab_state.active_workspace_id != prev_ws {
            self.sync_scheduled_themes_if_changed();
            self.emit_workspaces_updated();
        }
        self.emit_autofill_state_for_active_tab(false);
        self.emit_and_broadcast_downloads_updated();
    }
}
