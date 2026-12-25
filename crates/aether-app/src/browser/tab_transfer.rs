//! Live in-process tab tear-off (`detach_tab_to_window`) and redocking (`adopt_detached_live_tab`,
//! `adopt_redocked_live_tab`) using safe Win32 reparenting without offscreen parking.

use super::tab_ops::{
    compute_redock_insert_index, prepare_adopted_live_tab, select_next_tab_in_workspace,
    stamp_outgoing_active_tab,
};
use super::{get_cursor_screen_pos, BrowserEngine, DetachedLiveTab, TabNavStack, TabWebView};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::{now_millis, Workspace};
use serde_json::json;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use tao::window::Window;

const MAX_PENDING_TRANSFERRED_NAV_HISTORY: usize = 32;

static PENDING_TRANSFERRED_NAV_HISTORY: LazyLock<Mutex<HashMap<String, TabNavStack>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) fn stash_nav_history(tab_id: &str, stack: TabNavStack) {
    if let Ok(mut map) = PENDING_TRANSFERRED_NAV_HISTORY.lock() {
        if map.len() >= MAX_PENDING_TRANSFERRED_NAV_HISTORY && !map.contains_key(tab_id) {
            if let Some(evict_key) = map.keys().next().cloned() {
                map.remove(&evict_key);
            }
        }
        map.insert(tab_id.to_string(), stack);
    }
}

pub(crate) fn take_nav_history(tab_id: &str) -> Option<TabNavStack> {
    PENDING_TRANSFERRED_NAV_HISTORY
        .lock()
        .ok()
        .and_then(|mut map| map.remove(tab_id))
}

pub(crate) fn detached_webview_matches_env(
    wv_is_tunneled: bool,
    wv_is_private: bool,
    src_proxy_port: u16,
    want_tunneled: bool,
    target_port: u16,
    want_private: bool,
) -> bool {
    wv_is_tunneled == want_tunneled
        && !(want_tunneled && src_proxy_port != 0 && src_proxy_port != target_port)
        && wv_is_private == want_private
}

pub(crate) fn validate_redock_isolation(parity_mismatch: bool) -> Result<(), String> {
    if parity_mismatch {
        Err(
            "Cannot redock tab across mismatched private/public workspace isolation boundaries"
                .to_string(),
        )
    } else {
        Ok(())
    }
}

pub(crate) fn resolve_redock_workspace_and_parity(
    workspaces: &[Workspace],
    active_workspace_id: &str,
    tab_workspace_id: &str,
    tab_is_private: bool,
) -> (String, bool, bool) {
    let target_ws_id = if workspaces.iter().any(|w| w.id == tab_workspace_id) {
        tab_workspace_id.to_string()
    } else {
        workspaces
            .iter()
            .find(|w| w.id == active_workspace_id && w.is_private == tab_is_private)
            .or_else(|| workspaces.iter().find(|w| w.is_private == tab_is_private))
            .map(|w| w.id.clone())
            .unwrap_or_else(|| active_workspace_id.to_string())
    };
    let target_is_private = workspaces
        .iter()
        .find(|w| w.id == target_ws_id)
        .map(|w| w.is_private)
        .unwrap_or(false);
    let parity_mismatch = target_is_private != tab_is_private;
    (target_ws_id, target_is_private, parity_mismatch)
}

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
        if self.tab_state.active_tab_id.as_deref() == Some(tab_id) {
            self.exit_html_fullscreen_if_active(window);
        }
        webview2_hooks::cancel_pending_permissions_for_tab(tab_id);
        self.tab_state.pending_suspend_tabs.remove(tab_id);
        self.tab_state.tab_visual_state.remove(tab_id);
        self.security.pending_allowed_local_files.remove(tab_id);
        let proxy_port = self
            .tab_state
            .tab_env_proxy_ports
            .remove(tab_id)
            .unwrap_or(0);
        self.tab_state.pending_env_migration_tabs.remove(tab_id);
        self.tab_state.last_thumbnail_capture.remove(tab_id);
        self.tab_state
            .tab_activation_history
            .retain(|id| id != tab_id);
        crate::assets::remove_tab_thumbnail(tab_id);
        super::layout_chrome::remove_tab_logical_bounds(tab_id);
        if let Some(stack) = self.tab_state.tab_nav_history.remove(tab_id) {
            stash_nav_history(tab_id, stack);
        }
        self.on_tab_closed_cancel_translate(tab_id);
        super::ipc_tabs::clear_selection_cancel_flag(tab_id);
        crate::webview2_hooks::navigation_gate::prune_bounce_tab(tab_id);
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
                super::ipc_media_ai::clear_ai_attachments(&job.ipc_id);
                let _ = super::ipc_media_ai::discard_multi_tab_collector(&job.ipc_id);
                let _ = super::ipc_media_ai::take_streaming_ipc_id(&job.ipc_id);
                let _ = super::ipc_media_ai::take_strict_isolation_ipc_id(&job.ipc_id);
                self.session.active_ai_requests.remove(&job.request_id);
                let _ = self.proxy.send_event(crate::events::UserEvent::ResolveIpc {
                    id: job.ipc_id,
                    ok: false,
                    payload: json!("Tab transferred to another window before AI request completed"),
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

        let webview = self.tab_state.tab_webviews.remove(tab_id);
        let certificate = self.security.tab_certificates.remove(tab_id);
        let media_state = self.tab_state.tab_media_states.remove(tab_id);
        let has_password_form = self.vault_ui.password_form_tabs.remove(tab_id);
        let removed = self.tabs.remove(idx);

        self.handle_removed_tabs_in_split(&[tab_id]);

        if self.tab_state.active_tab_id.as_deref() == Some(tab_id) {
            let target_ws = removed.workspace_id.clone();
            if let Some(next) = select_next_tab_in_workspace(&self.tabs, idx, &target_ws) {
                self.activate_tab(&next, window);
            } else if allow_last_tab && self.tabs.is_empty() {
                self.tab_state.active_tab_id = None;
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
            self.refresh_after_tab_extracted(window);
        }

        Some(DetachedLiveTab {
            tab: removed,
            webview,
            certificate,
            media_state,
            has_password_form,
            proxy_port,
            workspaces: self.tab_state.workspaces.clone(),
            insets: self.insets,
        })
    }

    pub fn refresh_after_tab_extracted(&mut self, window: &Window) {
        self.layout_webviews(window);
        self.apply_eco_throttle_all();
        self.sync_window_title(window);
        self.emit_tabs_now();
        self.persist_session();
        self.wipe_private_context_if_empty();
    }

    pub fn adopt_detached_live_tab(&mut self, detached: DetachedLiveTab, window: &Window) {
        let mut tab = detached.tab;
        let tab_id = tab.id.clone();
        let url = tab.url.clone();

        self.tab_state.workspaces = detached.workspaces;
        if detached.insets.top > 0 {
            self.insets = detached.insets;
        }
        self.tab_state.active_workspace_id = tab.workspace_id.clone();
        self.sync_scheduled_themes_if_changed();
        self.emit(
            "event:workspaces-updated",
            json!({
                "workspaces": self.tab_state.workspaces,
                "activeWorkspaceId": self.tab_state.active_workspace_id,
            }),
        );

        let (want_tunneled, target_port, tor_ephemeral) = self.current_tunnel_env_target();
        self.tab_state.tab_env_proxy_ports.remove(&tab_id);
        let src_proxy_port = detached.proxy_port;
        let mut adopted_wv = detached.webview;
        if adopted_wv.as_ref().is_some_and(|wv| {
            !detached_webview_matches_env(
                wv.is_tunneled(),
                wv.is_private(),
                src_proxy_port,
                want_tunneled,
                target_port,
                tab.is_private || tor_ephemeral,
            )
        }) {
            drop(adopted_wv.take());
        }
        if let Some(cert) = detached.certificate {
            self.security.tab_certificates.insert(tab_id.clone(), cert);
        }
        if let Some(media) = detached.media_state {
            self.tab_state
                .tab_media_states
                .insert(tab_id.clone(), media);
        }
        if detached.has_password_form {
            self.vault_ui.password_form_tabs.insert(tab_id.clone());
        }
        if let Some(stack) = take_nav_history(&tab_id) {
            self.tab_state.tab_nav_history.insert(tab_id.clone(), stack);
        }

        if tab.group_id.as_ref().is_some_and(|gid| {
            !self
                .tab_state
                .tab_groups
                .iter()
                .any(|g| g.id == *gid && g.workspace_id == tab.workspace_id)
        }) {
            tab.group_id = None;
        }
        let was_suspended = tab.is_suspended;
        prepare_adopted_live_tab(&mut tab, now_millis());
        self.reattach_adopted_webview(&tab_id, adopted_wv, was_suspended, target_port, window);

        self.tabs.push(tab);
        webview2_hooks::register_tab_workspace_id(&tab_id, &self.tab_state.active_workspace_id);
        if aether_shield::is_safe_local_file_url(&url) {
            webview2_hooks::set_allowed_local_file_for_tab(&tab_id, Some(url.clone()));
        }
        self.tab_state.active_tab_id = Some(tab_id.clone());
        if !url.starts_with(aether_core::models::INTERNAL_PROTOCOL)
            && !self.tab_state.tab_webviews.contains_key(&tab_id)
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
    ) -> Result<(), (String, Box<DetachedLiveTab>)> {
        let mut tab = detached.tab;
        let tab_id = tab.id.clone();
        let url = tab.url.clone();

        let (chosen_ws, effective_private, parity_mismatch) = resolve_redock_workspace_and_parity(
            &self.tab_state.workspaces,
            &self.tab_state.active_workspace_id,
            &tab.workspace_id,
            tab.is_private,
        );
        if let Err(err) = validate_redock_isolation(parity_mismatch) {
            // Never downgrade a private tab into a public workspace (or vice versa).
            return Err((
                err,
                Box::new(DetachedLiveTab {
                    tab,
                    webview: detached.webview,
                    certificate: detached.certificate,
                    media_state: detached.media_state,
                    has_password_form: detached.has_password_form,
                    proxy_port: detached.proxy_port,
                    workspaces: detached.workspaces,
                    insets: detached.insets,
                }),
            ));
        }
        tab.workspace_id = chosen_ws;
        tab.is_private = effective_private;
        if self.tab_state.active_workspace_id != tab.workspace_id {
            self.tab_state.active_workspace_id = tab.workspace_id.clone();
            self.sync_scheduled_themes_if_changed();
            self.emit(
                "event:workspaces-updated",
                json!({
                    "workspaces": self.tab_state.workspaces,
                    "activeWorkspaceId": self.tab_state.active_workspace_id,
                }),
            );
        }

        let mut webview = detached.webview;
        let (want_tunneled, target_port, tor_ephemeral) = self.current_tunnel_env_target();
        self.tab_state.tab_env_proxy_ports.remove(&tab_id);
        let src_proxy_port = detached.proxy_port;
        if webview.as_ref().is_some_and(|wv| {
            !detached_webview_matches_env(
                wv.is_tunneled(),
                wv.is_private(),
                src_proxy_port,
                want_tunneled,
                target_port,
                tab.is_private || tor_ephemeral,
            )
        }) {
            // Drop mismatched-container WebView so ensure_tab_webview creates a fresh WebView
            // in the target workspace/private/tunnel profile.
            drop(webview.take());
        }
        if let Some(cert) = detached.certificate {
            self.security.tab_certificates.insert(tab_id.clone(), cert);
        }
        if let Some(media) = detached.media_state {
            self.tab_state
                .tab_media_states
                .insert(tab_id.clone(), media);
        }
        if detached.has_password_form {
            self.vault_ui.password_form_tabs.insert(tab_id.clone());
        }
        if let Some(stack) = take_nav_history(&tab_id) {
            self.tab_state.tab_nav_history.insert(tab_id.clone(), stack);
        }

        if tab.group_id.as_ref().is_some_and(|gid| {
            !self
                .tab_state
                .tab_groups
                .iter()
                .any(|g| g.id == *gid && g.workspace_id == tab.workspace_id)
        }) {
            tab.group_id = None;
        }
        let now = now_millis();
        let was_suspended = tab.is_suspended;
        prepare_adopted_live_tab(&mut tab, now);
        self.reattach_adopted_webview(&tab_id, webview, was_suspended, target_port, window);

        self.exit_html_fullscreen_if_active(window);
        self.chrome
            .overlay_cutouts
            .retain(|r| r.persistent || r.kind.as_deref() == Some("persistent"));
        self.overlay_interactive = false;
        self.emit("event:dismiss-overlays", json!({ "keepPersistent": true }));

        stamp_outgoing_active_tab(
            &mut self.tabs,
            self.tab_state.active_tab_id.as_deref(),
            &tab_id,
            now,
        );
        let insert_idx = compute_redock_insert_index(&self.tabs, &tab.workspace_id, insert_ratio);
        webview2_hooks::register_tab_workspace_id(&tab_id, &tab.workspace_id);
        if aether_shield::is_safe_local_file_url(&url) {
            webview2_hooks::set_allowed_local_file_for_tab(&tab_id, Some(url.clone()));
        }
        self.tabs.insert(insert_idx, tab);
        self.tab_state.active_tab_id = Some(tab_id.clone());
        if !url.starts_with(aether_core::models::INTERNAL_PROTOCOL)
            && !self.tab_state.tab_webviews.contains_key(&tab_id)
        {
            self.ensure_tab_webview(&tab_id, &url, window);
        }
        self.layout_webviews(window);
        self.apply_eco_throttle_all();
        self.sync_window_title(window);
        self.emit_tabs_now();
        self.emit_autofill_state_for_active_tab(false);
        self.persist_session();
        Ok(())
    }

    fn reattach_adopted_webview(
        &mut self,
        tab_id: &str,
        webview: Option<TabWebView>,
        was_suspended: bool,
        proxy_port: u16,
        window: &Window,
    ) {
        if let Some(wv) = webview {
            self.tab_state.tab_visual_state.remove(tab_id);
            let _ = wv.set_visible(false);
            if let Err(err) = webview2_hooks::reparent_tab_webview(&wv, window) {
                eprintln!(
                    "[aether-tab-transfer] reparent_tab_webview failed for {tab_id}: {err}; recreating WebView"
                );
                webview2_hooks::invalidate_webview_region_cache(&wv);
                webview2_hooks::security_cert::clear_tab_cert_scope(tab_id);
                webview2_hooks::cleanup_tab_hooks(tab_id);
                webview2_hooks::close_webview(&wv);
                drop(wv);
                return;
            }
            crate::window_subclass::subclass_tab_webview_child(&wv, window);
            webview2_hooks::register_tab_window_id(tab_id, window.id());
            if was_suspended {
                webview2_hooks::resume_webview(&wv);
            }
            let effective_port = if wv.is_tunneled() { proxy_port } else { 0 };
            self.tab_state
                .tab_env_proxy_ports
                .insert(tab_id.to_string(), effective_port);
            self.tab_state.tab_webviews.insert(tab_id.to_string(), wv);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        resolve_redock_workspace_and_parity, stash_nav_history, take_nav_history, TabNavStack,
    };
    use aether_core::models::Workspace;

    fn test_ws(id: &str, is_private: bool) -> Workspace {
        Workspace {
            id: id.into(),
            name: id.into(),
            icon: "globe".into(),
            color: "#333333".into(),
            partition: if is_private {
                "private:ephemeral".into()
            } else {
                format!("persist:{id}")
            },
            is_private,
            strict_isolation: false,
            theme_override: None,
            accent_override: None,
            route_mode: "direct".into(),
            locked_by_biometric: false,
            biometric_auto_lock_minutes: 0,
            biometric_lock_on_blur: false,
            external_agent_policy: "read-only".into(),
            routing_rules: Vec::new(),
        }
    }

    #[test]
    fn resolve_redock_workspace_and_parity_preserves_isolation() {
        let workspaces = vec![test_ws("ws-default", false), test_ws("ws-priv", true)];

        assert_eq!(
            resolve_redock_workspace_and_parity(&workspaces, "ws-default", "ws-priv", true),
            ("ws-priv".to_string(), true, false)
        );
        // Missing source private workspace falls back to existing private workspace cleanly
        assert_eq!(
            resolve_redock_workspace_and_parity(&workspaces, "ws-default", "ws-missing", true),
            ("ws-priv".to_string(), true, false)
        );
        // If no matching-privacy workspace exists, parity_mismatch is flagged accurately
        // and redock isolation strictly rejects downgrading the private tab to public.
        let public_only = vec![test_ws("ws-default", false)];
        let (_, _, mismatch) =
            resolve_redock_workspace_and_parity(&public_only, "ws-default", "ws-missing", true);
        assert!(mismatch);
        assert!(super::validate_redock_isolation(mismatch).is_err());
        assert!(super::validate_redock_isolation(false).is_ok());
    }

    #[test]
    fn detached_webview_matches_env_checks_source_proxy_port() {
        assert!(super::detached_webview_matches_env(
            true, false, 18080, true, 18080, false
        ));
        assert!(!super::detached_webview_matches_env(
            true, false, 18080, true, 19090, false
        ));
        assert!(!super::detached_webview_matches_env(
            true, false, 18080, false, 0, false
        ));
        assert!(!super::detached_webview_matches_env(
            false, true, 0, false, 0, false
        ));
        assert!(super::detached_webview_matches_env(
            false, false, 0, false, 0, false
        ));
    }

    #[test]
    fn nav_history_stash_roundtrips_and_consumes_once() {
        let id = format!("tab-nav-{}", uuid::Uuid::new_v4());
        stash_nav_history(
            &id,
            TabNavStack {
                entries: vec![
                    aether_core::models::HistoryEntry {
                        id: "1".into(),
                        url: "https://a.example".into(),
                        title: "A".into(),
                        favicon: None,
                        visit_count: 1,
                        last_visited_at: 10,
                        workspace_id: None,
                    },
                    aether_core::models::HistoryEntry {
                        id: "2".into(),
                        url: "https://b.example".into(),
                        title: "B".into(),
                        favicon: None,
                        visit_count: 1,
                        last_visited_at: 20,
                        workspace_id: None,
                    },
                ],
                cursor: Some(1),
                next_seq: 3,
            },
        );
        let taken = take_nav_history(&id).expect("nav history should be stashed");
        assert_eq!(taken.entries.len(), 2);
        assert_eq!(taken.cursor, Some(1));
        assert!(take_nav_history(&id).is_none());
    }
}
