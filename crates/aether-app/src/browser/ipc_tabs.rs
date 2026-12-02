use super::{
    arg_str, clamp_window_to_monitor, BrowserEngine, IpcMessage, IpcReply, MAX_SELECTION_TEXT_LEN,
    SELECTION_OPEN_COOLDOWN,
};
use crate::events::UserEvent;
use crate::limiter;
use crate::translator;
use crate::webview2_hooks;
use aether_core::models::{
    now_millis, ChromeLayoutInsets, ClosedTabEntry, SplitViewState, Tab, TabGroup, Workspace,
    INTERNAL_NEW_TAB_URL, INTERNAL_PROTOCOL,
};
use aether_core::omnibox::resolve_omnibox_input_with_custom;
use base64::Engine as _;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Instant;
use tao::window::Window;
use uuid::Uuid;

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
    // --- Tab Operations ---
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
        let settings = self.storage.settings();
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
                        &settings.default_search_engine_id,
                        &settings.custom_search_engines,
                    )
                }
            })
            .unwrap_or_else(|| INTERNAL_NEW_TAB_URL.to_string());

        let resolved_url = self
            .sanitize_and_validate_url(raw_resolved)
            .unwrap_or_else(|| INTERNAL_NEW_TAB_URL.to_string());

        let island_id = if settings.auto_tab_islands {
            if let Some(ref pid) = parent_tab_id {
                if let Some(parent) = self.tabs.iter_mut().find(|t| &t.id == pid) {
                    let isl = parent
                        .island_id
                        .clone()
                        .unwrap_or_else(|| format!("isl-{}", &pid[..pid.len().min(8)]));
                    parent.island_id = Some(isl.clone());
                    Some(isl)
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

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
            zoom_factor: settings.default_zoom_factor,
            scroll_y: None,
            blocked_count: Some(0),
            parent_tab_id,
            island_id,
            is_suspended: false,
            media_paused: false,
        };

        let id = tab.id.clone();
        let now = now_millis();
        self.tabs.push(tab.clone());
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
        }
        self.layout_webviews(window);
        self.sync_window_title(window);
        self.emit_tabs_now();
        self.emit_autofill_state_for_active_tab(false);
        self.persist_session();

        if activate && resolved_url == INTERNAL_NEW_TAB_URL {
            self.focus_chrome_ui();
            self.emit("event:shortcut-triggered", json!("nav.focusOmnibox"));
        }
        tab
    }

    pub fn open_new_tab_from_link(&mut self, url: String, source_tab_id: &str, window: &Window) {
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
            true,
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
        } else if !removed.url.starts_with(INTERNAL_PROTOCOL) {
            self.closed_tabs.insert(
                0,
                ClosedTabEntry {
                    url: removed.url,
                    title: removed.title,
                    favicon: removed.favicon,
                    workspace_id: removed.workspace_id,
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
            if let Some(next) = self
                .tabs
                .iter()
                .find(|t| t.workspace_id == self.active_workspace_id)
                .or_else(|| self.tabs.first())
                .map(|t| t.id.clone())
            {
                self.activate_tab(&next, window);
                return;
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
                return;
            }
        }

        self.layout_webviews(window);
        self.emit_tabs_now();
        self.persist_session();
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
            } else if !tab.url.starts_with(INTERNAL_PROTOCOL) {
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
        let settings = self.storage.settings();
        let raw_target = if raw_input.starts_with("view-source:") {
            raw_input.to_string()
        } else {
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
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return;
        };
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

    // --- Event Callbacks from WebView2 ---
    pub fn on_tab_title_changed(&mut self, tab_id: &str, title: String, window: &Window) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.title = title.clone();
            if !tab.is_private {
                self.storage.record_history_title_update(
                    &tab.url,
                    &title,
                    if tab.favicon.is_empty() {
                        None
                    } else {
                        Some(tab.favicon.clone())
                    },
                    Some(tab.workspace_id.clone()),
                );
            }
            if self.active_tab_id.as_deref() == Some(tab_id) {
                self.sync_window_title(window);
            }
            self.emit_tabs_throttled();
        }
    }

    pub fn on_tab_navigated(&mut self, tab_id: &str, url: String) {
        self.password_form_tabs.remove(tab_id);
        if let Some(old_url) = self.tabs.iter().find(|t| t.id == tab_id).map(|t| t.url.clone()) {
            self.maybe_burn_origin_on_leave(tab_id, &old_url, &url);
        }
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.url = url.clone();
            if !tab.is_private {
                self.storage.record_history(
                    &url,
                    &tab.title,
                    if tab.favicon.is_empty() {
                        None
                    } else {
                        Some(tab.favicon.clone())
                    },
                    Some(tab.workspace_id.clone()),
                );
            }
            self.emit_tabs_now();
            if self.active_tab_id.as_deref() == Some(tab_id) {
                self.emit_autofill_state_for_active_tab(false);
            }
            self.persist_session();
        }
    }

    pub fn on_tab_loading_changed(&mut self, tab_id: &str, loading: bool) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.is_loading = loading;
            self.emit_tabs_now();
        }
    }

    pub fn on_tab_history_changed(
        &mut self,
        tab_id: &str,
        can_go_back: bool,
        can_go_forward: bool,
    ) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            if tab.can_go_back != can_go_back || tab.can_go_forward != can_go_forward {
                tab.can_go_back = can_go_back;
                tab.can_go_forward = can_go_forward;
                self.emit_tabs_throttled();
            }
        }
    }

    pub fn on_tab_favicon_changed(&mut self, tab_id: &str, favicon: String) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            if tab.favicon != favicon {
                tab.favicon = favicon;
                self.emit_tabs_throttled();
            }
        }
    }

    pub fn on_tab_audible_changed(&mut self, tab_id: &str, is_audible: bool) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            if tab.is_audible != is_audible {
                tab.is_audible = is_audible;
                if is_audible {
                    tab.media_paused = false;
                }
                self.emit_tabs_now();
            }
        }
    }

    pub fn on_selection_toolbar_action(
        &mut self,
        tab_id: String,
        action: String,
        text: String,
        window: &Window,
    ) {
        let trimmed: String = text.trim().chars().take(MAX_SELECTION_TEXT_LEN).collect();
        if trimmed.is_empty() {
            return;
        }
        let is_private = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.is_private)
            .unwrap_or(false);

        match action.as_str() {
            "copy" => {
                webview2_hooks::write_text_to_clipboard(&trimmed);
            }
            "search" => {
                if self.last_selection_open.elapsed() < SELECTION_OPEN_COOLDOWN {
                    return;
                }
                self.last_selection_open = Instant::now();
                let settings = self.storage.settings();
                let encoded: String =
                    url::form_urlencoded::byte_serialize(trimmed.as_bytes()).collect();
                let search_url = resolve_omnibox_input_with_custom(
                    &trimmed,
                    &settings.default_search_engine_id,
                    &settings.custom_search_engines,
                );
                let safe_url =
                    if search_url.starts_with("http://") || search_url.starts_with("https://") {
                        search_url
                    } else {
                        format!("https://duckduckgo.com/?q={encoded}")
                    };
                self.create_tab(
                    Some(safe_url),
                    None,
                    None,
                    true,
                    false,
                    Some(is_private),
                    Some(tab_id),
                    window,
                );
            }
            "open" => {
                if self.last_selection_open.elapsed() < SELECTION_OPEN_COOLDOWN {
                    return;
                }
                let lower = trimmed.to_ascii_lowercase();
                if lower.starts_with("aether:")
                    || lower.starts_with("file:")
                    || lower.starts_with("javascript:")
                    || lower.starts_with("vbscript:")
                    || lower.starts_with("data:")
                {
                    return;
                }
                let candidate = if lower.starts_with("http://") || lower.starts_with("https://") {
                    trimmed
                } else if !trimmed.chars().any(char::is_whitespace) && trimmed.contains('.') {
                    format!("https://{trimmed}")
                } else {
                    return;
                };
                if let Some(safe) = self.sanitize_and_validate_url(candidate) {
                    if safe.starts_with("http://") || safe.starts_with("https://") {
                        self.last_selection_open = Instant::now();
                        self.create_tab(
                            Some(safe),
                            None,
                            None,
                            true,
                            false,
                            Some(is_private),
                            Some(tab_id),
                            window,
                        );
                    }
                }
            }
            "translate" => {
                let target_lang = self.storage.settings().language;
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let translated =
                        translator::translate_single_scoped(&trimmed, &target_lang, is_private)
                            .unwrap_or(trimmed);
                    let _ = proxy.send_event(UserEvent::SelectionTranslationReady {
                        tab_id,
                        translated,
                    });
                });
            }
            _ => {}
        }
    }

    pub fn on_native_context_action(
        &mut self,
        tab_id: String,
        action: String,
        payload: String,
        window: &Window,
    ) {
        match action.as_str() {
            "open-link-tab" => {
                if !payload.is_empty() {
                    self.open_new_tab_from_link(payload, &tab_id, window);
                }
            }
            "copy-link" => {
                if !payload.is_empty() {
                    webview2_hooks::write_text_to_clipboard(&payload);
                }
            }
            "open-link-split" => {
                if !payload.is_empty() {
                    let new_tab = self.create_tab(
                        Some(payload),
                        None,
                        None,
                        false,
                        false,
                        None,
                        Some(tab_id),
                        window,
                    );
                    let left = self.active_tab_id.clone();
                    self.split_view = SplitViewState {
                        enabled: left.is_some(),
                        left_tab_id: left,
                        right_tab_id: Some(new_tab.id),
                        active_pane: "right".into(),
                        ratio: self.split_view.ratio,
                    };
                    self.layout_webviews(window);
                    self.emit("event:split-view-updated", json!(self.split_view));
                }
            }
            "open-link-private" => {
                if !payload.is_empty() {
                    self.create_tab(
                        Some(payload),
                        Some("ws-private".into()),
                        None,
                        true,
                        false,
                        Some(true),
                        None,
                        window,
                    );
                }
            }
            "save-reading-list" => {
                if !payload.is_empty() {
                    self.storage
                        .add_reading_list_item(payload.clone(), payload, None);
                }
            }
            "search-selection" => {
                if !payload.is_empty() {
                    self.on_selection_toolbar_action(tab_id, "search".into(), payload, window);
                }
            }
            "translate-selection" => {
                self.on_selection_toolbar_action(tab_id, "translate".into(), payload, window);
            }
            "translate-page" => {
                let target_lang = self.storage.settings().language;
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    webview2_hooks::extract_translatable_nodes_async(
                        wv,
                        tab_id,
                        target_lang,
                        String::new(),
                        self.proxy.clone(),
                    );
                }
            }
            "pip" => {
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    webview2_hooks::control_tab_media(wv, "pip");
                }
            }
            "save-pdf" => {
                let dl_dir = self.resolve_download_dir();
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    webview2_hooks::print_to_pdf_async(
                        wv,
                        dl_dir,
                        String::new(),
                        self.proxy.clone(),
                    );
                }
            }
            "screenshot" => {
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    webview2_hooks::capture_screenshot_async(
                        wv,
                        String::new(),
                        self.proxy.clone(),
                    );
                }
            }
            "view-source" => {
                if let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() {
                    if !tab.url.starts_with(INTERNAL_PROTOCOL)
                        && !tab.url.starts_with("view-source:")
                    {
                        let vs = format!("view-source:{}", tab.url);
                        self.create_tab(
                            Some(vs),
                            Some(tab.workspace_id),
                            tab.group_id,
                            true,
                            false,
                            Some(tab.is_private),
                            Some(tab.id),
                            window,
                        );
                    }
                }
            }
            "inspect" => {
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    webview2_hooks::open_devtools(wv);
                }
            }
            _ => {}
        }
    }

    pub fn on_status_bar_text(&self, text: String) {
        self.emit("event:status-bar-text", json!({ "text": text }));
    }

    pub fn on_find_result(&self, tab_id: String, active_match_ordinal: u32, matches: u32) {
        self.emit(
            "event:find-in-page-result",
            json!({
                "tabId": tab_id,
                "activeMatchOrdinal": active_match_ordinal,
                "matches": matches,
                "finalUpdate": true,
            }),
        );
    }

    pub(super) fn handle_ipc_tabs_deferred(&self, msg: &IpcMessage) -> Option<IpcReply> {
        match msg.channel.as_str() {
            "tab:capture-screenshot" | "tab:screenshot" | "screenshot:capture" => {
                let (id, mode) = if let Some(obj) = msg.args.first().and_then(|v| v.as_object()) {
                    (
                        obj.get("tabId")
                            .and_then(|v| v.as_str())
                            .map(String::from)
                            .or_else(|| self.active_tab_id.clone())
                            .unwrap_or_default(),
                        obj.get("mode")
                            .and_then(|v| v.as_str())
                            .unwrap_or("visible")
                            .to_string(),
                    )
                } else {
                    (
                        msg.args
                            .first()
                            .and_then(|v| v.as_str())
                            .map(String::from)
                            .or_else(|| self.active_tab_id.clone())
                            .unwrap_or_default(),
                        msg.args
                            .get(1)
                            .and_then(|v| v.as_str())
                            .unwrap_or("visible")
                            .to_string(),
                    )
                };
                if let Some(wv) = self.tab_webviews.get(&id) {
                    if mode == "full" {
                        let proxy = self.proxy.clone();
                        let ipc_id = msg.id.clone();
                        webview2_hooks::capture_fullpage_screenshot_cdp(wv, move |bytes_opt| {
                            let payload = match bytes_opt {
                                Some(bytes) if !bytes.is_empty() => {
                                    let dir = dirs::picture_dir()
                                        .or_else(dirs::download_dir)
                                        .unwrap_or_else(|| PathBuf::from("."))
                                        .join("AetherBrowser");
                                    let _ = std::fs::create_dir_all(&dir);
                                    let file_path = dir.join(format!(
                                        "aether-fullpage-{}.png",
                                        now_millis()
                                    ));
                                    let _ = std::fs::write(&file_path, &bytes);
                                    let data_url = format!(
                                        "data:image/png;base64,{}",
                                        base64::engine::general_purpose::STANDARD.encode(&bytes)
                                    );
                                    json!({
                                        "ok": true,
                                        "savedPath": file_path.to_string_lossy().to_string(),
                                        "dataUrl": data_url,
                                        "mode": "full",
                                    })
                                }
                                _ => Value::Null,
                            };
                            let _ = proxy.send_event(UserEvent::ResolveIpc {
                                id: ipc_id,
                                ok: true,
                                payload,
                            });
                        });
                    } else {
                        webview2_hooks::capture_screenshot_async(
                            wv,
                            msg.id.clone(),
                            self.proxy.clone(),
                        );
                    }
                    return Some(IpcReply::Deferred);
                }
                Some(IpcReply::Immediate(msg.id.clone(), true, Value::Null))
            }
            "tab:get-reader-content" | "tab:reader-mode" => {
                let id = msg
                    .args
                    .first()
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.active_tab_id.clone())
                    .unwrap_or_default();
                let url = self
                    .tabs
                    .iter()
                    .find(|t| t.id == id)
                    .map(|t| t.url.clone())
                    .unwrap_or_default();
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::extract_reader_content_async(
                        wv,
                        id,
                        url,
                        msg.id.clone(),
                        self.proxy.clone(),
                    );
                    return Some(IpcReply::Deferred);
                }
                Some(IpcReply::Immediate(msg.id.clone(), true, Value::Null))
            }
            "tab:save-pdf" | "tab:print-to-pdf" => {
                let id = msg
                    .args
                    .first()
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.active_tab_id.clone())
                    .unwrap_or_default();
                let dl_dir = self.resolve_download_dir();
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::print_to_pdf_async(
                        wv,
                        dl_dir,
                        msg.id.clone(),
                        self.proxy.clone(),
                    );
                    return Some(IpcReply::Deferred);
                }
                Some(IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    json!({ "ok": false, "path": Value::Null }),
                ))
            }
            "tab:context-action" => {
                let obj = msg.args.first().cloned().unwrap_or(json!({}));
                let action = obj.get("action").and_then(|v| v.as_str()).unwrap_or("");
                if action == "save-image" {
                    let tab_id = obj
                        .get("tabId")
                        .and_then(|v| v.as_str())
                        .map(String::from)
                        .or_else(|| self.active_tab_id.clone())
                        .unwrap_or_default();
                    let img_url = obj
                        .get("payload")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if img_url.is_empty() {
                        return Some(IpcReply::Immediate(
                            msg.id.clone(),
                            true,
                            json!({ "ok": false }),
                        ));
                    }
                    let dl_dir = self.resolve_download_dir();
                    let proxy = self.proxy.clone();
                    let ipc_id = msg.id.clone();
                    std::thread::spawn(move || {
                        let result = translator::download_image_to_dir(&img_url, &dl_dir);
                        let _ = proxy.send_event(UserEvent::SaveImageFinished {
                            ipc_id,
                            tab_id,
                            url: img_url,
                            result,
                        });
                    });
                    return Some(IpcReply::Deferred);
                }
                None
            }
            _ => None,
        }
    }

    pub(super) fn handle_ipc_tabs(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            // Bootstrap & Window
            "app:get-snapshot" => {
                let mut val = json!(self.snapshot(window));
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("uncleanShutdown".into(), json!(self.unclean_shutdown));
                }
                Ok(val)
            }
            "window:start-drag" => {
                let _ = window.drag_window();
                Ok(Value::Null)
            }
            "window:minimize" => {
                window.set_minimized(true);
                Ok(Value::Null)
            }
            "window:maximize-toggle" | "window:maximize" => {
                let was_maximized = window.is_maximized();
                window.set_maximized(!was_maximized);
                if was_maximized {
                    clamp_window_to_monitor(window, true);
                }
                self.layout_webviews(window);
                let st = self.window_state(window);
                self.emit("event:window-state-updated", json!(st));
                Ok(json!(st))
            }
            "window:close" => {
                let _ = self.proxy.send_event(UserEvent::RequestExit);
                Ok(Value::Null)
            }
            "window:fullscreen-toggle" | "window:toggle-fullscreen" => {
                if self.html_fullscreen || self.f11_fullscreen || window.fullscreen().is_some() {
                    if self.html_fullscreen {
                        self.exit_html_fullscreen_if_active(window);
                    }
                    self.exit_borderless_fullscreen(window);
                } else {
                    self.f11_fullscreen = true;
                    self.enter_borderless_fullscreen(window);
                }
                self.layout_webviews(window);
                let st = self.window_state(window);
                self.emit("event:window-state-updated", json!(st));
                if !self.overlay_visible {
                    self.focus_active_tab();
                }
                Ok(json!(st))
            }
            "window:set-insets" => {
                if let Some(v) = args.first() {
                    if let Ok(insets) = serde_json::from_value::<ChromeLayoutInsets>(v.clone()) {
                        self.insets = insets;
                        self.layout_webviews(window);
                    }
                }
                Ok(Value::Null)
            }
            "window:set-overlay-visible" => {
                let next_visible = args.first().and_then(|v| v.as_bool()).unwrap_or(false);
                if self.overlay_visible != next_visible {
                    self.overlay_visible = next_visible;
                    self.layout_webviews(window);
                    if !next_visible {
                        self.focus_active_tab();
                    }
                }
                Ok(Value::Null)
            }
            "window:set-overlay-cutouts" => {
                let payload = args.first().cloned().unwrap_or(json!({}));
                let rects: Vec<webview2_hooks::OverlayCutoutRect> = payload
                    .get("rects")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let interactive = payload
                    .get("interactive")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let was_interactive = self.overlay_interactive;
                self.overlay_cutouts = rects;
                self.overlay_interactive = interactive;
                self.apply_cutouts_to_visible(window);
                if interactive && !was_interactive {
                    let _ = self.proxy.send_event(UserEvent::FocusChromeUi);
                }
                Ok(Value::Null)
            }

            // Tabs
            "tab:create" => {
                let opts = args.first().cloned().unwrap_or(json!({}));
                let url = opts.get("url").and_then(|v| v.as_str()).map(String::from);
                let ws_id = opts
                    .get("workspaceId")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                let grp_id = opts
                    .get("groupId")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                let activate = opts
                    .get("activate")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let is_pinned = opts
                    .get("isPinned")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let is_private = opts.get("isPrivate").and_then(|v| v.as_bool());
                let parent_tab_id = opts
                    .get("parentTabId")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                Ok(json!(self.create_tab(
                    url,
                    ws_id,
                    grp_id,
                    activate,
                    is_pinned,
                    is_private,
                    parent_tab_id,
                    window
                )))
            }
            "tab:close" => {
                self.close_tab(&arg_str(args, 0), window);
                Ok(Value::Null)
            }
            "tabs:close-to-right" => {
                let id = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    obj.get("tabId")
                        .and_then(|v| v.as_str())
                        .map(String::from)
                        .or_else(|| self.active_tab_id.clone())
                        .unwrap_or_default()
                } else {
                    let s = arg_str(args, 0);
                    if s.is_empty() {
                        self.active_tab_id.clone().unwrap_or_default()
                    } else {
                        s
                    }
                };
                let closed = self.close_tabs_to_right(&id, window);
                Ok(json!({ "ok": true, "closedCount": closed }))
            }
            "tab:activate" => {
                self.activate_tab(&arg_str(args, 0), window);
                Ok(Value::Null)
            }
            "tab:reopen-closed" => {
                if let Some(entry) = self.closed_tabs.first().cloned() {
                    self.closed_tabs.remove(0);
                    let tab = self.create_tab(
                        Some(entry.url),
                        Some(entry.workspace_id),
                        entry.group_id,
                        true,
                        entry.is_pinned,
                        Some(false),
                        None,
                        window,
                    );
                    Ok(json!(tab))
                } else {
                    Ok(Value::Null)
                }
            }
            "tab:duplicate" => {
                let id = arg_str(args, 0);
                if let Some(src) = self.tabs.iter().find(|t| t.id == id).cloned() {
                    Ok(json!(self.create_tab(
                        Some(src.url),
                        Some(src.workspace_id),
                        src.group_id,
                        true,
                        false,
                        Some(src.is_private),
                        Some(src.id),
                        window
                    )))
                } else {
                    Ok(Value::Null)
                }
            }
            "tab:pin-toggle" => {
                let id = arg_str(args, 0);
                let updated = self.tabs.iter_mut().find(|t| t.id == id).map(|t| {
                    t.is_pinned = !t.is_pinned;
                    t.clone()
                });
                self.emit_tabs_now();
                self.persist_session();
                Ok(json!(updated))
            }
            "tab:mute-toggle" => {
                let id = arg_str(args, 0);
                let mut muted = false;
                let updated = self.tabs.iter_mut().find(|t| t.id == id).map(|t| {
                    t.is_muted = !t.is_muted;
                    muted = t.is_muted;
                    t.clone()
                });
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::set_webview_muted(wv, muted);
                }
                self.emit_tabs_now();
                Ok(json!(updated))
            }
            "tab:reorder" | "tabs:reorder" => {
                let from_id = arg_str(args, 0);
                if let Some(from_idx) = self.tabs.iter().position(|t| t.id == from_id) {
                    let target_idx = if let Some(to_id) = args.get(1).and_then(|v| v.as_str()) {
                        self.tabs.iter().position(|t| t.id == to_id)
                    } else {
                        args.get(1).and_then(|v| v.as_u64()).map(|n| n as usize)
                    };
                    if let Some(to_idx) = target_idx {
                        let item = self.tabs.remove(from_idx);
                        let clamped = to_idx.min(self.tabs.len());
                        self.tabs.insert(clamped, item);
                        self.emit_tabs_now();
                        self.persist_session();
                    }
                }
                Ok(Value::Null)
            }
            "tabs:get-closed" => Ok(json!(self.closed_tabs)),
            "tab:pip" => {
                let id = args
                    .first()
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.active_tab_id.clone())
                    .unwrap_or_default();
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::control_tab_media(wv, "pip");
                    Ok(json!({ "ok": true }))
                } else {
                    Ok(json!({ "ok": false }))
                }
            }
            "tab:context-action" => Ok(self.handle_tab_context_action(args, window)),
            "tab:navigate" => {
                self.navigate(&arg_str(args, 0), &arg_str(args, 1), window);
                Ok(Value::Null)
            }
            "tab:go-back" => {
                let id = arg_str(args, 0);
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::go_back(wv);
                }
                if !self.overlay_visible && self.active_tab_id.as_deref() == Some(id.as_str()) {
                    self.focus_active_tab();
                }
                Ok(Value::Null)
            }
            "tab:go-forward" => {
                let id = arg_str(args, 0);
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::go_forward(wv);
                }
                if !self.overlay_visible && self.active_tab_id.as_deref() == Some(id.as_str()) {
                    self.focus_active_tab();
                }
                Ok(Value::Null)
            }
            "tab:reload" => {
                let id = arg_str(args, 0);
                let ignore_cache = args.get(1).and_then(|v| v.as_bool()).unwrap_or(false);
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::reload(wv, ignore_cache);
                } else {
                    self.wake_tab(&id, window);
                }
                if !self.overlay_visible && self.active_tab_id.as_deref() == Some(id.as_str()) {
                    self.focus_active_tab();
                }
                Ok(Value::Null)
            }
            "tab:stop" => {
                if let Some(wv) = self.tab_webviews.get(&arg_str(args, 0)) {
                    webview2_hooks::stop(wv);
                }
                Ok(Value::Null)
            }
            "tab:set-zoom" => {
                let id = arg_str(args, 0);
                let factor = args
                    .get(1)
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0)
                    .clamp(0.25, 3.0);
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                    t.zoom_factor = factor;
                }
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::set_zoom_factor(wv, factor);
                }
                self.emit_tabs_now();
                self.persist_session();
                Ok(json!(factor))
            }
            "tab:hibernate" => Ok(json!(self.hibernate_tab(&arg_str(args, 0), window))),
            "tab:wake" => Ok(json!(self.wake_tab(&arg_str(args, 0), window))),
            "tab:hibernate-inactive" => {
                let ids = self.hibernation.find_all_inactive_tabs(
                    &self.tabs,
                    self.active_tab_id.as_deref(),
                    &self.split_view,
                );
                let mut count = 0usize;
                for id in ids {
                    if self.hibernate_tab(&id, window) {
                        count += 1;
                    }
                }
                Ok(json!(count))
            }
            "tab:find-in-page" => {
                let id = arg_str(args, 0);
                let text = arg_str(args, 1);
                let opts = args.get(2).cloned().unwrap_or(json!({}));
                let forward = opts
                    .get("forward")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let match_case = opts
                    .get("matchCase")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let find_next = opts
                    .get("findNext")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::find_in_page(
                        wv,
                        id,
                        &text,
                        forward,
                        match_case,
                        find_next,
                        self.proxy.clone(),
                    );
                }
                Ok(Value::Null)
            }
            "tab:stop-find" => {
                if let Some(wv) = self.tab_webviews.get(&arg_str(args, 0)) {
                    webview2_hooks::stop_find(wv);
                }
                Ok(Value::Null)
            }
            "tab:toggle-devtools" => {
                if let Some(wv) = self.tab_webviews.get(&arg_str(args, 0)) {
                    webview2_hooks::open_devtools(wv);
                }
                Ok(Value::Null)
            }
            "tab:print" => {
                if let Some(wv) = self.tab_webviews.get(&arg_str(args, 0)) {
                    let _ = wv.evaluate_script("window.print()");
                }
                Ok(Value::Null)
            }
            "tab:view-source" => {
                let id = arg_str(args, 0);
                if let Some(tab) = self.tabs.iter().find(|t| t.id == id).cloned() {
                    if !tab.url.starts_with(INTERNAL_PROTOCOL)
                        && !tab.url.starts_with("view-source:")
                    {
                        let vs = format!("view-source:{}", tab.url);
                        self.create_tab(
                            Some(vs),
                            Some(tab.workspace_id),
                            tab.group_id,
                            true,
                            false,
                            Some(tab.is_private),
                            Some(tab.id),
                            window,
                        );
                    }
                }
                Ok(Value::Null)
            }
            "tab:set-group" => {
                let id = arg_str(args, 0);
                let grp = args.get(1).and_then(|v| v.as_str()).map(String::from);
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                    t.group_id = grp;
                    self.emit_tabs_now();
                    self.persist_session();
                }
                Ok(Value::Null)
            }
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

            // Tab Groups
            "group:create" => {
                let grp = TabGroup {
                    id: Uuid::new_v4().to_string(),
                    name: arg_str(args, 0),
                    color: arg_str(args, 1),
                    collapsed: false,
                    workspace_id: args
                        .get(2)
                        .and_then(|v| v.as_str())
                        .map(String::from)
                        .unwrap_or_else(|| self.active_workspace_id.clone()),
                };
                self.tab_groups.push(grp.clone());
                self.storage.save_tab_groups(self.tab_groups.clone());
                self.emit("event:groups-updated", json!(self.tab_groups));
                Ok(json!(grp))
            }
            "group:update" => {
                let id = arg_str(args, 0);
                let patch = args.get(1).cloned().unwrap_or(json!({}));
                let updated = self.tab_groups.iter_mut().find(|g| g.id == id).map(|g| {
                    if let Some(n) = patch.get("name").and_then(|v| v.as_str()) {
                        g.name = n.into();
                    }
                    if let Some(c) = patch.get("color").and_then(|v| v.as_str()) {
                        g.color = c.into();
                    }
                    if let Some(col) = patch.get("collapsed").and_then(|v| v.as_bool()) {
                        g.collapsed = col;
                    }
                    g.clone()
                });
                self.storage.save_tab_groups(self.tab_groups.clone());
                self.emit("event:groups-updated", json!(self.tab_groups));
                Ok(json!(updated))
            }
            "group:delete" => {
                let id = arg_str(args, 0);
                self.tab_groups.retain(|g| g.id != id);
                for t in &mut self.tabs {
                    if t.group_id.as_deref() == Some(id.as_str()) {
                        t.group_id = None;
                    }
                }
                self.storage.save_tab_groups(self.tab_groups.clone());
                self.emit("event:groups-updated", json!(self.tab_groups));
                self.emit_tabs_now();
                Ok(Value::Null)
            }

            // Workspaces / Multi-Account Containers
            "workspace:create" => {
                let id = format!("ws-{}", &Uuid::new_v4().to_string()[..8]);
                let is_private = args.get(3).and_then(|v| v.as_bool()).unwrap_or(false);
                let strict_isolation = if is_private {
                    false
                } else {
                    args.get(4).and_then(|v| v.as_bool()).unwrap_or(false)
                };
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
                    w.clone()
                });
                if updated.is_some() {
                    self.storage.save_workspaces(self.workspaces.clone());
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

            // Split View
            "split:enable" => {
                let left = args
                    .first()
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.active_tab_id.clone());
                let right = args
                    .get(1)
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| {
                        self.tabs
                            .iter()
                            .find(|t| Some(t.id.as_str()) != left.as_deref())
                            .map(|t| t.id.clone())
                    });
                let right = match right {
                    Some(r) => Some(r),
                    None => Some(
                        self.create_tab(None, None, None, false, false, None, None, window)
                            .id,
                    ),
                };
                self.split_view = SplitViewState {
                    enabled: left.is_some() && right.is_some(),
                    left_tab_id: left,
                    right_tab_id: right,
                    active_pane: "left".into(),
                    ratio: self.split_view.ratio,
                };
                self.layout_webviews(window);
                self.emit("event:split-view-updated", json!(self.split_view));
                Ok(json!(self.split_view))
            }
            "split:disable" => {
                self.split_view.enabled = false;
                self.split_view.left_tab_id = None;
                self.split_view.right_tab_id = None;
                self.layout_webviews(window);
                self.emit("event:split-view-updated", json!(self.split_view));
                Ok(json!(self.split_view))
            }
            "split:set-ratio" => {
                let r = args.first().and_then(|v| v.as_f64()).unwrap_or(0.5);
                self.split_view.ratio = r.clamp(0.2, 0.8);
                self.layout_webviews(window);
                self.emit("event:split-view-updated", json!(self.split_view));
                Ok(json!(self.split_view))
            }
            "split:swap" => {
                std::mem::swap(
                    &mut self.split_view.left_tab_id,
                    &mut self.split_view.right_tab_id,
                );
                self.layout_webviews(window);
                self.emit("event:split-view-updated", json!(self.split_view));
                Ok(json!(self.split_view))
            }
            "split:set-active-pane" => {
                let pane = arg_str(args, 0);
                self.split_view.active_pane = if pane == "right" { "right" } else { "left" }.into();
                self.emit("event:split-view-updated", json!(self.split_view));
                Ok(json!(self.split_view))
            }
            _ => return None,
        };
        Some(res)
    }

    fn handle_tab_context_action(&mut self, args: &[Value], window: &Window) -> Value {
        let obj = args.first().cloned().unwrap_or(json!({}));
        let tab_id = obj
            .get("tabId")
            .and_then(|v| v.as_str())
            .map(String::from)
            .or_else(|| self.active_tab_id.clone())
            .unwrap_or_default();
        let action = obj.get("action").and_then(|v| v.as_str()).unwrap_or("");
        let payload = obj
            .get("payload")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        match action {
            "copy" => {
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    let _ = wv.evaluate_script("document.execCommand('copy')");
                }
                if !payload.is_empty() {
                    webview2_hooks::write_text_to_clipboard(&payload);
                }
            }
            "cut" => {
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    let _ = wv.evaluate_script("document.execCommand('cut')");
                }
            }
            "paste" => {
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    let _ = wv.evaluate_script("document.execCommand('paste')");
                }
            }
            "select-all" => {
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    let _ = wv.evaluate_script("document.execCommand('selectAll')");
                }
            }
            "copy-text" => {
                webview2_hooks::write_text_to_clipboard(&payload);
            }
            "inspect" => {
                if let Some(wv) = self.tab_webviews.get(&tab_id) {
                    webview2_hooks::open_devtools(wv);
                }
            }
            "open-link-tab" => {
                if !payload.is_empty() {
                    self.open_new_tab_from_link(payload, &tab_id, window);
                }
            }
            "open-link-private" => {
                if !payload.is_empty() {
                    self.create_tab(
                        Some(payload),
                        Some("ws-private".into()),
                        None,
                        true,
                        false,
                        Some(true),
                        None,
                        window,
                    );
                }
            }
            "open-link-split" => {
                if !payload.is_empty() {
                    let new_tab = self.create_tab(
                        Some(payload),
                        None,
                        None,
                        false,
                        false,
                        None,
                        Some(tab_id),
                        window,
                    );
                    let left = self.active_tab_id.clone();
                    self.split_view = SplitViewState {
                        enabled: left.is_some(),
                        left_tab_id: left,
                        right_tab_id: Some(new_tab.id),
                        active_pane: "right".into(),
                        ratio: self.split_view.ratio,
                    };
                    self.layout_webviews(window);
                    self.emit("event:split-view-updated", json!(self.split_view));
                }
            }
            "search-selection" if !payload.is_empty() => {
                self.on_selection_toolbar_action(tab_id, "search".into(), payload, window);
            }
            _ => {}
        }
        json!({ "ok": true })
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
