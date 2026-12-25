//! `BrowserEngine` tab creation, link opening, OAuth popup tabs, and thumbnail capture.

use super::super::ipc_tab_groups::assign_tab_island_on_create;
use super::super::tab_ops::{
    compute_tab_insert_index, internal_page_default_title, prune_tab_activation_history,
    record_tab_activation_in_history, stamp_outgoing_active_tab,
};
use super::super::{ipc_vault, BrowserEngine};
use super::helpers::{
    format_tab_thumbnail_url, resolve_new_tab_private_with_tor,
    should_capture_tab_thumbnail_on_deactivate,
};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::{now_millis, Tab, INTERNAL_NEW_TAB_URL, INTERNAL_PROTOCOL};
use aether_core::omnibox::resolve_omnibox_input_with_custom;
use std::time::Instant;
use tao::window::Window;
use uuid::Uuid;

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
        let (default_engine, custom_engines, auto_tab_islands, default_zoom) = {
            let storage = self.storage_lock();
            let s = storage.settings_ref();
            (
                s.default_search_engine_id.clone(),
                s.custom_search_engines.clone(),
                s.auto_tab_islands,
                if s.default_zoom_factor.is_finite() {
                    s.default_zoom_factor.clamp(0.25, 3.0)
                } else {
                    1.0
                },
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
            self.is_tor_ephemeral_private_active_for_workspace(&ws),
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
        let zoom_factor = if is_internal {
            1.0
        } else {
            ipc_vault::extract_origin_strict(&clean_url)
                .and_then(|o| self.runtime.get_origin_zoom(&o))
                .unwrap_or(default_zoom)
        };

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

        let insert_idx = compute_tab_insert_index(
            &self.tabs,
            &ws,
            is_pinned,
            opener_tab_id.as_deref(),
            tab.group_id.as_deref(),
        );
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

        let (auto_tab_islands, default_zoom) = {
            let storage = self.storage_lock();
            let s = storage.settings_ref();
            (
                s.auto_tab_islands,
                if s.default_zoom_factor.is_finite() {
                    s.default_zoom_factor.clamp(0.25, 3.0)
                } else {
                    1.0
                },
            )
        };
        let island_id =
            assign_tab_island_on_create(&mut self.tabs, auto_tab_islands, Some(source_tab_id));
        let id = Uuid::new_v4().to_string();
        webview2_hooks::set_allowed_local_file_for_tab(&id, None);
        let zoom_factor = ipc_vault::extract_origin_strict(&clean_url)
            .and_then(|o| self.runtime.get_origin_zoom(&o))
            .unwrap_or(default_zoom);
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
        let insert_idx =
            compute_tab_insert_index(&self.tabs, &ws, false, Some(source_tab_id), None);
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
        let Some(window_id) = self.window_id else {
            return;
        };
        let Some(ws_id) = self
            .tabs
            .iter()
            .find(|t| t.id == outgoing_tab_id)
            .map(|t| t.workspace_id.clone())
        else {
            return;
        };
        if self.is_tor_ephemeral_private_active_for_workspace(&ws_id) {
            return;
        }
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
        if png_bytes.is_empty() {
            return;
        }
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        if self.is_tor_ephemeral_private_active_for_workspace(&self.tabs[idx].workspace_id) {
            return;
        }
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
}
