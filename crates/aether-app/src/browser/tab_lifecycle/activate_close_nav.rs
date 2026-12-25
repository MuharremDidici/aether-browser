//! `BrowserEngine` tab activation, closing, batch close-to-right, and navigation.

use super::super::forgetful;
use super::super::tab_ops::{
    close_tabs_to_right_in_list, internal_page_default_title, prune_tab_activation_history,
    record_tab_activation_in_history, select_next_tab_on_close, stamp_outgoing_active_tab,
};
use super::super::{ipc_vault, BrowserEngine, MAX_CLOSED_TABS};
use crate::webview2_hooks;
use aether_core::models::{now_millis, ClosedTabEntry, INTERNAL_NEW_TAB_URL, INTERNAL_PROTOCOL};
use aether_core::omnibox::resolve_omnibox_input_with_custom;
use serde_json::{json, Value};
use tao::window::Window;

/// Builds the IPC payload for `event:space-routed` and `event:space-route-prompt`.
pub(super) fn build_space_route_event_payload(
    tab_id: &str,
    url: &str,
    rule_id: &str,
    source_workspace_id: &str,
    target_workspace_id: &str,
    target_workspace_name: &str,
) -> Value {
    json!({
        "tabId": tab_id,
        "url": url,
        "ruleId": rule_id,
        "sourceWorkspaceId": source_workspace_id,
        "targetWorkspaceId": target_workspace_id,
        "targetWorkspaceName": target_workspace_name,
    })
}

impl BrowserEngine {
    pub fn activate_tab(&mut self, tab_id: &str, window: &Window) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let prev_active = self.tab_state.active_tab_id.clone();
        if prev_active.as_deref() != Some(tab_id) {
            if let Some(ref prev_id) = prev_active {
                self.maybe_capture_outgoing_tab_thumbnail(prev_id);
                if self.tabs.iter().any(|t| t.id == *prev_id) {
                    record_tab_activation_in_history(
                        &mut self.tab_state.tab_activation_history,
                        prev_id,
                    );
                }
            }
            if self.html_fullscreen {
                self.exit_html_fullscreen_if_active(window);
            }
        }
        let now = now_millis();
        stamp_outgoing_active_tab(
            &mut self.tabs,
            self.tab_state.active_tab_id.as_deref(),
            tab_id,
            now,
        );
        self.tab_state.active_tab_id = Some(tab_id.to_string());
        record_tab_activation_in_history(&mut self.tab_state.tab_activation_history, tab_id);
        prune_tab_activation_history(&mut self.tab_state.tab_activation_history, &self.tabs);

        let ws_changed = self.tab_state.active_workspace_id != self.tabs[idx].workspace_id;
        if ws_changed {
            self.tab_state.active_workspace_id = self.tabs[idx].workspace_id.clone();
            self.sync_scheduled_themes_if_changed();
            self.emit(
                "event:workspaces-updated",
                json!({
                    "workspaces": self.tab_state.workspaces,
                    "activeWorkspaceId": self.tab_state.active_workspace_id,
                }),
            );
        }

        let was_hibernated = self.tabs[idx].is_hibernated;
        let was_suspended = self.tabs[idx].is_suspended;
        self.tabs[idx].is_hibernated = false;
        self.tabs[idx].is_suspended = false;
        self.tabs[idx].last_active_at = now;
        let url = self.tabs[idx].url.clone();

        if self.tab_state.pending_env_migration_tabs.remove(tab_id) {
            self.remove_tab_webview(tab_id);
        } else if was_suspended {
            if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
                webview2_hooks::resume_webview(wv);
            }
            self.tab_state.pending_suspend_tabs.remove(tab_id);
            self.clear_eco_qos_for_tab(tab_id);
        } else if self.telemetry.tab_pid_cache.has_eco_qos_pids() {
            // Protect foreground tabs sharing a renderer PID with a previously suspended tab.
            self.clear_eco_qos_for_tab(tab_id);
        }
        if (was_hibernated || !self.tab_state.tab_webviews.contains_key(tab_id))
            && !url.starts_with(INTERNAL_PROTOCOL)
        {
            self.ensure_tab_webview(tab_id, &url, window);
        }
        let mut split_changed = false;
        if self.tab_state.split_view.enabled {
            let pane_ids = self.split_pane_tab_ids();
            if let Some(pane_idx) = pane_ids.iter().position(|id| id == tab_id) {
                let next_pane_label = if pane_idx == 1 { "right" } else { "left" };
                if self.tab_state.split_view.active_pane_index != pane_idx
                    || self.tab_state.split_view.active_pane != next_pane_label
                {
                    self.tab_state.split_view.active_pane_index = pane_idx;
                    self.tab_state.split_view.active_pane = next_pane_label.into();
                    split_changed = true;
                }
                self.ensure_split_panes_ready(&pane_ids, window);
            }
            // Tabs outside the split panes keep split_view paired while rendering full-width.
        }
        self.layout_webviews(window);
        self.apply_eco_throttle_all();
        self.sync_window_title(window);
        self.sync_telemetry_active();
        self.emit_tabs_now();
        if split_changed {
            self.emit("event:split-view-updated", json!(self.tab_state.split_view));
        }
        self.emit_autofill_state_for_active_tab(false);
        self.persist_session();
        if !url.starts_with(INTERNAL_PROTOCOL) {
            self.focus_active_tab();
        } else {
            self.focus_chrome_ui();
        }
    }

    pub(in crate::browser) fn teardown_tab_resources(&mut self, tab_id: &str) {
        webview2_hooks::cancel_pending_permissions_for_tab(tab_id);
        self.on_tab_closed_cancel_translate(tab_id);
        super::super::ipc_tabs::clear_selection_cancel_flag(tab_id);
        if let Ok(mut sh) = self.shield.lock() {
            sh.prune_tab(tab_id);
        }
        crate::webview2_hooks::navigation_gate::prune_bounce_tab(tab_id);
        self.tab_state.tab_nav_history.remove(tab_id);
        self.security.pending_allowed_local_files.remove(tab_id);
        self.vault_ui.password_form_tabs.remove(tab_id);
        self.security.tab_certificates.remove(tab_id);
        self.tab_state.tab_media_states.remove(tab_id);
        let stale_ai_jobs: Vec<(String, std::sync::Arc<std::sync::atomic::AtomicBool>)> = self
            .session
            .pending_ai_jobs
            .iter()
            .filter(|(_, job)| job.tab_id == tab_id)
            .map(|(k, job)| (k.clone(), std::sync::Arc::clone(&job.cancel_flag)))
            .collect();
        for (req_id, cancel_flag) in stale_ai_jobs {
            cancel_flag.store(true, std::sync::atomic::Ordering::Release);
            if let Some(job) = self.session.pending_ai_jobs.remove(&req_id) {
                super::super::ipc_media_ai::clear_ai_attachments(&job.ipc_id);
                let _ = self.proxy.send_event(crate::events::UserEvent::ResolveIpc {
                    id: job.ipc_id,
                    ok: false,
                    payload: json!("Tab closed before AI request completed"),
                });
            }
        }
        if self
            .vault_ui
            .pending_password_prompt
            .as_ref()
            .is_some_and(|p| p.tab_id == tab_id)
        {
            self.clear_pending_password_prompt();
        }
        crate::assets::remove_tab_thumbnail(tab_id);
        self.remove_tab_webview(tab_id);
    }

    pub fn close_tab(&mut self, tab_id: &str, window: &Window) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        if self.tab_state.active_tab_id.as_deref() == Some(tab_id) {
            self.exit_html_fullscreen_if_active(window);
        }
        let closing_tab = self.tabs[idx].clone();
        let forgetful = {
            let s = self.storage_lock();
            forgetful::is_url_forgetful(
                &closing_tab.url,
                &s.settings_ref().shield.forgetful_domains,
            )
        };
        if !closing_tab.is_private && !closing_tab.url.starts_with(INTERNAL_PROTOCOL) && !forgetful
        {
            self.tab_state.closed_tabs.insert(
                0,
                ClosedTabEntry {
                    url: closing_tab.url.clone(),
                    title: closing_tab.title.clone(),
                    favicon: closing_tab.favicon.clone(),
                    workspace_id: closing_tab.workspace_id.clone(),
                    group_id: closing_tab.group_id.clone(),
                    is_pinned: closing_tab.is_pinned,
                    closed_at: now_millis(),
                },
            );
            self.tab_state.closed_tabs.truncate(MAX_CLOSED_TABS);
        }
        self.maybe_burn_origin_on_leave_with_closing(
            tab_id,
            &closing_tab.url,
            INTERNAL_NEW_TAB_URL,
            true,
        );
        self.teardown_tab_resources(tab_id);
        self.tabs.remove(idx);
        prune_tab_activation_history(&mut self.tab_state.tab_activation_history, &self.tabs);

        if self.tab_state.split_view.enabled {
            self.handle_removed_tabs_in_split(&[tab_id]);
        }

        let was_active = self.tab_state.active_tab_id.as_deref() == Some(tab_id);
        if was_active {
            if let Some(next_id) = select_next_tab_on_close(
                &self.tabs,
                idx,
                &closing_tab,
                &self.tab_state.tab_activation_history,
            ) {
                self.activate_tab(&next_id, window);
            } else {
                self.tab_state.active_tab_id = None;
                self.create_tab(
                    None,
                    Some(closing_tab.workspace_id),
                    None,
                    true,
                    false,
                    Some(closing_tab.is_private),
                    None,
                    window,
                );
            }
        }
        self.wipe_private_context_if_empty();
        if !was_active {
            self.layout_webviews(window);
            self.apply_eco_throttle_all();
            self.sync_window_title(window);
            self.sync_telemetry_active();
            self.emit_tabs_now();
            self.persist_session();
        }
    }

    pub fn close_tabs_to_right(&mut self, anchor_tab_id: &str, window: &Window) -> usize {
        let Some(anchor_idx) = self.tabs.iter().position(|t| t.id == anchor_tab_id) else {
            return 0;
        };
        let anchor_ws = self.tabs[anchor_idx].workspace_id.clone();
        let closing_ids: Vec<String> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(i, t)| *i > anchor_idx && t.workspace_id == anchor_ws && !t.is_pinned)
            .map(|(_, t)| t.id.clone())
            .collect();
        if closing_ids.is_empty() {
            return 0;
        }
        // Burn forgetful origins BEFORE removing tabs so cross-tab overlap checks remain accurate.
        self.burn_forgetful_origins_for_closing_tabs(&closing_ids);

        let removed = close_tabs_to_right_in_list(&mut self.tabs, anchor_tab_id);
        let count = removed.len();
        if count == 0 {
            return 0;
        }
        prune_tab_activation_history(&mut self.tab_state.tab_activation_history, &self.tabs);
        let active_removed = self
            .tab_state
            .active_tab_id
            .as_deref()
            .map(|aid| removed.iter().any(|t| t.id == aid))
            .unwrap_or(false);
        if active_removed {
            self.exit_html_fullscreen_if_active(window);
        }
        if self.tab_state.split_view.enabled {
            let removed_ids: Vec<&str> = removed.iter().map(|t| t.id.as_str()).collect();
            self.handle_removed_tabs_in_split(&removed_ids);
        }
        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();
        for tab in removed {
            if !tab.is_private
                && !tab.url.starts_with(INTERNAL_PROTOCOL)
                && !forgetful::is_url_forgetful(&tab.url, &forgetful_domains)
            {
                self.tab_state.closed_tabs.insert(
                    0,
                    ClosedTabEntry {
                        url: tab.url.clone(),
                        title: tab.title.clone(),
                        favicon: tab.favicon.clone(),
                        workspace_id: tab.workspace_id.clone(),
                        group_id: tab.group_id.clone(),
                        is_pinned: tab.is_pinned,
                        closed_at: now_millis(),
                    },
                );
            }
            self.teardown_tab_resources(&tab.id);
        }
        self.tab_state.closed_tabs.truncate(MAX_CLOSED_TABS);
        if active_removed {
            self.activate_tab(anchor_tab_id, window);
        } else {
            self.layout_webviews(window);
            self.emit_tabs_now();
            self.persist_session();
        }
        self.wipe_private_context_if_empty();
        count
    }

    pub fn navigate(&mut self, tab_id: &str, raw_input: &str, window: &Window) {
        let trimmed = raw_input.trim();
        let (default_engine, custom_engines) = {
            let s = self.storage_lock();
            let cfg = s.settings_ref();
            (
                cfg.default_search_engine_id.clone(),
                cfg.custom_search_engines.clone(),
            )
        };
        let raw_target = if aether_shield::is_safe_local_file_url(trimmed)
            || aether_shield::is_valid_view_source_url(trimmed)
        {
            trimmed.to_string()
        } else {
            resolve_omnibox_input_with_custom(trimmed, &default_engine, &custom_engines)
        };
        let Some(target) = self.sanitize_and_validate_url(raw_target) else {
            return;
        };
        let Some(old_url) = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.url.clone())
        else {
            return;
        };
        if self.html_fullscreen && self.tab_state.active_tab_id.as_deref() == Some(tab_id) {
            self.exit_html_fullscreen_if_active(window);
        }
        self.maybe_burn_origin_on_leave(tab_id, &old_url, &target);
        self.security.tab_certificates.remove(tab_id);
        self.tab_state.tab_media_states.remove(tab_id);
        let zoom_override = ipc_vault::extract_origin_strict(&target)
            .and_then(|o| self.runtime.get_origin_zoom(&o));
        let route_event = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id && !t.is_private)
            .filter(|_| {
                !target.starts_with(INTERNAL_PROTOCOL)
                    && self
                        .tab_state
                        .workspaces
                        .iter()
                        .any(|w| !w.routing_rules.is_empty())
            })
            .and_then(|t| {
                let decision = self.evaluate_space_route_for_url(&target, &t.workspace_id, None);
                match decision {
                    aether_core::space_router::SpaceRouteDecision::Route {
                        rule_id,
                        target_workspace_id,
                        behavior,
                        ..
                    } => self
                        .tab_state
                        .workspaces
                        .iter()
                        .find(|w| w.id == target_workspace_id && !w.locked_by_biometric)
                        .map(|w| {
                            (
                                rule_id,
                                t.workspace_id.clone(),
                                target_workspace_id,
                                w.name.clone(),
                                behavior,
                            )
                        }),
                    _ => None,
                }
            });
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return;
        };
        if tab.url != target {
            tab.scroll_y = None;
        }
        let was_suspended = tab.is_suspended;
        let now_ts = now_millis();
        tab.url = target.clone();
        tab.is_hibernated = false;
        tab.is_suspended = false;
        tab.last_active_at = now_ts;
        tab.last_touched_at = now_ts;
        if let Some((ref _rule_id, ref _source_ws, ref target_ws, ref _target_name, behavior)) =
            route_event
        {
            if matches!(
                behavior,
                aether_core::models::SpaceRouteBehavior::SwitchAndOpen
                    | aether_core::models::SpaceRouteBehavior::OpenInBackground
            ) && tab.workspace_id != *target_ws
            {
                let old_target = target_ws.clone();
                let _ = tab;
                let _ = self.move_tab_to_workspace_container(tab_id, &old_target, window);
                let Some(moved_tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
                    return;
                };
                if moved_tab.url != target {
                    moved_tab.scroll_y = None;
                }
                moved_tab.url = target.clone();
                moved_tab.is_hibernated = false;
                moved_tab.is_suspended = false;
                moved_tab.last_active_at = now_ts;
                moved_tab.last_touched_at = now_ts;
                if let Some(z) = zoom_override {
                    moved_tab.zoom_factor = z;
                }
                if matches!(
                    behavior,
                    aether_core::models::SpaceRouteBehavior::SwitchAndOpen
                ) {
                    self.tab_state.active_workspace_id = old_target.clone();
                    self.sync_scheduled_themes_if_changed();
                }
                if !target.starts_with(INTERNAL_PROTOCOL)
                    && self.tab_state.active_workspace_id == old_target
                {
                    self.ensure_tab_webview(tab_id, &target, window);
                }
                if let Some((rule_id, source_ws, tws, target_name, beh)) = route_event {
                    let payload = build_space_route_event_payload(
                        tab_id,
                        &target,
                        &rule_id,
                        &source_ws,
                        &tws,
                        &target_name,
                    );
                    match beh {
                        aether_core::models::SpaceRouteBehavior::SwitchAndOpen => {
                            self.tab_state.active_tab_id = Some(tab_id.to_string());
                            self.emit_workspaces_updated();
                            self.emit("event:space-routed", payload);
                        }
                        aether_core::models::SpaceRouteBehavior::OpenInBackground => {
                            self.emit("event:space-routed", payload);
                        }
                        aether_core::models::SpaceRouteBehavior::Ask => {
                            self.emit("event:space-route-prompt", payload);
                        }
                    }
                }
                self.layout_webviews(window);
                self.sync_window_title(window);
                self.sync_telemetry_active();
                self.emit_tabs_now();
                self.emit_autofill_state_for_active_tab(false);
                self.persist_session();
                if self.tab_state.active_tab_id.as_deref() == Some(tab_id)
                    && !target.starts_with(INTERNAL_PROTOCOL)
                {
                    self.focus_active_tab();
                }
                return;
            }
        }
        if let Some(z) = zoom_override {
            tab.zoom_factor = z;
        }
        if target.starts_with(INTERNAL_PROTOCOL) {
            tab.is_loading = false;
            tab.title = internal_page_default_title(&target).into();
            let is_private = tab.is_private;
            let ws_id = tab.workspace_id.clone();
            let title_snap = tab.title.clone();
            let (can_back, can_fwd) = if !is_private && !target.starts_with("aether://error") {
                let stack = self
                    .tab_state
                    .tab_nav_history
                    .entry(tab_id.to_string())
                    .or_default();
                stack.record_navigation(
                    tab_id,
                    target.clone(),
                    title_snap,
                    Some(ws_id),
                    now_millis(),
                );
                (stack.can_go_back(), stack.can_go_forward())
            } else if let Some(stack) = self.tab_state.tab_nav_history.get(tab_id) {
                (stack.can_go_back(), stack.can_go_forward())
            } else {
                (false, false)
            };
            tab.can_go_back = can_back;
            tab.can_go_forward = can_fwd;
            tab.thumbnail_url = None;
            crate::assets::remove_tab_thumbnail(tab_id);
            self.remove_tab_webview(tab_id);
        } else {
            if aether_shield::is_safe_local_file_url(&target) {
                self.security
                    .pending_allowed_local_files
                    .insert(tab_id.to_string(), target.clone());
                webview2_hooks::set_allowed_local_file_for_tab(tab_id, Some(target.clone()));
            } else {
                self.security.pending_allowed_local_files.remove(tab_id);
                webview2_hooks::set_allowed_local_file_for_tab(tab_id, None);
            }
            tab.is_loading = true;
            if self.tab_state.tab_webviews.contains_key(tab_id) {
                if was_suspended {
                    if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
                        webview2_hooks::resume_webview(wv);
                    }
                    self.tab_state.pending_suspend_tabs.remove(tab_id);
                    self.clear_eco_qos_for_tab(tab_id);
                }
                if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
                    if let Some(z) = zoom_override {
                        webview2_hooks::set_zoom_factor(wv, z);
                    }
                    let _ = wv.load_url(&target);
                }
            } else {
                self.ensure_tab_webview(tab_id, &target, window);
            }
        }
        if let Some((rule_id, source_ws, target_ws, target_name, behavior)) = route_event {
            let payload = build_space_route_event_payload(
                tab_id,
                &target,
                &rule_id,
                &source_ws,
                &target_ws,
                &target_name,
            );
            match behavior {
                aether_core::models::SpaceRouteBehavior::SwitchAndOpen => {
                    self.tab_state.active_workspace_id = target_ws;
                    self.emit_workspaces_updated();
                    self.emit("event:space-routed", payload);
                }
                aether_core::models::SpaceRouteBehavior::OpenInBackground => {
                    self.emit("event:space-routed", payload);
                }
                aether_core::models::SpaceRouteBehavior::Ask => {
                    self.emit("event:space-route-prompt", payload);
                }
            }
        }
        self.layout_webviews(window);
        self.sync_window_title(window);
        self.sync_telemetry_active();
        self.emit_tabs_now();
        self.emit_autofill_state_for_active_tab(false);
        self.persist_session();
        if self.tab_state.active_tab_id.as_deref() == Some(tab_id)
            && !target.starts_with(INTERNAL_PROTOCOL)
        {
            self.focus_active_tab();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::build_space_route_event_payload;

    #[test]
    fn space_route_event_payload_includes_source_and_target_metadata() {
        let payload = build_space_route_event_payload(
            "tab-7",
            "https://linear.app/issues",
            "rule-work",
            "ws-default",
            "ws-work",
            "Work",
        );
        assert_eq!(payload["tabId"], "tab-7");
        assert_eq!(payload["url"], "https://linear.app/issues");
        assert_eq!(payload["ruleId"], "rule-work");
        assert_eq!(payload["sourceWorkspaceId"], "ws-default");
        assert_eq!(payload["targetWorkspaceId"], "ws-work");
        assert_eq!(payload["targetWorkspaceName"], "Work");
    }
}
