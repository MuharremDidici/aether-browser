//! Live in-process tab tear-off (`detach_tab_to_window`) and redocking (`adopt_detached_live_tab`,
//! `adopt_redocked_live_tab`) using safe Win32 reparenting without offscreen parking.

use super::tab_ops::{
    compute_redock_insert_index, prepare_adopted_live_tab, select_next_tab_in_workspace,
    stamp_outgoing_active_tab,
};
use super::{get_cursor_screen_pos, BrowserEngine, DetachedLiveTab};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::now_millis;
use serde_json::json;
use tao::window::Window;

impl BrowserEngine {
    pub fn detach_tab_to_window(
        &mut self,
        tab_id: &str,
        screen_pos: Option<(i32, i32)>,
        window: &Window,
    ) -> Result<bool, String> {
        if self.tabs.len() <= 1 {
            return Ok(false);
        }
        if !self.tabs.iter().any(|t| t.id == tab_id) {
            return Ok(false);
        }
        let pos = get_cursor_screen_pos().or(screen_pos);
        let (width, height) = if !window.is_minimized() {
            let sz = window.inner_size();
            if sz.width > 0 && sz.height > 0 {
                (Some(sz.width), Some(sz.height))
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };

        let Some(source_window_id) = self.window_id else {
            return Err("Window ID unavailable for live tab tear-off".into());
        };
        self.proxy
            .send_event(UserEvent::DetachTabToWindow {
                source_window_id,
                tab_id: tab_id.to_string(),
                screen_x: pos.map(|(x, _)| x),
                screen_y: pos.map(|(_, y)| y),
                width,
                height,
            })
            .map_err(|e| format!("Failed to schedule live tab tear-off: {e}"))?;
        Ok(true)
    }

    pub fn extract_tab_for_reparent(
        &mut self,
        tab_id: &str,
        window: &Window,
    ) -> Option<DetachedLiveTab> {
        self.extract_tab_for_reparent_inner(tab_id, false, window)
    }

    pub fn extract_single_tab_for_redock(
        &mut self,
        tab_id: &str,
        window: &Window,
    ) -> Option<DetachedLiveTab> {
        self.extract_tab_for_reparent_inner(tab_id, true, window)
    }

    fn extract_tab_for_reparent_inner(
        &mut self,
        tab_id: &str,
        allow_last_tab: bool,
        window: &Window,
    ) -> Option<DetachedLiveTab> {
        if !allow_last_tab && self.tabs.len() <= 1 {
            return None;
        }
        let idx = self.tabs.iter().position(|t| t.id == tab_id)?;
        if self.active_tab_id.as_deref() == Some(tab_id) {
            self.exit_html_fullscreen_if_active(window);
        }
        webview2_hooks::cancel_pending_permissions_for_tab(tab_id);
        self.pending_suspend_tabs.remove(tab_id);
        self.tab_visual_state.remove(tab_id);
        self.pending_allowed_local_files.remove(tab_id);
        self.tab_nav_history.remove(tab_id);
        self.pending_ai_jobs.retain(|_, job| job.tab_id != tab_id);
        if self
            .pending_password_prompt
            .as_ref()
            .is_some_and(|p| p.tab_id == tab_id)
        {
            self.clear_pending_password_prompt();
        }

        let webview = self.tab_webviews.remove(tab_id);
        let certificate = self.tab_certificates.remove(tab_id);
        let media_state = self.tab_media_states.remove(tab_id);
        let has_password_form = self.password_form_tabs.remove(tab_id);
        let removed = self.tabs.remove(idx);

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
            } else if allow_last_tab && self.tabs.is_empty() {
                self.active_tab_id = None;
            } else {
                self.create_tab(
                    None,
                    Some(target_ws),
                    None,
                    true,
                    false,
                    Some(removed.is_private),
                    None,
                    window,
                );
            }
        }

        if !allow_last_tab {
            self.layout_webviews(window);
            self.apply_eco_throttle_all();
            self.sync_window_title(window);
            self.emit_tabs_now();
            self.persist_session();
            self.wipe_private_context_if_empty();
        }

        Some(DetachedLiveTab {
            tab: removed,
            webview,
            certificate,
            media_state,
            has_password_form,
            workspaces: self.workspaces.clone(),
            insets: self.insets,
        })
    }

    pub fn adopt_detached_live_tab(&mut self, detached: DetachedLiveTab, window: &Window) {
        let mut tab = detached.tab;
        let tab_id = tab.id.clone();
        let url = tab.url.clone();

        self.workspaces = detached.workspaces;
        if detached.insets.top > 0 {
            self.insets = detached.insets;
        }
        self.active_workspace_id = tab.workspace_id.clone();
        self.sync_scheduled_themes_if_changed();
        self.emit(
            "event:workspaces-updated",
            json!({
                "workspaces": self.workspaces,
                "activeWorkspaceId": self.active_workspace_id,
            }),
        );

        if tab.is_private {
            let _ = self.ensure_private_web_context();
        }
        if let Some(cert) = detached.certificate {
            self.tab_certificates.insert(tab_id.clone(), cert);
        }
        if let Some(media) = detached.media_state {
            self.tab_media_states.insert(tab_id.clone(), media);
        }
        if detached.has_password_form {
            self.password_form_tabs.insert(tab_id.clone());
        }

        if tab.group_id.as_ref().is_some_and(|gid| {
            !self
                .tab_groups
                .iter()
                .any(|g| g.id == *gid && g.workspace_id == tab.workspace_id)
        }) {
            tab.group_id = None;
        }
        let was_suspended = tab.is_suspended;
        prepare_adopted_live_tab(&mut tab, now_millis());
        self.reattach_adopted_webview(&tab_id, detached.webview, was_suspended, window);

        self.tabs.push(tab);
        self.active_tab_id = Some(tab_id.clone());
        if !url.starts_with(aether_core::models::INTERNAL_PROTOCOL)
            && !self.tab_webviews.contains_key(&tab_id)
        {
            self.ensure_tab_webview(&tab_id, &url, window);
        }
        self.layout_webviews(window);
        self.apply_eco_throttle_for_tab(&tab_id);
        self.sync_window_title(window);
        self.emit_tabs_now();
        self.emit_autofill_state_for_active_tab(false);
        self.persist_session();
    }

    pub fn adopt_redocked_live_tab(
        &mut self,
        detached: DetachedLiveTab,
        insert_ratio: f64,
        window: &Window,
    ) {
        let mut tab = detached.tab;
        let tab_id = tab.id.clone();
        let url = tab.url.clone();

        if !self.workspaces.iter().any(|w| w.id == tab.workspace_id) {
            tab.workspace_id = self.active_workspace_id.clone();
        }
        if self.active_workspace_id != tab.workspace_id {
            self.active_workspace_id = tab.workspace_id.clone();
            self.sync_scheduled_themes_if_changed();
            self.emit(
                "event:workspaces-updated",
                json!({
                    "workspaces": self.workspaces,
                    "activeWorkspaceId": self.active_workspace_id,
                }),
            );
        }

        if tab.is_private {
            let _ = self.ensure_private_web_context();
        }
        if let Some(cert) = detached.certificate {
            self.tab_certificates.insert(tab_id.clone(), cert);
        }
        if let Some(media) = detached.media_state {
            self.tab_media_states.insert(tab_id.clone(), media);
        }
        if detached.has_password_form {
            self.password_form_tabs.insert(tab_id.clone());
        }

        if tab.group_id.as_ref().is_some_and(|gid| {
            !self
                .tab_groups
                .iter()
                .any(|g| g.id == *gid && g.workspace_id == tab.workspace_id)
        }) {
            tab.group_id = None;
        }
        let now = now_millis();
        let was_suspended = tab.is_suspended;
        prepare_adopted_live_tab(&mut tab, now);
        self.reattach_adopted_webview(&tab_id, detached.webview, was_suspended, window);

        self.exit_html_fullscreen_if_active(window);
        self.overlay_cutouts
            .retain(|r| r.persistent || r.kind.as_deref() == Some("persistent"));
        self.overlay_interactive = false;
        self.emit("event:dismiss-overlays", json!({ "keepPersistent": true }));

        stamp_outgoing_active_tab(&mut self.tabs, self.active_tab_id.as_deref(), &tab_id, now);
        let insert_idx = compute_redock_insert_index(&self.tabs, &tab.workspace_id, insert_ratio);
        self.tabs.insert(insert_idx, tab);
        self.active_tab_id = Some(tab_id.clone());
        if !url.starts_with(aether_core::models::INTERNAL_PROTOCOL)
            && !self.tab_webviews.contains_key(&tab_id)
        {
            self.ensure_tab_webview(&tab_id, &url, window);
        }
        self.layout_webviews(window);
        self.apply_eco_throttle_all();
        self.sync_window_title(window);
        self.emit_tabs_now();
        self.emit_autofill_state_for_active_tab(false);
        self.persist_session();
    }

    fn reattach_adopted_webview(
        &mut self,
        tab_id: &str,
        webview: Option<wry::WebView>,
        was_suspended: bool,
        window: &Window,
    ) {
        if let Some(wv) = webview {
            self.tab_visual_state.remove(tab_id);
            let _ = webview2_hooks::reparent_tab_webview(&wv, window);
            crate::window_subclass::subclass_tab_webview_child(&wv, window);
            webview2_hooks::register_tab_window_id(tab_id, window.id());
            if was_suspended {
                webview2_hooks::resume_webview(&wv);
            }
            self.tab_webviews.insert(tab_id.to_string(), wv);
        }
    }
}
