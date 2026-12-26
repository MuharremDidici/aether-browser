//! Startup session restoration, initial URLs, and detached-window initialization.

use super::tab_ops::internal_page_default_title;
use super::{forgetful, BrowserEngine, DetachedWindowPayload};
use crate::webview2_hooks;
use aether_core::models::{
    now_millis, ClosedTabEntry, Tab, INTERNAL_NEW_TAB_URL, INTERNAL_PROTOCOL,
};
use serde_json::json;
use tao::window::Window;
use uuid::Uuid;

pub(crate) fn sanitize_zoom_factor(zoom: f64) -> f64 {
    if zoom.is_finite() {
        zoom.clamp(0.25, 3.0)
    } else {
        1.0
    }
}

pub(crate) fn filter_startup_urls(urls: &[String]) -> Vec<String> {
    urls.iter()
        .filter_map(|raw| crate::installer::resolve_startup_arg_to_url(raw))
        .collect()
}

impl BrowserEngine {
    pub fn restore_or_create_initial_tab(&mut self, window: &Window) {
        let (restore_session, saved_opt, forgetful_domains, homepage) = {
            let storage = self.storage_lock();
            let settings = storage.settings_ref();
            (
                settings.restore_session_on_startup,
                storage.session(),
                settings.shield.forgetful_domains.clone(),
                settings.homepage_url.clone(),
            )
        };

        if restore_session {
            if let Some(saved) = saved_opt {
                if !saved.tabs.is_empty() {
                    if !saved.workspaces.is_empty() {
                        self.tab_state.workspaces = saved.workspaces;
                    }
                    self.tab_state.tab_groups = saved.tab_groups;
                    if self
                        .tab_state
                        .workspaces
                        .iter()
                        .any(|w| w.id == saved.active_workspace_id)
                    {
                        self.tab_state.active_workspace_id = saved.active_workspace_id;
                    }
                    self.sync_scheduled_themes_if_changed();
                    for closed in saved.closed_tabs {
                        if !closed.is_private
                            && !closed.url.starts_with(INTERNAL_PROTOCOL)
                            && !forgetful::is_url_forgetful(&closed.url, &forgetful_domains)
                        {
                            self.tab_state.closed_tabs.push(ClosedTabEntry {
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
                    self.tab_state.closed_tabs.truncate(super::MAX_CLOSED_TABS);

                    let valid_ws: std::collections::HashSet<&str> = self
                        .tab_state
                        .workspaces
                        .iter()
                        .map(|w| w.id.as_str())
                        .collect();
                    let active_id_target = saved.active_tab_id;

                    let prepared_tabs: Vec<(String, aether_core::models::SavedTab)> = saved
                        .tabs
                        .into_iter()
                        .filter(|st| !forgetful::is_url_forgetful(&st.url, &forgetful_domains))
                        .map(|st| {
                            let id = if st.id.trim().is_empty() {
                                Uuid::new_v4().to_string()
                            } else {
                                st.id.clone()
                            };
                            (id, st)
                        })
                        .collect();

                    let chosen_active: Option<String> = active_id_target
                        .as_deref()
                        .and_then(|target| {
                            prepared_tabs
                                .iter()
                                .find(|(id, _)| id == target)
                                .map(|(id, _)| id.clone())
                        })
                        .or_else(|| prepared_tabs.first().map(|(id, _)| id.clone()));

                    for (id, st) in prepared_tabs {
                        let ws_id = if valid_ws.contains(st.workspace_id.as_str()) {
                            st.workspace_id
                        } else {
                            self.tab_state.active_workspace_id.clone()
                        };
                        let is_active = chosen_active.as_deref() == Some(id.as_str());
                        let title = if st.title.trim().is_empty() {
                            if st.url.starts_with(INTERNAL_PROTOCOL) {
                                internal_page_default_title(&st.url).into()
                            } else {
                                st.url.clone()
                            }
                        } else {
                            st.title
                        };
                        let is_internal = st.url.starts_with(INTERNAL_PROTOCOL);
                        let is_hibernated = !is_active && !is_internal;
                        self.tabs.push(Tab {
                            id,
                            title,
                            url: st.url,
                            favicon: st.favicon,
                            workspace_id: ws_id,
                            group_id: st.group_id,
                            is_pinned: st.is_pinned,
                            is_hibernated,
                            is_suspended: false,
                            is_audible: false,
                            is_muted: st.is_muted,
                            is_loading: false,
                            is_private: false,
                            is_pip: false,
                            can_go_back: false,
                            can_go_forward: false,
                            zoom_factor: sanitize_zoom_factor(st.zoom_factor),
                            scroll_y: st.scroll_y,
                            last_active_at: now_millis(),
                            memory_kb: 0,
                            cpu_percent: 0.0,
                            media_paused: false,
                            parent_tab_id: None,
                            blocked_count: None,
                            island_id: st.island_id,
                            thumbnail_url: None,
                            pin_tier: if st.pin_tier.trim().is_empty() {
                                if st.is_pinned {
                                    "workspace".into()
                                } else {
                                    "none".into()
                                }
                            } else {
                                st.pin_tier
                            },
                            essential_container_id: st.essential_container_id,
                            folder_id: st.folder_id,
                            last_touched_at: if st.last_touched_at > 0 {
                                st.last_touched_at
                            } else {
                                now_millis()
                            },
                        });
                    }

                    if !self.tabs.is_empty() {
                        if let Some(act_id) = chosen_active {
                            if let Some(t) = self.tabs.iter().find(|t| t.id == act_id).cloned() {
                                self.tab_state.active_tab_id = Some(t.id.clone());
                                self.tab_state.active_workspace_id = t.workspace_id.clone();
                                if !t.url.starts_with(INTERNAL_PROTOCOL) {
                                    self.ensure_tab_webview(&t.id, &t.url, window);
                                }
                            }
                        }
                        self.tab_state.split_view =
                            super::fullscreen_split::restore_validated_split_view(
                                &saved.split_view,
                                &self.tabs,
                            );
                        if self.tab_state.split_view.enabled {
                            let split_ids = self.split_pane_tab_ids();
                            for id in split_ids {
                                let url_opt =
                                    if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                                        t.is_hibernated = false;
                                        Some(t.url.clone())
                                    } else {
                                        None
                                    };
                                if let Some(url) = url_opt {
                                    if !url.starts_with(INTERNAL_PROTOCOL) {
                                        self.ensure_tab_webview(&id, &url, window);
                                    }
                                }
                            }
                        }
                        self.layout_webviews(window);
                        if self.tab_state.split_view.enabled {
                            self.emit("event:split-view-updated", json!(self.tab_state.split_view));
                        }
                        self.sync_window_title(window);
                        self.emit("event:groups-updated", json!(self.tab_state.tab_groups));
                        self.emit(
                            "event:workspaces-updated",
                            json!({
                                "workspaces": self.tab_state.workspaces,
                                "activeWorkspaceId": self.tab_state.active_workspace_id,
                            }),
                        );
                        self.emit_tabs_now();
                        return;
                    }
                }
            }
        }

        let start_url = if homepage.trim().is_empty() || homepage == INTERNAL_NEW_TAB_URL {
            INTERNAL_NEW_TAB_URL.to_string()
        } else {
            homepage
        };
        self.create_tab(Some(start_url), None, None, true, false, None, None, window);
    }

    pub fn open_startup_urls(&mut self, window: &Window, urls: &[String]) {
        for clean_url in filter_startup_urls(urls) {
            self.create_tab(Some(clean_url), None, None, true, false, None, None, window);
        }
    }

    pub fn init_detached_window_tab(&mut self, payload: &DetachedWindowPayload, window: &Window) {
        let pwa_match = payload.pwa_id.as_deref().and_then(|pid| {
            self.runtime
                .installed_pwas
                .lock()
                .ok()
                .and_then(|apps| apps.iter().find(|a| a.app_id == pid).cloned())
        });
        let preferred_ws = payload
            .workspace_id
            .as_deref()
            .or_else(|| pwa_match.as_ref().map(|a| a.workspace_id.as_str()));
        if let Some(ws_id) = preferred_ws {
            if self.tab_state.workspaces.iter().any(|w| w.id == ws_id) {
                self.tab_state.active_workspace_id = ws_id.to_string();
                self.sync_scheduled_themes_if_changed();
            }
        }
        let target_url = payload
            .url
            .clone()
            .filter(|u| !u.trim().is_empty())
            .or_else(|| pwa_match.as_ref().map(|a| a.start_url.clone()))
            .unwrap_or_else(|| INTERNAL_NEW_TAB_URL.to_string());
        let tab = self.create_tab(
            Some(target_url),
            Some(self.tab_state.active_workspace_id.clone()),
            None,
            true,
            false,
            payload.is_private,
            None,
            window,
        );
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab.id) {
            if let Some(title) = payload
                .title
                .as_deref()
                .or_else(|| pwa_match.as_ref().map(|a| a.name.as_str()))
            {
                if !title.trim().is_empty() {
                    t.title = title.to_string();
                }
            }
            if let Some(muted) = payload.is_muted {
                t.is_muted = muted;
            }
            if let Some(zoom) = payload.zoom_factor {
                t.zoom_factor = sanitize_zoom_factor(zoom);
            }
            if let Some(scroll_y) = payload.scroll_y {
                t.scroll_y = Some(scroll_y);
            }
        }
        if let Some(wv) = self.tab_state.tab_webviews.get(&tab.id) {
            if payload.is_muted == Some(true) {
                webview2_hooks::set_webview_muted(wv, true);
            }
            if let Some(zoom) = payload.zoom_factor {
                webview2_hooks::set_zoom_factor(wv, sanitize_zoom_factor(zoom));
            }
        }
        self.sync_window_title(window);
        self.emit_tabs_now();
    }
}

#[cfg(test)]
mod tests {
    use super::filter_startup_urls;

    #[test]
    fn filter_startup_urls_keeps_safe_urls_and_drops_dangerous_schemes() {
        let inputs = vec![
            "https://example.com/start".to_string(),
            "http://localhost:8080/app".to_string(),
            "aether://settings".to_string(),
            "javascript:alert(1)".to_string(),
            "data:text/html,<script>alert(1)</script>".to_string(),
            "vbscript:msgbox(1)".to_string(),
            "https://example.com/\nnewline".to_string(),
            "   ".to_string(),
        ];
        let filtered = filter_startup_urls(&inputs);
        assert_eq!(
            filtered,
            vec![
                "https://example.com/start".to_string(),
                "http://localhost:8080/app".to_string(),
                "aether://settings".to_string(),
            ]
        );
    }

    #[test]
    fn sanitize_zoom_factor_guards_non_finite_values_and_clamps_range() {
        assert_eq!(super::sanitize_zoom_factor(f64::NAN), 1.0);
        assert_eq!(super::sanitize_zoom_factor(f64::INFINITY), 1.0);
        assert_eq!(super::sanitize_zoom_factor(f64::NEG_INFINITY), 1.0);
        assert_eq!(super::sanitize_zoom_factor(0.1), 0.25);
        assert_eq!(super::sanitize_zoom_factor(5.0), 3.0);
        assert_eq!(super::sanitize_zoom_factor(1.25), 1.25);
    }
}
