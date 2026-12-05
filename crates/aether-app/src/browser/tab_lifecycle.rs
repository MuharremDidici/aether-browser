use super::ipc_tab_groups::assign_tab_island_on_create;
use super::{
    partition_profile_dir, remove_dir_with_retry, WebViewVisualState, consume_partition_wipe,
};
use crate::events::UserEvent;
use crate::limiter;
use crate::webview2_hooks;
use aether_core::hibernation::{select_tabs_for_ram_limit, select_tabs_to_suspend};
use aether_core::layout::compute_single_bounds;
use aether_core::models::{
    now_millis, CertificateSummary, ClosedTabEntry, EcoMode, ResourceLimiterConfig, Tab,
    INTERNAL_NEW_TAB_URL, INTERNAL_PROTOCOL,
};
use aether_core::omnibox::resolve_omnibox_input_with_custom;
use serde_json::json;
use tao::window::Window;
use uuid::Uuid;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{Rect, WebContext, WebViewBuilder};

use super::BrowserEngine;

/// Updates `last_active_at` on the outgoing active tab before switching to `incoming_tab_id`.
pub fn stamp_outgoing_active_tab(
    tabs: &mut [Tab],
    outgoing_tab_id: Option<&str>,
    incoming_tab_id: &str,
    now: u64,
) {
    if let Some(prev_id) = outgoing_tab_id {
        if prev_id != incoming_tab_id {
            if let Some(prev_tab) = tabs.iter_mut().find(|t| t.id == prev_id) {
                prev_tab.last_active_at = now;
            }
        }
    }
}

/// Selects the next tab ID to activate after removing a tab at `removed_idx` within `target_ws`.
/// Prefers the next tab to the right in `target_ws`, falling back to the closest tab to the left
/// in `target_ws`, and never selects a tab from a different workspace.
pub fn select_next_tab_in_workspace(
    remaining_tabs: &[Tab],
    removed_idx: usize,
    target_ws: &str,
) -> Option<String> {
    let clamped = removed_idx.min(remaining_tabs.len());
    remaining_tabs[clamped..]
        .iter()
        .find(|t| t.workspace_id == target_ws)
        .or_else(|| {
            remaining_tabs[..clamped]
                .iter()
                .rev()
                .find(|t| t.workspace_id == target_ws)
        })
        .map(|t| t.id.clone())
}

/// Computes the insertion index for a new tab so pinned tabs stay grouped at the start of their
/// workspace, and link/duplicate tabs open right next to their `parent_tab_id` (and any prior
/// consecutive children opened from that parent).
pub fn compute_tab_insert_index(
    tabs: &[Tab],
    workspace_id: &str,
    is_pinned: bool,
    parent_tab_id: Option<&str>,
) -> usize {
    if is_pinned {
        let mut last_ws_pinned = None;
        let mut first_ws_tab = None;
        for (idx, t) in tabs.iter().enumerate() {
            if t.workspace_id == workspace_id {
                if first_ws_tab.is_none() {
                    first_ws_tab = Some(idx);
                }
                if t.is_pinned {
                    last_ws_pinned = Some(idx);
                }
            }
        }
        return last_ws_pinned
            .map(|i| i + 1)
            .or(first_ws_tab)
            .unwrap_or(tabs.len());
    }

    if let Some(pid) = parent_tab_id {
        if let Some(parent_idx) = tabs
            .iter()
            .position(|t| t.id == pid && t.workspace_id == workspace_id)
        {
            let mut idx = if tabs[parent_idx].is_pinned {
                let mut i = parent_idx + 1;
                while i < tabs.len() && tabs[i].workspace_id == workspace_id && tabs[i].is_pinned {
                    i += 1;
                }
                i
            } else {
                parent_idx + 1
            };
            while idx < tabs.len()
                && tabs[idx].workspace_id == workspace_id
                && !tabs[idx].is_pinned
                && tabs[idx].parent_tab_id.as_deref() == Some(pid)
            {
                idx += 1;
            }
            return idx;
        }
    }

    tabs.len()
}

/// Removes all non-pinned tabs to the right of `anchor_tab_id` within the same workspace.
pub fn close_tabs_to_right_in_list(tabs: &mut Vec<Tab>, anchor_tab_id: &str) -> Vec<Tab> {
    let Some(anchor_idx) = tabs.iter().position(|t| t.id == anchor_tab_id) else {
        return Vec::new();
    };
    let anchor_ws = tabs[anchor_idx].workspace_id.clone();
    let mut removed = Vec::new();
    let mut i = anchor_idx + 1;
    while i < tabs.len() {
        if tabs[i].workspace_id == anchor_ws && !tabs[i].is_pinned {
            removed.push(tabs.remove(i));
        } else {
            i += 1;
        }
    }
    removed
}

impl BrowserEngine {
    pub fn restore_or_create_initial_tab(&mut self, window: &Window) {
        let settings = self.storage.settings();
        if settings.restore_session_on_startup {
            if let Some(saved) = self.storage.session() {
                if !saved.tabs.is_empty() {
                    if !saved.workspaces.is_empty() {
                        self.workspaces = saved.workspaces;
                    }
                    self.tab_groups = saved.tab_groups;
                    if self
                        .workspaces
                        .iter()
                        .any(|w| w.id == saved.active_workspace_id)
                    {
                        self.active_workspace_id = saved.active_workspace_id;
                    }
                    self.sync_scheduled_themes_if_changed();
                    let forgetful_domains = &self.storage.settings_ref().shield.forgetful_domains;
                    for closed in saved.closed_tabs {
                        if !closed.is_private
                            && !closed.url.starts_with(INTERNAL_PROTOCOL)
                            && !super::forgetful::is_url_forgetful(&closed.url, forgetful_domains)
                        {
                            self.closed_tabs.push(ClosedTabEntry {
                                url: closed.url,
                                title: closed.title,
                                favicon: closed.favicon,
                                workspace_id: closed.workspace_id,
                                group_id: closed.group_id,
                                is_pinned: closed.is_pinned,
                                closed_at: closed.last_active_at,
                            });
                        }
                    }
                    self.closed_tabs.truncate(30);

                    let split_left = saved.split_view.left_tab_id.clone();
                    let split_right = saved.split_view.right_tab_id.clone();

                    for st in saved.tabs {
                        let is_private = self
                            .workspaces
                            .iter()
                            .find(|w| w.id == st.workspace_id)
                            .map(|w| w.is_private)
                            .unwrap_or(false);
                        if is_private
                            || super::forgetful::is_url_forgetful(&st.url, forgetful_domains)
                        {
                            continue;
                        }
                        let is_active = saved.active_tab_id.as_deref() == Some(st.id.as_str());
                        let in_split = saved.split_view.enabled
                            && (split_left.as_deref() == Some(st.id.as_str())
                                || split_right.as_deref() == Some(st.id.as_str()));
                        let hibernated =
                            !is_active && !in_split && !st.url.starts_with(INTERNAL_PROTOCOL);
                        self.tabs.push(Tab {
                            id: st.id,
                            url: st.url,
                            title: st.title,
                            favicon: st.favicon,
                            is_loading: false,
                            can_go_back: false,
                            can_go_forward: false,
                            is_pinned: st.is_pinned,
                            is_muted: st.is_muted,
                            is_audible: false,
                            is_hibernated: hibernated,
                            group_id: st.group_id,
                            workspace_id: st.workspace_id,
                            memory_kb: 0,
                            cpu_percent: 0.0,
                            last_active_at: now_millis(),
                            is_private: false,
                            zoom_factor: st.zoom_factor,
                            scroll_y: st.scroll_y,
                            blocked_count: Some(0),
                            parent_tab_id: None,
                            island_id: None,
                            is_suspended: false,
                            media_paused: false,
                        });
                    }

                    if saved.split_view.enabled {
                        let has_l = split_left
                            .as_deref()
                            .map(|id| self.tabs.iter().any(|t| t.id == id))
                            .unwrap_or(false);
                        let has_r = split_right
                            .as_deref()
                            .map(|id| self.tabs.iter().any(|t| t.id == id))
                            .unwrap_or(false);
                        if has_l && has_r {
                            self.split_view = saved.split_view;
                            if let Some(lid) = self.split_view.left_tab_id.clone() {
                                if let Some(u) =
                                    self.tabs.iter().find(|t| t.id == lid).map(|t| t.url.clone())
                                {
                                    self.ensure_tab_webview(&lid, &u, window);
                                }
                            }
                            if let Some(rid) = self.split_view.right_tab_id.clone() {
                                if let Some(u) =
                                    self.tabs.iter().find(|t| t.id == rid).map(|t| t.url.clone())
                                {
                                    self.ensure_tab_webview(&rid, &u, window);
                                }
                            }
                        }
                    }

                    if let Some(active_id) = saved
                        .active_tab_id
                        .filter(|id| self.tabs.iter().any(|t| &t.id == id))
                        .or_else(|| self.tabs.first().map(|t| t.id.clone()))
                    {
                        self.activate_tab(&active_id, window);
                        return;
                    }
                }
            }
        }

        self.create_tab(
            Some(settings.homepage_url),
            None,
            None,
            true,
            false,
            None,
            None,
            window,
        );
    }

    pub fn open_startup_urls(&mut self, window: &Window, urls: &[String]) {
        for raw in urls {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            self.create_tab(
                Some(trimmed.to_string()),
                None,
                None,
                true,
                false,
                None,
                None,
                window,
            );
        }
    }

    pub fn init_detached_window_tab(
        &mut self,
        window: &Window,
        payload: Option<super::DetachedWindowPayload>,
    ) {
        let p = payload.unwrap_or_default();
        let ws_id = p
            .workspace_id
            .filter(|id| self.workspaces.iter().any(|w| w.id == *id))
            .unwrap_or_else(|| self.active_workspace_id.clone());
        let url = p.url.filter(|u| !u.trim().is_empty());

        let created = self.create_tab(
            url,
            Some(ws_id),
            None,
            true,
            false,
            p.is_private,
            None,
            window,
        );

        let mut changed = false;
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == created.id) {
            if let Some(title) = p.title.filter(|s| !s.trim().is_empty()) {
                if tab.url != INTERNAL_NEW_TAB_URL {
                    tab.title = title;
                    changed = true;
                }
            }
            if let Some(muted) = p.is_muted {
                tab.is_muted = muted;
                if muted {
                    if let Some(wv) = self.tab_webviews.get(&created.id) {
                        webview2_hooks::set_webview_muted(wv, true);
                    }
                }
                changed = true;
            }
            if let Some(zoom) = p.zoom_factor {
                let clamped = zoom.clamp(0.25, 3.0);
                if (clamped - tab.zoom_factor).abs() > 0.01 {
                    tab.zoom_factor = clamped;
                    if let Some(wv) = self.tab_webviews.get(&created.id) {
                        webview2_hooks::set_zoom_factor(wv, clamped);
                    }
                    changed = true;
                }
            }
            if let Some(scroll_y) = p.scroll_y {
                tab.scroll_y = Some(scroll_y);
            }
        }
        if changed {
            self.sync_window_title(window);
            self.emit_tabs_now();
        }
    }

    pub fn detach_tab_to_window(
        &mut self,
        tab_id: &str,
        screen_pos: Option<(i32, i32)>,
        window: &Window,
    ) -> Result<bool, String> {
        if self.tabs.len() <= 1 {
            return Ok(false);
        }
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() else {
            return Ok(false);
        };
        let pos = screen_pos.or_else(super::get_cursor_screen_pos);
        let payload = super::DetachedWindowPayload {
            url: Some(tab.url),
            title: Some(tab.title),
            workspace_id: Some(tab.workspace_id),
            is_private: Some(tab.is_private),
            is_muted: Some(tab.is_muted),
            zoom_factor: Some(tab.zoom_factor),
            scroll_y: tab.scroll_y,
            screen_x: pos.map(|(x, _)| x),
            screen_y: pos.map(|(_, y)| y),
            width: None,
            height: None,
        };
        self.spawn_new_browser_window(&payload, window)?;
        self.remove_detached_tab(tab_id, window);
        Ok(true)
    }

    fn remove_detached_tab(&mut self, tab_id: &str, window: &Window) {
        if self.active_tab_id.as_deref() == Some(tab_id) {
            self.exit_html_fullscreen_if_active(window);
        }
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        webview2_hooks::cancel_pending_permissions_for_tab(tab_id);
        let removed = self.tabs.remove(idx);
        self.password_form_tabs.remove(tab_id);
        self.remove_tab_webview(tab_id);
        if let Ok(mut guard) = self.shield.lock() {
            guard.prune_tab(tab_id);
        }
        if removed.is_private {
            self.wipe_private_context_if_empty();
        }
        if self.split_view.enabled
            && (self.split_view.left_tab_id.as_deref() == Some(tab_id)
                || self.split_view.right_tab_id.as_deref() == Some(tab_id))
        {
            self.split_view.enabled = false;
            self.split_view.left_tab_id = None;
            self.split_view.right_tab_id = None;
            self.emit("event:split-view-updated", json!(self.split_view));
        }

        if self.active_tab_id.as_deref() == Some(tab_id) {
            let target_ws = removed.workspace_id;
            if let Some(next) = select_next_tab_in_workspace(&self.tabs, idx, &target_ws) {
                self.activate_tab(&next, window);
                return;
            } else {
                self.create_tab(
                    None,
                    Some(target_ws),
                    None,
                    true,
                    false,
                    None,
                    None,
                    window,
                );
                return;
            }
        }

        self.layout_webviews(window);
        self.sync_telemetry_active();
        self.emit_tabs_now();
        self.persist_session();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_tab(
        &mut self,
        url: Option<String>,
        workspace_id: Option<String>,
        group_id: Option<String>,
        activate: bool,
        is_pinned: bool,
        is_private: Option<bool>,
        parent_tab_id: Option<String>,
        window: &Window,
    ) -> Tab {
        let (
            default_search_engine_id,
            custom_search_engines,
            auto_tab_islands,
            default_zoom_factor,
        ) = {
            let s = self.storage.settings_ref();
            (
                s.default_search_engine_id.clone(),
                s.custom_search_engines.clone(),
                s.auto_tab_islands,
                s.default_zoom_factor,
            )
        };
        let ws_id = workspace_id.unwrap_or_else(|| self.active_workspace_id.clone());
        let private = is_private.unwrap_or_else(|| {
            self.workspaces
                .iter()
                .find(|w| w.id == ws_id)
                .map(|w| w.is_private)
                .unwrap_or(false)
        });
        let raw_resolved = url
            .map(|u| {
                if u.starts_with("view-source:") {
                    u
                } else {
                    resolve_omnibox_input_with_custom(
                        &u,
                        &default_search_engine_id,
                        &custom_search_engines,
                    )
                }
            })
            .unwrap_or_else(|| INTERNAL_NEW_TAB_URL.to_string());

        let resolved_url = self
            .sanitize_and_validate_url(raw_resolved)
            .unwrap_or_else(|| INTERNAL_NEW_TAB_URL.to_string());

        let island_id =
            assign_tab_island_on_create(&mut self.tabs, auto_tab_islands, parent_tab_id.as_deref());

        let tab = Tab {
            id: Uuid::new_v4().to_string(),
            url: resolved_url.clone(),
            title: if resolved_url == INTERNAL_NEW_TAB_URL {
                "New Tab".into()
            } else {
                resolved_url.clone()
            },
            favicon: String::new(),
            is_loading: false,
            can_go_back: false,
            can_go_forward: false,
            is_pinned,
            is_muted: false,
            is_audible: false,
            is_hibernated: false,
            group_id,
            workspace_id: ws_id.clone(),
            memory_kb: 0,
            cpu_percent: 0.0,
            last_active_at: now_millis(),
            is_private: private,
            zoom_factor: default_zoom_factor,
            scroll_y: None,
            blocked_count: Some(0),
            parent_tab_id,
            island_id,
            is_suspended: false,
            media_paused: false,
        };

        let id = tab.id.clone();
        let now = now_millis();
        let insert_idx = compute_tab_insert_index(
            &self.tabs,
            &ws_id,
            is_pinned,
            tab.parent_tab_id.as_deref(),
        );
        self.tabs.insert(insert_idx, tab.clone());
        if !resolved_url.starts_with(INTERNAL_PROTOCOL) {
            self.ensure_tab_webview(&id, &resolved_url, window);
        }
        if activate {
            stamp_outgoing_active_tab(
                &mut self.tabs,
                self.active_tab_id.as_deref(),
                &id,
                now,
            );
            self.exit_html_fullscreen_if_active(window);
            self.active_tab_id = Some(id.clone());
            self.active_workspace_id = ws_id;
            self.sync_scheduled_themes_if_changed();
        }
        self.layout_webviews(window);
        if !activate && !resolved_url.starts_with(INTERNAL_PROTOCOL) {
            self.apply_eco_throttle_for_tab(&id);
        }
        self.sync_window_title(window);
        self.sync_telemetry_active();
        self.emit_tabs_now();
        self.emit_autofill_state_for_active_tab(false);
        self.persist_session();

        if activate && resolved_url == INTERNAL_NEW_TAB_URL {
            self.focus_chrome_ui();
            self.emit("event:shortcut-triggered", json!("nav.focusOmnibox"));
        }
        tab
    }

    pub fn open_new_tab_from_link(
        &mut self,
        url: String,
        source_tab_id: &str,
        activate: bool,
        window: &Window,
    ) {
        let (ws_id, grp_id, is_priv) = self
            .tabs
            .iter()
            .find(|t| t.id == source_tab_id)
            .map(|t| {
                (
                    Some(t.workspace_id.clone()),
                    t.group_id.clone(),
                    Some(t.is_private),
                )
            })
            .unwrap_or((None, None, None));
        self.create_tab(
            Some(url),
            ws_id,
            grp_id,
            activate,
            false,
            is_priv,
            Some(source_tab_id.to_string()),
            window,
        );
    }

    pub fn activate_tab(&mut self, tab_id: &str, window: &Window) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let prev_active_id = self.active_tab_id.clone();
        let now = now_millis();
        stamp_outgoing_active_tab(
            &mut self.tabs,
            self.active_tab_id.as_deref(),
            tab_id,
            now,
        );
        if self.active_tab_id.as_deref() != Some(tab_id) {
            self.exit_html_fullscreen_if_active(window);
        }
        self.active_tab_id = Some(tab_id.to_string());
        self.active_workspace_id = self.tabs[idx].workspace_id.clone();
        self.tabs[idx].last_active_at = now;
        self.sync_scheduled_themes_if_changed();

        let url = self.tabs[idx].url.clone();
        if self.tabs[idx].is_hibernated {
            self.tabs[idx].is_hibernated = false;
        }
        if !url.starts_with(INTERNAL_PROTOCOL) {
            self.ensure_tab_webview(tab_id, &url, window);
        }
        self.layout_webviews(window);
        if let Some(ref prev_id) = prev_active_id {
            if prev_id != tab_id {
                self.apply_eco_throttle_for_tab(prev_id);
            }
        }
        self.apply_eco_throttle_for_tab(tab_id);
        self.sync_window_title(window);
        self.sync_telemetry_active();
        self.emit_tabs_now();
        self.emit_autofill_state_for_active_tab(false);
        self.persist_session();
        if !self.overlay_visible && !url.starts_with(INTERNAL_PROTOCOL) {
            self.focus_active_tab();
        }
    }

    pub fn close_tab(&mut self, tab_id: &str, window: &Window) {
        if self.active_tab_id.as_deref() == Some(tab_id) {
            self.exit_html_fullscreen_if_active(window);
        }
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        self.burn_forgetful_origins_for_closing_tabs(&[tab_id.to_string()]);
        webview2_hooks::cancel_pending_permissions_for_tab(tab_id);
        let removed = self.tabs.remove(idx);
        self.password_form_tabs.remove(tab_id);
        self.remove_tab_webview(tab_id);
        if let Ok(mut guard) = self.shield.lock() {
            guard.prune_tab(tab_id);
        }

        if removed.is_private {
            self.wipe_private_context_if_empty();
        } else if !removed.url.starts_with(INTERNAL_PROTOCOL)
            && !super::forgetful::is_url_forgetful(
                &removed.url,
                &self.storage.settings_ref().shield.forgetful_domains,
            )
        {
            self.closed_tabs.insert(
                0,
                ClosedTabEntry {
                    url: removed.url,
                    title: removed.title,
                    favicon: removed.favicon,
                    workspace_id: removed.workspace_id.clone(),
                    group_id: removed.group_id,
                    is_pinned: removed.is_pinned,
                    closed_at: now_millis(),
                },
            );
            self.closed_tabs.truncate(30);
        }

        if self.split_view.enabled
            && (self.split_view.left_tab_id.as_deref() == Some(tab_id)
                || self.split_view.right_tab_id.as_deref() == Some(tab_id))
        {
            self.split_view.enabled = false;
            self.split_view.left_tab_id = None;
            self.split_view.right_tab_id = None;
            self.emit("event:split-view-updated", json!(self.split_view));
        }

        if self.active_tab_id.as_deref() == Some(tab_id) {
            let target_ws = removed.workspace_id.clone();
            if let Some(next) = select_next_tab_in_workspace(&self.tabs, idx, &target_ws) {
                self.activate_tab(&next, window);
                return;
            } else if self.is_secondary_window && self.tabs.is_empty() {
                let _ = self.proxy.send_event(UserEvent::RequestExit);
                return;
            } else {
                self.create_tab(
                    None,
                    Some(target_ws),
                    None,
                    true,
                    false,
                    None,
                    None,
                    window,
                );
                return;
            }
        }

        self.layout_webviews(window);
        self.sync_telemetry_active();
        self.emit_tabs_now();
        self.persist_session();
    }

    pub fn on_tab_certificate_updated(
        &mut self,
        tab_id: String,
        url: String,
        certificate: CertificateSummary,
    ) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id) else {
            return;
        };
        if !url.is_empty() && !tab.url.is_empty() && !tab.url.starts_with(INTERNAL_PROTOCOL) {
            if let (Some(tab_orig), Some(cert_orig)) = (
                super::extract_origin_strict(&tab.url),
                super::extract_origin_strict(&url),
            ) {
                if tab_orig != cert_orig {
                    return;
                }
            }
        }
        self.tab_certificates.insert(tab_id, certificate);
    }

    pub fn on_tab_navigation_error(
        &mut self,
        tab_id: String,
        url: String,
        kind: String,
        code: String,
        window: &Window,
    ) {
        let error_url = webview2_hooks::build_aether_error_url(&url, &kind, &code);
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.url = error_url;
            tab.is_loading = false;
            self.layout_webviews(window);
            self.sync_window_title(window);
            self.sync_telemetry_active();
            self.emit_tabs_now();
        }
    }

    pub fn close_tabs_to_right(&mut self, anchor_tab_id: &str, window: &Window) -> usize {
        if let Some(anchor_idx) = self.tabs.iter().position(|t| t.id == anchor_tab_id) {
            let anchor_ws = &self.tabs[anchor_idx].workspace_id;
            let closing_ids: Vec<String> = self.tabs[anchor_idx + 1..]
                .iter()
                .filter(|t| t.workspace_id == *anchor_ws && !t.is_pinned)
                .map(|t| t.id.clone())
                .collect();
            if !closing_ids.is_empty() {
                self.burn_forgetful_origins_for_closing_tabs(&closing_ids);
            }
        }
        let removed = close_tabs_to_right_in_list(&mut self.tabs, anchor_tab_id);
        if removed.is_empty() {
            return 0;
        }
        let closed_count = removed.len();
        let mut closed_active = false;
        let mut closed_private = false;
        let mut split_broken = false;
        let now = now_millis();

        if let Ok(mut guard) = self.shield.lock() {
            for tab in &removed {
                guard.prune_tab(&tab.id);
            }
        }

        let forgetful_domains = self.storage.settings_ref().shield.forgetful_domains.clone();
        for tab in removed {
            webview2_hooks::cancel_pending_permissions_for_tab(&tab.id);
            if self.active_tab_id.as_deref() == Some(tab.id.as_str()) {
                closed_active = true;
            }
            if self.split_view.enabled
                && (self.split_view.left_tab_id.as_deref() == Some(tab.id.as_str())
                    || self.split_view.right_tab_id.as_deref() == Some(tab.id.as_str()))
            {
                split_broken = true;
            }
            self.password_form_tabs.remove(&tab.id);
            self.remove_tab_webview(&tab.id);
            if tab.is_private {
                closed_private = true;
            } else if !tab.url.starts_with(INTERNAL_PROTOCOL)
                && !super::forgetful::is_url_forgetful(&tab.url, &forgetful_domains)
            {
                self.closed_tabs.insert(
                    0,
                    ClosedTabEntry {
                        url: tab.url,
                        title: tab.title,
                        favicon: tab.favicon,
                        workspace_id: tab.workspace_id,
                        group_id: tab.group_id,
                        is_pinned: tab.is_pinned,
                        closed_at: now,
                    },
                );
            }
        }
        self.closed_tabs.truncate(30);

        if closed_private {
            self.wipe_private_context_if_empty();
        }
        if split_broken {
            self.split_view.enabled = false;
            self.split_view.left_tab_id = None;
            self.split_view.right_tab_id = None;
            self.emit("event:split-view-updated", json!(self.split_view));
        }
        if closed_active {
            self.activate_tab(anchor_tab_id, window);
        } else {
            self.layout_webviews(window);
            self.emit_tabs_now();
            self.persist_session();
        }
        closed_count
    }

    pub fn navigate(&mut self, tab_id: &str, raw_input: &str, window: &Window) {
        let raw_target = if raw_input.starts_with("view-source:") {
            raw_input.to_string()
        } else {
            let settings = self.storage.settings_ref();
            resolve_omnibox_input_with_custom(
                raw_input,
                &settings.default_search_engine_id,
                &settings.custom_search_engines,
            )
        };
        let Some(target) = self.sanitize_and_validate_url(raw_target) else {
            return;
        };
        let Some(old_url) = self.tabs.iter().find(|t| t.id == tab_id).map(|t| t.url.clone())
        else {
            return;
        };
        self.maybe_burn_origin_on_leave(tab_id, &old_url, &target);
        self.tab_certificates.remove(tab_id);
        self.tab_media_states.remove(tab_id);
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return;
        };
        if tab.url != target {
            tab.scroll_y = None;
        }
        tab.url = target.clone();
        tab.is_hibernated = false;
        tab.is_suspended = false;
        tab.last_active_at = now_millis();

        if target.starts_with(INTERNAL_PROTOCOL) {
            tab.title = "New Tab".into();
            tab.is_loading = false;
            self.remove_tab_webview(tab_id);
        } else if let Some(wv) = self.tab_webviews.get(tab_id) {
            let _ = wv.load_url(&target);
        } else {
            self.ensure_tab_webview(tab_id, &target, window);
        }

        self.layout_webviews(window);
        self.sync_window_title(window);
        self.sync_telemetry_active();
        self.emit_tabs_now();
        self.emit_autofill_state_for_active_tab(false);
        self.persist_session();

        if !target.starts_with(INTERNAL_PROTOCOL) && self.active_tab_id.as_deref() == Some(tab_id) {
            self.focus_active_tab();
        }
    }

    pub fn hibernate_tab(&mut self, tab_id: &str, window: &Window) -> bool {
        if self.active_tab_id.as_deref() == Some(tab_id) {
            return false;
        }
        if self.split_view.enabled
            && (self.split_view.left_tab_id.as_deref() == Some(tab_id)
                || self.split_view.right_tab_id.as_deref() == Some(tab_id))
        {
            return false;
        }
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return false;
        };
        if tab.is_hibernated || tab.url.starts_with(INTERNAL_PROTOCOL) {
            return false;
        }

        tab.is_hibernated = true;
        tab.is_suspended = false;
        tab.is_loading = false;
        tab.is_audible = false;
        tab.memory_kb = 0;
        tab.cpu_percent = 0.0;
        self.remove_tab_webview(tab_id);
        self.layout_webviews(window);
        self.emit_tabs_now();
        true
    }

    pub fn kill_tab_process(&mut self, tab_id: &str, window: &Window) -> bool {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return false;
        };
        if tab.url.starts_with(INTERNAL_PROTOCOL) {
            return false;
        }
        tab.is_hibernated = true;
        tab.is_suspended = false;
        tab.is_loading = false;
        tab.is_audible = false;
        tab.media_paused = false;
        tab.memory_kb = 0;
        tab.cpu_percent = 0.0;
        self.remove_tab_webview(tab_id);
        let _ = limiter::trim_process_memory(&self.tracked_pids);
        self.layout_webviews(window);
        self.emit_tabs_now();
        true
    }

    pub fn wake_tab(&mut self, tab_id: &str, window: &Window) -> bool {
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return false;
        };
        self.tabs[idx].is_hibernated = false;
        self.tabs[idx].is_suspended = false;
        self.tabs[idx].last_active_at = now_millis();
        let url = self.tabs[idx].url.clone();
        if !url.starts_with(INTERNAL_PROTOCOL) {
            self.ensure_tab_webview(tab_id, &url, window);
        }
        self.layout_webviews(window);
        self.emit_tabs_now();
        true
    }

    pub(super) fn remove_tab_webview(&mut self, tab_id: &str) {
        self.pending_suspend_tabs.remove(tab_id);
        self.password_form_tabs.remove(tab_id);
        self.tab_certificates.remove(tab_id);
        self.tab_media_states.remove(tab_id);
        if self
            .pending_password_prompt
            .as_ref()
            .map(|p| p.tab_id.as_str())
            == Some(tab_id)
        {
            self.clear_pending_password_prompt();
        }
        let cancelled_ai: Vec<String> = self
            .pending_ai_jobs
            .iter()
            .filter(|(_, job)| job.tab_id == tab_id)
            .map(|(k, _)| k.clone())
            .collect();
        for token in cancelled_ai {
            if let Some(job) = self.pending_ai_jobs.remove(&token) {
                let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                    id: job.ipc_id,
                    ok: true,
                    payload: json!({
                        "ok": false,
                        "message": "",
                        "error": "Tab closed or hibernated",
                    }),
                });
            }
        }
        self.tab_visual_state.remove(tab_id);
        let removed_wv = self.tab_webviews.remove(tab_id);
        if let Some(wv) = removed_wv {
            let env_key = webview2_hooks::get_webview_env_key(&wv);
            webview2_hooks::cleanup_tab_hooks(tab_id);
            drop(wv);
            if let Some(key) = env_key {
                let still_used = self
                    .tab_webviews
                    .values()
                    .any(|other| webview2_hooks::get_webview_env_key(other) == Some(key));
                if !still_used {
                    webview2_hooks::evict_extended_cache_for_env(key);
                }
            }
        }
    }

    pub(super) fn refresh_all_tab_shields(&self) {
        if let Ok(guard) = self.shield.lock() {
            let block_3p = guard.config().enabled && guard.config().block_third_party_cookies;
            let cosmetic_js = guard.cosmetic_script("*");
            for (tid, wv) in &self.tab_webviews {
                if self
                    .tabs
                    .iter()
                    .find(|t| &t.id == tid)
                    .map(|t| t.is_hibernated || t.is_suspended)
                    .unwrap_or(false)
                {
                    continue;
                }
                webview2_hooks::update_tracking_prevention(wv, block_3p);
                webview2_hooks::refresh_tab_shield_script_with_js(wv, tid, &cosmetic_js);
            }
        }
    }

    pub(super) fn apply_network_limiter_all(&self, cfg: &ResourceLimiterConfig) {
        for (tid, wv) in &self.tab_webviews {
            if self
                .tabs
                .iter()
                .find(|t| &t.id == tid)
                .map(|t| t.is_hibernated || t.is_suspended)
                .unwrap_or(false)
            {
                continue;
            }
            let _ = webview2_hooks::apply_network_throttle_cdp(
                wv,
                cfg.network_limit_enabled,
                cfg.network_download_kbps,
                cfg.network_upload_kbps,
            );
        }
    }

    pub(super) fn apply_memory_target_all(&mut self) {
        let low_bg = self.hibernation.policy().memory_usage_target_low;
        let visible = self.visible_tab_ids();
        for (tid, wv) in &self.tab_webviews {
            let is_vis = visible.contains(tid);
            let is_audible = self
                .tabs
                .iter()
                .find(|t| &t.id == tid)
                .map(|t| t.is_audible)
                .unwrap_or(false);
            let want_low = low_bg && !is_vis && !is_audible;
            let _ = webview2_hooks::set_memory_usage_target_low(wv, want_low);
            let entry = self
                .tab_visual_state
                .entry(tid.clone())
                .or_insert(WebViewVisualState {
                    visible: is_vis,
                    low_memory: want_low,
                });
            entry.low_memory = want_low;
        }
    }

    pub(super) fn apply_eco_throttle_for_tab(&self, tab_id: &str) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id) else {
            return;
        };
        if tab.is_hibernated || tab.is_suspended || tab.url.starts_with(INTERNAL_PROTOCOL) {
            return;
        }
        let Some(wv) = self.tab_webviews.get(tab_id) else {
            return;
        };
        let policy = self.hibernation.policy();
        let is_visible = self.visible_tab_ids().iter().any(|id| id == tab_id);
        if is_visible || tab.is_audible {
            webview2_hooks::apply_background_eco_throttle(
                wv,
                false,
                false,
                policy.background_frame_rate,
            );
            return;
        }
        let policy_throttles_bg = policy.mode != EcoMode::Performance
            || policy.suspend_audioless_background_media
            || (policy.background_frame_rate > 0 && policy.background_frame_rate < 60);
        if policy_throttles_bg {
            webview2_hooks::apply_background_eco_throttle(
                wv,
                true,
                policy.suspend_audioless_background_media,
                policy.background_frame_rate,
            );
        } else {
            webview2_hooks::apply_background_eco_throttle(wv, false, false, 60);
        }
    }

    pub(super) fn apply_eco_throttle_all(&self) {
        let tab_ids: Vec<String> = self.tab_webviews.keys().cloned().collect();
        for tid in tab_ids {
            self.apply_eco_throttle_for_tab(&tid);
        }
    }

    pub(super) fn enforce_ram_limit(
        &mut self,
        current_ram_mb: u64,
        limit_mb: u64,
        hard_limit: bool,
        window: &Window,
    ) {
        let _ = limiter::trim_process_memory(&self.tracked_pids);
        let visible = self.visible_tab_ids();
        let active_refs: Vec<&str> = visible.iter().map(String::as_str).collect();
        let victims =
            select_tabs_for_ram_limit(&self.tabs, &active_refs, current_ram_mb, limit_mb);
        for id in victims {
            if hard_limit {
                self.hibernate_tab(&id, window);
            } else if !self.pending_suspend_tabs.contains(&id) {
                let already_suspended = self
                    .tabs
                    .iter()
                    .find(|t| t.id == id)
                    .map(|t| t.is_suspended)
                    .unwrap_or(true);
                if !already_suspended {
                    if let Some(wv) = self.tab_webviews.get(&id) {
                        if webview2_hooks::set_memory_usage_target_low(wv, true) {
                            let entry = self
                                .tab_visual_state
                                .entry(id.clone())
                                .or_insert(WebViewVisualState {
                                    visible: false,
                                    low_memory: true,
                                });
                            entry.low_memory = true;
                        }
                        self.pending_suspend_tabs.insert(id.clone());
                        webview2_hooks::suspend_webview(wv, id, self.proxy.clone());
                    }
                }
            }
        }
    }

    pub fn on_tab_suspend_completed(&mut self, tab_id: String, succeeded: bool) {
        self.pending_suspend_tabs.remove(&tab_id);
        let is_visible = self.visible_tab_ids().iter().any(|id| id == &tab_id);
        if is_visible {
            if succeeded {
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    webview2_hooks::resume_webview(wv);
                }
            }
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                if tab.is_suspended {
                    tab.is_suspended = false;
                    self.emit_tabs_throttled();
                }
            }
            return;
        }
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            if !tab.is_hibernated
                && !tab.url.starts_with(INTERNAL_PROTOCOL)
                && tab.is_suspended != succeeded
            {
                tab.is_suspended = succeeded;
                self.emit_tabs_throttled();
            }
        }
    }

    /// Smart delayed `TrySuspend()` sweep respecting audio, pinned, active/split, and `try_suspend_delay_secs`.
    pub fn sweep_delayed_suspends(&mut self) {
        let policy = self.hibernation.policy();
        let visible = self.visible_tab_ids();
        let active_refs: Vec<&str> = visible.iter().map(String::as_str).collect();
        let to_suspend = select_tabs_to_suspend(&self.tabs, now_millis(), &active_refs, &policy);
        if to_suspend.is_empty() {
            return;
        }
        for id in to_suspend {
            if self.pending_suspend_tabs.contains(&id) {
                continue;
            }
            if let Some(wv) = self.tab_webviews.get(&id) {
                if policy.memory_usage_target_low
                    && webview2_hooks::set_memory_usage_target_low(wv, true)
                {
                    let entry = self
                        .tab_visual_state
                        .entry(id.clone())
                        .or_insert(WebViewVisualState {
                            visible: false,
                            low_memory: true,
                        });
                    entry.low_memory = true;
                }
                self.pending_suspend_tabs.insert(id.clone());
                webview2_hooks::suspend_webview(wv, id, self.proxy.clone());
            }
        }
    }

    pub fn sweep_idle_tabs(&mut self, window: &Window) {
        self.sweep_delayed_suspends();
        self.check_vault_auto_lock();

        let to_hibernate = self.hibernation.find_tabs_to_hibernate(
            &self.tabs,
            self.active_tab_id.as_deref(),
            &self.split_view,
            now_millis(),
        );
        for id in to_hibernate {
            self.hibernate_tab(&id, window);
        }

        if self.hibernation.policy().memory_trim_enabled {
            let _ = limiter::trim_process_memory(&self.tracked_pids);
        }
    }

    pub fn cleanup_private_profile(&mut self) {
        let all_ids: Vec<String> = self.tab_webviews.keys().cloned().collect();
        for id in all_ids {
            self.remove_tab_webview(&id);
        }
        self.private_web_context = None;
        if let Some(dir) = self.private_profile_dir.take() {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    pub(super) fn wipe_private_context_if_empty(&mut self) {
        if self.tabs.iter().any(|t| t.is_private) {
            return;
        }
        self.private_web_context = None;
        if let Some(dir) = self.private_profile_dir.take() {
            remove_dir_with_retry(dir);
        }
    }

    // --- Native Child WebView2 Lifecycle ---
    pub(super) fn ensure_tab_webview(&mut self, tab_id: &str, url: &str, window: &Window) {
        if url.starts_with(INTERNAL_PROTOCOL) || self.tab_webviews.contains_key(tab_id) {
            return;
        }

        let size = window.inner_size().to_logical::<i32>(window.scale_factor());
        let rect = compute_single_bounds(size.width, size.height, self.insets);
        let tab_id_title = tab_id.to_string();
        let tab_id_nav = tab_id.to_string();
        let tab_id_load = tab_id.to_string();
        let proxy_title = self.proxy.clone();
        let proxy_nav = self.proxy.clone();
        let proxy_load = self.proxy.clone();

        let (is_private, ws_id, initial_scroll_y) = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| (t.is_private, t.workspace_id.clone(), t.scroll_y))
            .unwrap_or((false, self.active_workspace_id.clone(), None));

        let partition = self.workspace_partition(&ws_id);
        let data_dir = self.storage.data_dir().to_path_buf();

        let web_ctx: &mut WebContext = if is_private {
            let profile_dir_slot = &mut self.private_profile_dir;
            self.private_web_context.get_or_insert_with(|| {
                let dir = std::env::temp_dir()
                    .join(format!("AetherBrowserPrivate-{}", Uuid::new_v4()));
                let _ = std::fs::create_dir_all(&dir);
                *profile_dir_slot = Some(dir.clone());
                WebContext::new(Some(dir))
            })
        } else {
            self.workspace_contexts
                .entry(partition.clone())
                .or_insert_with(|| {
                    let dir = partition_profile_dir(&data_dir, &partition);
                    let _ = std::fs::create_dir_all(&dir);
                    WebContext::new(Some(dir))
                })
        };

        let shield_nav_gate = self.shield.clone();
        let builder = WebViewBuilder::with_web_context(web_ctx)
            .with_url(url)
            .with_bounds(Rect {
                position: LogicalPosition::new(rect.x, rect.y).into(),
                size: LogicalSize::new(rect.width.max(1), rect.height.max(1)).into(),
            })
            .with_document_title_changed_handler(move |title| {
                let _ = proxy_title.send_event(UserEvent::TabTitleChanged {
                    tab_id: tab_id_title.clone(),
                    title,
                });
            })
            .with_navigation_handler(move |next_url| {
                let allowed = shield_nav_gate
                    .lock()
                    .map(|s| s.is_url_allowed(&next_url))
                    .unwrap_or(true);
                if !allowed {
                    return false;
                }
                let _ = proxy_nav.send_event(UserEvent::TabNavigated {
                    tab_id: tab_id_nav.clone(),
                    url: next_url,
                });
                true
            })
            .with_on_page_load_handler(move |event, _url| {
                let loading = matches!(event, wry::PageLoadEvent::Started);
                let _ = proxy_load.send_event(UserEvent::TabLoadingChanged {
                    tab_id: tab_id_load.clone(),
                    loading,
                });
            });

        if let Ok(wv) = builder.build_as_child(window) {
            if !is_private {
                if let Some(wipe) =
                    consume_partition_wipe(&mut self.pending_partition_wipes, &partition)
                {
                    if wipe.full_burn {
                        webview2_hooks::clear_webview2_browsing_data(&wv);
                    } else {
                        webview2_hooks::clear_webview2_browsing_data_granular(
                            &wv,
                            wipe.cookies,
                            wipe.cache,
                            wipe.local_storage,
                            wipe.range_ms,
                        );
                    }
                }
            }
            webview2_hooks::attach_tab_hooks(
                &wv,
                tab_id.to_string(),
                is_private,
                initial_scroll_y,
                self.shield.clone(),
                self.boost_css_map.clone(),
                self.download_settings.clone(),
                self.block_heavy_media.clone(),
                self.proxy.clone(),
            );
            webview2_hooks::attach_permission_handler(
                &wv,
                self.permissions_map.clone(),
                is_private,
            );
            let theme = self.effective_theme_for_workspace(&ws_id);
            let (ua_preset, net_enabled, net_dl, net_ul) = {
                let s = self.storage.settings_ref();
                (
                    s.user_agent_preset.clone(),
                    s.resource_limiter.network_limit_enabled,
                    s.resource_limiter.network_download_kbps,
                    s.resource_limiter.network_upload_kbps,
                )
            };
            webview2_hooks::set_preferred_color_scheme(&wv, &theme);
            if ua_preset != "default" {
                webview2_hooks::apply_user_agent_preset(&wv, &ua_preset);
            }
            if net_enabled {
                let _ = webview2_hooks::apply_network_throttle_cdp(
                    &wv,
                    true,
                    net_dl,
                    net_ul,
                );
            }
            if let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id) {
                if tab.is_muted {
                    webview2_hooks::set_webview_muted(&wv, true);
                }
                if (tab.zoom_factor - 1.0).abs() > 0.01 {
                    webview2_hooks::set_zoom_factor(&wv, tab.zoom_factor);
                }
            }
            self.tab_webviews.insert(tab_id.to_string(), wv);
        }
    }

    pub(super) fn sanitize_and_validate_url(&self, candidate: String) -> Option<String> {
        if candidate.starts_with(INTERNAL_PROTOCOL) || candidate.starts_with("view-source:") {
            return Some(candidate);
        }
        if let Ok(mut sh) = self.shield.lock() {
            if !sh.is_url_allowed(&candidate) {
                return None;
            }
            let (clean, stripped) = sh.sanitize_url_with_count(&candidate);
            if stripped > 0 {
                let _ = self.proxy.send_event(UserEvent::ShieldStatsChanged);
            }
            Some(clean)
        } else {
            Some(candidate)
        }
    }
}
