//! Tab lifecycle: creation, activation, close, and navigation.

use super::ipc_tab_groups::assign_tab_island_on_create;
#[cfg(test)]
pub(super) use super::tab_ops::prepare_adopted_live_tab;
pub(super) use super::tab_ops::select_next_tab_in_workspace;
use super::tab_ops::{
    close_tabs_to_right_in_list, compute_tab_insert_index, internal_page_default_title,
    prune_tab_activation_history, record_tab_activation_in_history, select_next_tab_on_close,
    stamp_outgoing_active_tab,
};
use super::{ipc_vault, BrowserEngine};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::{
    now_millis, ClosedTabEntry, Tab, INTERNAL_NEW_TAB_URL, INTERNAL_PROTOCOL,
};
use aether_core::omnibox::resolve_omnibox_input_with_custom;
use serde_json::json;
use std::time::{Duration, Instant};
use tao::window::Window;
use uuid::Uuid;

const THUMB_CAPTURE_GLOBAL_DEBOUNCE: Duration = Duration::from_millis(350);
const THUMB_CAPTURE_TAB_DEBOUNCE: Duration = Duration::from_millis(1200);

pub(crate) fn format_tab_thumbnail_url(tab_id: &str, seq: u64) -> String {
    format!("aether-chrome://localhost/thumb/{tab_id}?v={seq}")
}

pub(crate) fn should_capture_tab_thumbnail_on_deactivate(
    is_private: bool,
    is_hibernated: bool,
    is_suspended: bool,
    url: &str,
    last_global: Option<Instant>,
    last_tab: Option<Instant>,
    now: Instant,
) -> bool {
    if is_private
        || is_hibernated
        || is_suspended
        || url.is_empty()
        || url == "about:blank"
        || url.starts_with(INTERNAL_PROTOCOL)
    {
        return false;
    }
    if last_global.is_some_and(|t| now.saturating_duration_since(t) < THUMB_CAPTURE_GLOBAL_DEBOUNCE)
    {
        return false;
    }
    if last_tab.is_some_and(|t| now.saturating_duration_since(t) < THUMB_CAPTURE_TAB_DEBOUNCE) {
        return false;
    }
    true
}

/// Determines whether a newly created tab must be private.
/// Tabs inside a private workspace are ALWAYS private regardless of explicit flag or active tab.
pub(crate) fn resolve_new_tab_private(
    explicit: Option<bool>,
    target_ws_is_private: bool,
    active_tab_in_same_ws_is_private: bool,
) -> bool {
    if target_ws_is_private {
        true
    } else {
        explicit.unwrap_or(active_tab_in_same_ws_is_private)
    }
}

pub(crate) fn resolve_new_tab_private_with_tor(
    explicit: Option<bool>,
    target_ws_is_private: bool,
    active_tab_in_same_ws_is_private: bool,
    tor_ephemeral_private_active: bool,
) -> bool {
    if tor_ephemeral_private_active {
        true
    } else {
        resolve_new_tab_private(
            explicit,
            target_ws_is_private,
            active_tab_in_same_ws_is_private,
        )
    }
}

impl BrowserEngine {
    #[allow(clippy::too_many_arguments)]
    pub fn create_tab(
        &mut self,
        url: Option<String>,
        workspace_id: Option<String>,
        group_id: Option<String>,
        activate: bool,
        is_pinned: bool,
        is_private: Option<bool>,
        opener_tab_id: Option<String>,
        window: &Window,
    ) -> Tab {
        let (default_engine, custom_engines, auto_tab_islands) = {
            let storage = self.storage_lock();
            let s = storage.settings_ref();
            (
                s.default_search_engine_id.clone(),
                s.custom_search_engines.clone(),
                s.auto_tab_islands,
            )
        };
        let raw_url = match url {
            Some(ref u) if !u.trim().is_empty() => {
                let t = u.trim();
                if aether_shield::is_safe_local_file_url(t)
                    || aether_shield::is_valid_view_source_url(t)
                {
                    t.to_string()
                } else {
                    resolve_omnibox_input_with_custom(t, &default_engine, &custom_engines)
                }
            }
            _ => INTERNAL_NEW_TAB_URL.to_string(),
        };
        let clean_url = self
            .sanitize_and_validate_url(raw_url)
            .unwrap_or_else(|| INTERNAL_NEW_TAB_URL.to_string());

        let ws = workspace_id
            .filter(|w| {
                self.tab_state
                    .workspaces
                    .iter()
                    .any(|existing| &existing.id == w)
            })
            .unwrap_or_else(|| self.tab_state.active_workspace_id.clone());

        let target_ws_is_private = self
            .tab_state
            .workspaces
            .iter()
            .find(|existing| existing.id == ws)
            .map(|existing| existing.is_private)
            .unwrap_or(false);
        let active_same_ws_private = self
            .tab_state
            .active_tab_id
            .as_deref()
            .and_then(|aid| self.tabs.iter().find(|t| t.id == aid))
            .filter(|t| t.workspace_id == ws)
            .map(|t| t.is_private)
            .unwrap_or(false);
        let priv_mode = resolve_new_tab_private_with_tor(
            is_private,
            target_ws_is_private,
            active_same_ws_private,
            self.is_tor_ephemeral_private_active(),
        );
        let island_id =
            assign_tab_island_on_create(&mut self.tabs, auto_tab_islands, opener_tab_id.as_deref());

        let id = Uuid::new_v4().to_string();
        if aether_shield::is_safe_local_file_url(&clean_url) {
            self.security
                .pending_allowed_local_files
                .insert(id.clone(), clean_url.clone());
            webview2_hooks::set_allowed_local_file_for_tab(&id, Some(clean_url.clone()));
        } else {
            webview2_hooks::set_allowed_local_file_for_tab(&id, None);
        }
        let is_internal = clean_url.starts_with(INTERNAL_PROTOCOL);
        let initial_title = if is_internal {
            internal_page_default_title(&clean_url).to_string()
        } else {
            clean_url.clone()
        };
        let zoom_factor = ipc_vault::extract_origin_strict(&clean_url)
            .and_then(|o| self.runtime.get_origin_zoom(&o))
            .unwrap_or(1.0);

        let tab = Tab {
            id: id.clone(),
            title: initial_title,
            url: clean_url.clone(),
            favicon: String::new(),
            workspace_id: ws.clone(),
            group_id,
            is_pinned,
            is_hibernated: false,
            is_suspended: false,
            is_audible: false,
            is_muted: false,
            is_loading: !is_internal,
            is_private: priv_mode,
            is_pip: false,
            can_go_back: false,
            can_go_forward: false,
            zoom_factor,
            scroll_y: None,
            last_active_at: now_millis(),
            memory_kb: 0,
            cpu_percent: 0.0,
            media_paused: false,
            parent_tab_id: opener_tab_id.clone(),
            blocked_count: None,
            island_id,
            thumbnail_url: None,
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: now_millis(),
        };

        let insert_idx =
            compute_tab_insert_index(&self.tabs, &ws, is_pinned, opener_tab_id.as_deref());
        let outgoing_id = if activate {
            self.tab_state.active_tab_id.clone()
        } else {
            None
        };
        if activate {
            if self.html_fullscreen {
                self.exit_html_fullscreen_if_active(window);
            }
            if let Some(ref prev_id) = outgoing_id {
                self.maybe_capture_outgoing_tab_thumbnail(prev_id);
                if self.tabs.iter().any(|t| t.id == *prev_id) {
                    record_tab_activation_in_history(
                        &mut self.tab_state.tab_activation_history,
                        prev_id,
                    );
                }
            }
            stamp_outgoing_active_tab(
                &mut self.tabs,
                self.tab_state.active_tab_id.as_deref(),
                &id,
                now_millis(),
            );
            self.tab_state.active_tab_id = Some(id.clone());
            self.tab_state.active_workspace_id = ws;
            self.sync_scheduled_themes_if_changed();
            record_tab_activation_in_history(&mut self.tab_state.tab_activation_history, &id);
        }
        self.tabs.insert(insert_idx, tab.clone());
        if activate {
            prune_tab_activation_history(&mut self.tab_state.tab_activation_history, &self.tabs);
        }
        if !is_internal {
            self.ensure_tab_webview(&id, &clean_url, window);
        }
        self.layout_webviews(window);
        self.apply_eco_throttle_all();
        self.sync_window_title(window);
        self.sync_telemetry_active();
        self.emit_tabs_now();
        self.emit_autofill_state_for_active_tab(false);
        self.persist_session();
        if activate && !is_internal {
            self.focus_active_tab();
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
        let Some(clean) = self.sanitize_and_validate_url(url) else {
            return;
        };
        let (ws, priv_mode) = self
            .tabs
            .iter()
            .find(|t| t.id == source_tab_id)
            .map(|t| (Some(t.workspace_id.clone()), Some(t.is_private)))
            .unwrap_or((None, None));
        self.create_tab(
            Some(clean),
            ws,
            None,
            activate,
            false,
            priv_mode,
            Some(source_tab_id.to_string()),
            window,
        );
    }

    /// Opens an interactive user-initiated OAuth popup as a managed, fully hooked Aether tab
    /// sharing the opener's `WebContext` so `SetNewWindow` preserves `window.opener`.
    pub fn open_oauth_popup_tab(
        &mut self,
        request_id: &str,
        source_tab_id: &str,
        url: &str,
        window: &Window,
    ) {
        let Some(clean_url) = self.sanitize_and_validate_url(url.to_string()) else {
            #[cfg(target_os = "windows")]
            webview2_hooks::complete_oauth_popup(request_id, None);
            #[cfg(not(target_os = "windows"))]
            webview2_hooks::complete_oauth_popup(request_id, None);
            return;
        };
        let Some((ws, is_private)) = self
            .tabs
            .iter()
            .find(|t| t.id == source_tab_id)
            .map(|t| (t.workspace_id.clone(), t.is_private))
        else {
            webview2_hooks::complete_oauth_popup(request_id, None);
            return;
        };
        if clean_url.starts_with(INTERNAL_PROTOCOL) {
            webview2_hooks::complete_oauth_popup(request_id, None);
            return;
        }

        let auto_tab_islands = self.storage_lock().settings_ref().auto_tab_islands;
        let island_id =
            assign_tab_island_on_create(&mut self.tabs, auto_tab_islands, Some(source_tab_id));
        let id = Uuid::new_v4().to_string();
        webview2_hooks::set_allowed_local_file_for_tab(&id, None);
        let zoom_factor = ipc_vault::extract_origin_strict(&clean_url)
            .and_then(|o| self.runtime.get_origin_zoom(&o))
            .unwrap_or(1.0);
        let tab = Tab {
            id: id.clone(),
            title: clean_url.clone(),
            url: clean_url.clone(),
            favicon: String::new(),
            workspace_id: ws.clone(),
            group_id: None,
            is_pinned: false,
            is_hibernated: false,
            is_suspended: false,
            is_audible: false,
            is_muted: false,
            is_loading: true,
            is_private,
            is_pip: false,
            can_go_back: false,
            can_go_forward: false,
            zoom_factor,
            scroll_y: None,
            last_active_at: now_millis(),
            memory_kb: 0,
            cpu_percent: 0.0,
            media_paused: false,
            parent_tab_id: Some(source_tab_id.to_string()),
            blocked_count: None,
            island_id,
            thumbnail_url: None,
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: now_millis(),
        };
        let insert_idx = compute_tab_insert_index(&self.tabs, &ws, false, Some(source_tab_id));
        if self.html_fullscreen {
            self.exit_html_fullscreen_if_active(window);
        }
        if let Some(ref prev_id) = self.tab_state.active_tab_id {
            if self.tabs.iter().any(|t| t.id == *prev_id) {
                record_tab_activation_in_history(
                    &mut self.tab_state.tab_activation_history,
                    prev_id,
                );
            }
        }
        stamp_outgoing_active_tab(
            &mut self.tabs,
            self.tab_state.active_tab_id.as_deref(),
            &id,
            now_millis(),
        );
        self.tab_state.active_tab_id = Some(id.clone());
        self.tab_state.active_workspace_id = ws;
        self.sync_scheduled_themes_if_changed();
        self.tabs.insert(insert_idx, tab);
        record_tab_activation_in_history(&mut self.tab_state.tab_activation_history, &id);
        prune_tab_activation_history(&mut self.tab_state.tab_activation_history, &self.tabs);
        self.ensure_tab_webview_deferred_for_oauth(&id, &clean_url, window);

        let attached = {
            #[cfg(target_os = "windows")]
            {
                use webview2_hooks::AsWebViewRef;
                let core = self
                    .tab_state
                    .tab_webviews
                    .get(&id)
                    .and_then(|wv| wv.wv_core());
                webview2_hooks::complete_oauth_popup(request_id, core.as_ref())
            }
            #[cfg(not(target_os = "windows"))]
            {
                webview2_hooks::complete_oauth_popup(request_id, None)
            }
        };
        if !attached {
            if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                let _ = wv.load_url(&clean_url);
            }
        }

        self.layout_webviews(window);
        self.apply_eco_throttle_all();
        self.sync_window_title(window);
        self.sync_telemetry_active();
        self.emit_tabs_now();
        self.emit_autofill_state_for_active_tab(false);
        self.persist_session();
        self.focus_active_tab();
    }

    pub fn maybe_capture_outgoing_tab_thumbnail(&mut self, outgoing_tab_id: &str) {
        if self.is_tor_ephemeral_private_active() {
            return;
        }
        let Some(window_id) = self.window_id else {
            return;
        };
        let Some(tab) = self.tabs.iter().find(|t| t.id == outgoing_tab_id) else {
            return;
        };
        if !self
            .tab_state
            .tab_visual_state
            .get(outgoing_tab_id)
            .is_some_and(|s| s.visible)
        {
            return;
        }
        let now = Instant::now();
        if !should_capture_tab_thumbnail_on_deactivate(
            tab.is_private,
            tab.is_hibernated,
            tab.is_suspended,
            &tab.url,
            self.tab_state.last_any_thumbnail_capture,
            self.tab_state
                .last_thumbnail_capture
                .get(outgoing_tab_id)
                .copied(),
            now,
        ) {
            return;
        }
        let Some(wv) = self.tab_state.tab_webviews.get(outgoing_tab_id) else {
            return;
        };
        self.tab_state.last_any_thumbnail_capture = Some(now);
        self.tab_state
            .last_thumbnail_capture
            .insert(outgoing_tab_id.to_string(), now);
        let tid = outgoing_tab_id.to_string();
        let proxy = self.proxy.clone();
        webview2_hooks::capture_tab_preview_png(wv, move |res| {
            if let Ok(png_bytes) = res {
                if !png_bytes.is_empty() {
                    let _ = proxy.send_event(UserEvent::TabThumbnailCaptured {
                        window_id,
                        tab_id: tid,
                        png_bytes,
                    });
                }
            }
        });
    }

    pub fn on_tab_thumbnail_captured(&mut self, tab_id: &str, png_bytes: Vec<u8>) {
        if png_bytes.is_empty() || self.is_tor_ephemeral_private_active() {
            return;
        }
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        if self.tabs[idx].is_private || self.tabs[idx].url.starts_with(INTERNAL_PROTOCOL) {
            return;
        }
        if crate::assets::register_tab_thumbnail_png(tab_id, png_bytes).is_some() {
            self.tab_state.thumbnail_seq = self.tab_state.thumbnail_seq.wrapping_add(1).max(1);
            self.tabs[idx].thumbnail_url = Some(format_tab_thumbnail_url(
                tab_id,
                self.tab_state.thumbnail_seq,
            ));
            self.emit_tabs_throttled();
        }
    }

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
            super::forgetful::is_url_forgetful(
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
            self.tab_state.closed_tabs.truncate(super::MAX_CLOSED_TABS);
        }
        self.maybe_burn_origin_on_leave_with_closing(
            tab_id,
            &closing_tab.url,
            INTERNAL_NEW_TAB_URL,
            true,
        );
        webview2_hooks::cancel_pending_permissions_for_tab(tab_id);
        if let Ok(mut sh) = self.shield.lock() {
            sh.prune_tab(tab_id);
        }
        self.tab_state.tab_nav_history.remove(tab_id);
        crate::assets::remove_tab_thumbnail(tab_id);
        self.remove_tab_webview(tab_id);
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
                && !super::forgetful::is_url_forgetful(&tab.url, &forgetful_domains)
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
            webview2_hooks::cancel_pending_permissions_for_tab(&tab.id);
            if let Ok(mut sh) = self.shield.lock() {
                sh.prune_tab(&tab.id);
            }
            self.tab_state.tab_nav_history.remove(&tab.id);
            crate::assets::remove_tab_thumbnail(&tab.id);
            self.remove_tab_webview(&tab.id);
        }
        self.tab_state.closed_tabs.truncate(super::MAX_CLOSED_TABS);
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
                    } => {
                        let target_unlocked = self
                            .tab_state
                            .workspaces
                            .iter()
                            .any(|w| w.id == target_workspace_id && !w.locked_by_biometric);
                        if target_unlocked {
                            Some((rule_id, target_workspace_id, behavior))
                        } else {
                            None
                        }
                    }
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
        if let Some((ref _rule_id, ref target_ws, behavior)) = route_event {
            if matches!(
                behavior,
                aether_core::models::SpaceRouteBehavior::SwitchAndOpen
                    | aether_core::models::SpaceRouteBehavior::OpenInBackground
            ) {
                tab.workspace_id = target_ws.clone();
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
        if let Some((rule_id, target_ws, behavior)) = route_event {
            match behavior {
                aether_core::models::SpaceRouteBehavior::SwitchAndOpen => {
                    self.tab_state.active_workspace_id = target_ws.clone();
                    self.emit_workspaces_updated();
                    self.emit(
                        "event:space-routed",
                        json!({
                            "tabId": tab_id,
                            "url": target,
                            "ruleId": rule_id,
                            "targetWorkspaceId": target_ws,
                        }),
                    );
                }
                aether_core::models::SpaceRouteBehavior::OpenInBackground => {
                    self.emit(
                        "event:space-routed",
                        json!({
                            "tabId": tab_id,
                            "url": target,
                            "ruleId": rule_id,
                            "targetWorkspaceId": target_ws,
                        }),
                    );
                }
                aether_core::models::SpaceRouteBehavior::Ask => {
                    self.emit(
                        "event:space-route-prompt",
                        json!({
                            "tabId": tab_id,
                            "url": target,
                            "ruleId": rule_id,
                            "targetWorkspaceId": target_ws,
                        }),
                    );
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
mod privacy_tests {
    use super::{
        format_tab_thumbnail_url, resolve_new_tab_private, resolve_new_tab_private_with_tor,
        should_capture_tab_thumbnail_on_deactivate, THUMB_CAPTURE_GLOBAL_DEBOUNCE,
        THUMB_CAPTURE_TAB_DEBOUNCE,
    };
    use std::time::Instant;

    #[test]
    fn private_workspace_always_forces_private_tab() {
        assert!(resolve_new_tab_private(None, true, false));
        assert!(resolve_new_tab_private(Some(false), true, false));
        assert!(resolve_new_tab_private(Some(true), true, false));
    }

    #[test]
    fn normal_workspace_respects_explicit_and_same_workspace_active_tab() {
        assert!(!resolve_new_tab_private(None, false, false));
        assert!(resolve_new_tab_private(None, false, true));
        assert!(!resolve_new_tab_private(Some(false), false, true));
        assert!(resolve_new_tab_private(Some(true), false, false));
    }

    #[test]
    fn tor_ephemeral_private_forces_private_even_when_explicit_false() {
        assert!(resolve_new_tab_private_with_tor(
            Some(false),
            false,
            false,
            true
        ));
        assert!(!resolve_new_tab_private_with_tor(
            Some(false),
            false,
            false,
            false
        ));
    }

    #[test]
    fn thumbnail_capture_throttle_and_url_formatting() {
        let now = Instant::now();
        assert_eq!(
            format_tab_thumbnail_url("tab-42", 7),
            "aether-chrome://localhost/thumb/tab-42?v=7"
        );
        assert!(should_capture_tab_thumbnail_on_deactivate(
            false,
            false,
            false,
            "https://example.com",
            None,
            None,
            now
        ));
        assert!(!should_capture_tab_thumbnail_on_deactivate(
            true,
            false,
            false,
            "https://example.com",
            None,
            None,
            now
        ));
        assert!(!should_capture_tab_thumbnail_on_deactivate(
            false,
            true,
            false,
            "https://example.com",
            None,
            None,
            now
        ));
        assert!(!should_capture_tab_thumbnail_on_deactivate(
            false,
            false,
            false,
            "aether://newtab",
            None,
            None,
            now
        ));
        assert!(!should_capture_tab_thumbnail_on_deactivate(
            false,
            false,
            false,
            "https://example.com",
            Some(now),
            None,
            now
        ));
        assert!(!should_capture_tab_thumbnail_on_deactivate(
            false,
            false,
            false,
            "https://example.com",
            None,
            Some(now),
            now + THUMB_CAPTURE_GLOBAL_DEBOUNCE
        ));
        assert!(should_capture_tab_thumbnail_on_deactivate(
            false,
            false,
            false,
            "https://example.com",
            None,
            Some(now),
            now + THUMB_CAPTURE_TAB_DEBOUNCE
        ));
    }
}
