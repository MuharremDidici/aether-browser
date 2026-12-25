//! WebView2 tab event callbacks, status/find notifications, and bootstrap snapshot assembly.

use super::super::forgetful::is_url_forgetful;
use super::super::{extract_origin_strict, BrowserEngine};
use super::helpers::PENDING_HISTORY_TABS;
use crate::webview2_hooks;
use aether_core::models::{now_millis, INTERNAL_PROTOCOL};
use serde_json::{json, Value};
use tao::window::Window;

impl BrowserEngine {
    // --- Event Callbacks from WebView2 ---
    pub fn on_tab_title_changed(&mut self, tab_id: &str, title: String, window: &Window) {
        let is_forgetful = {
            let storage = self.storage_lock();
            self.tabs
                .iter()
                .find(|t| t.id == tab_id)
                .map(|t| is_url_forgetful(&t.url, &storage.settings_ref().shield.forgetful_domains))
                .unwrap_or(false)
        };
        let mut updated_info: Option<(String, Option<String>, String, bool)> = None;
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.title = title.clone();
            let favicon = if tab.favicon.is_empty() {
                None
            } else {
                Some(tab.favicon.clone())
            };
            updated_info = Some((
                tab.url.clone(),
                favicon,
                tab.workspace_id.clone(),
                tab.is_private,
            ));
        }
        if let Some((url, favicon, ws_id, is_private)) = updated_info {
            if !is_private && !is_forgetful {
                if let Some(stack) = self.tab_state.tab_nav_history.get_mut(tab_id) {
                    stack.update_current_meta(&url, Some(&title), favicon.as_deref());
                }
                let had_pending = PENDING_HISTORY_TABS.with(|cell| {
                    let mut map = cell.borrow_mut();
                    if map.get(tab_id).map(String::as_str) == Some(url.as_str()) {
                        map.remove(tab_id);
                        true
                    } else {
                        false
                    }
                });
                let mut storage = self.storage_lock();
                if had_pending {
                    storage.record_history(&url, &title, favicon, Some(ws_id));
                } else {
                    storage.record_history_title_update(&url, &title, favicon, Some(ws_id));
                }
            }
            if self.tab_state.active_tab_id.as_deref() == Some(tab_id) {
                self.sync_window_title(window);
            }
            self.emit_tabs_throttled();
        }
    }

    pub fn on_tab_navigated(&mut self, tab_id: &str, url: String, window: &Window) {
        if !webview2_hooks::navigation_gate::is_file_scheme_uri(&url)
            && !url.is_empty()
            && !url.eq_ignore_ascii_case("about:blank")
        {
            self.security.pending_allowed_local_files.remove(tab_id);
            webview2_hooks::reset_allowed_local_file_for_tab(tab_id);
        }
        let old_url = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.url.clone());
        let new_origin = extract_origin_strict(&url);
        let origin_changed = url.starts_with(INTERNAL_PROTOCOL)
            || old_url.as_deref().and_then(extract_origin_strict).as_ref() != new_origin.as_ref();
        if origin_changed {
            self.vault_ui.password_form_tabs.remove(tab_id);
        }
        if let Some(ref p) = self.vault_ui.pending_password_prompt {
            if p.tab_id == tab_id {
                let clear_prompt = url.starts_with(INTERNAL_PROTOCOL)
                    || new_origin
                        .as_deref()
                        .map(|no| !aether_vault::origins_match(&p.origin, no))
                        .unwrap_or(true);
                if clear_prompt {
                    self.clear_pending_password_prompt();
                }
            }
        }
        if let Some(ref old) = old_url {
            self.maybe_burn_origin_on_leave(tab_id, old, &url);
            if extract_origin_strict(old) != new_origin {
                self.security.tab_certificates.remove(tab_id);
            }
            if old.split('#').next() != url.split('#').next() {
                self.tab_state.tab_media_states.remove(tab_id);
            }
        }
        let internal_changed = old_url
            .as_deref()
            .map(|old| old.starts_with(INTERNAL_PROTOCOL) != url.starts_with(INTERNAL_PROTOCOL))
            .unwrap_or(false);
        let is_forgetful = {
            let storage = self.storage_lock();
            is_url_forgetful(&url, &storage.settings_ref().shield.forgetful_domains)
        };
        let is_internal = url.starts_with(INTERNAL_PROTOCOL);
        let persisted_origin_zoom = if is_internal {
            None
        } else {
            new_origin
                .as_deref()
                .and_then(|o| self.runtime.get_origin_zoom(o))
        };
        let default_zoom_factor = self.storage_lock().settings_ref().default_zoom_factor;
        let mut base_url_changed = false;
        let mut tab_is_private = None;
        let mut applied_zoom: Option<f64> = None;
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            base_url_changed = tab.url.split('#').next() != url.split('#').next();
            if base_url_changed {
                tab.scroll_y = None;
                tab.media_paused = false;
                tab.is_pip = false;
            }
            if origin_changed {
                tab.favicon.clear();
                if tab.url != url {
                    tab.title = url.clone();
                }
            }
            tab.url = url.clone();
            let desired_zoom = super::super::tab_health::resolve_navigation_zoom_with_default(
                origin_changed,
                is_internal,
                tab.zoom_factor,
                persisted_origin_zoom,
                !tab.is_private && !is_forgetful,
                default_zoom_factor,
            );
            tab.zoom_factor = desired_zoom;
            if (desired_zoom - 1.0).abs() > 0.005 {
                if tab.is_loading {
                    super::super::tab_health::arm_reload_zoom_guard(tab_id, desired_zoom);
                } else {
                    super::super::tab_health::arm_reload_zoom_guard_settle(tab_id, desired_zoom);
                }
            } else {
                super::super::tab_health::clear_reload_zoom_guard(tab_id);
            }
            applied_zoom = Some(desired_zoom);
            tab_is_private = Some(tab.is_private);
        }
        if let Some(desired_zoom) = applied_zoom.filter(|_| !is_internal) {
            if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
                webview2_hooks::set_zoom_factor(wv, desired_zoom);
            }
        }
        if let Some(is_private) = tab_is_private {
            if !is_private && !is_forgetful && !url.starts_with(INTERNAL_PROTOCOL) {
                let (title_for_nav, ws_for_nav) = self
                    .tabs
                    .iter()
                    .find(|t| t.id == tab_id)
                    .map(|t| (t.title.clone(), t.workspace_id.clone()))
                    .unwrap_or_else(|| (url.clone(), self.tab_state.active_workspace_id.clone()));
                let stack = self
                    .tab_state
                    .tab_nav_history
                    .entry(tab_id.to_string())
                    .or_default();
                let ts = now_millis();
                stack.record_navigation(tab_id, url.clone(), title_for_nav, Some(ws_for_nav), ts);
                PENDING_HISTORY_TABS.with(|cell| {
                    cell.borrow_mut().insert(tab_id.to_string(), url.clone());
                });
            } else {
                PENDING_HISTORY_TABS.with(|cell| {
                    cell.borrow_mut().remove(tab_id);
                });
            }
            if internal_changed {
                self.layout_webviews(window);
            }
            self.sync_telemetry_active();
            self.emit_tabs_now();
            if base_url_changed {
                self.on_tab_navigated_reset_translate(tab_id, &url);
            }
            if self.tab_state.active_tab_id.as_deref() == Some(tab_id) {
                self.emit("event:status-bar-text", json!({ "text": "" }));
                self.emit_autofill_state_for_active_tab(false);
            }
            self.persist_session();
        }
    }

    pub fn on_tab_scroll_y_changed(&mut self, tab_id: &str, scroll_y: u32) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            if tab.scroll_y != Some(scroll_y) {
                tab.scroll_y = Some(scroll_y);
                self.persist_session();
            }
        }
        self.maybe_rescan_translated_tab_on_scroll(tab_id);
    }

    pub fn on_tab_loading_changed(&mut self, tab_id: &str, loading: bool, window: &Window) {
        let mut flush_info: Option<(String, String, Option<String>, String)> = None;
        let mut reapply_zoom: Option<f64> = None;
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.is_loading = loading;
            if loading {
                if (tab.zoom_factor - 1.0).abs() > 0.005 {
                    super::super::tab_health::arm_reload_zoom_guard(tab_id, tab.zoom_factor);
                }
            } else {
                let finished_zoom =
                    super::super::tab_health::normalize_zoom_factor(tab.zoom_factor);
                if (finished_zoom - 1.0).abs() > 0.005 {
                    super::super::tab_health::arm_reload_zoom_guard_settle(tab_id, finished_zoom);
                } else {
                    super::super::tab_health::clear_reload_zoom_guard(tab_id);
                }
                reapply_zoom = Some(finished_zoom);
            }
            if !loading && !tab.is_private {
                let favicon = if tab.favicon.is_empty() {
                    None
                } else {
                    Some(tab.favicon.clone())
                };
                flush_info = Some((
                    tab.url.clone(),
                    tab.title.clone(),
                    favicon,
                    tab.workspace_id.clone(),
                ));
            }
            self.emit_tabs_now();
        }
        if let Some(zoom) = reapply_zoom {
            if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
                webview2_hooks::set_zoom_factor(wv, zoom);
            }
        }
        if let Some((url, title, favicon, ws_id)) = flush_info {
            let should_flush = PENDING_HISTORY_TABS.with(|cell| {
                let mut map = cell.borrow_mut();
                if map.get(tab_id).map(String::as_str) == Some(url.as_str()) {
                    map.remove(tab_id);
                    true
                } else {
                    false
                }
            });
            if should_flush {
                let mut storage = self.storage_lock();
                let is_forgetful =
                    is_url_forgetful(&url, &storage.settings_ref().shield.forgetful_domains);
                if !is_forgetful {
                    storage.record_history(&url, &title, favicon, Some(ws_id));
                }
            }
        }
        if !loading {
            if let Some(ws_id) = self
                .tabs
                .iter()
                .find(|t| t.id == tab_id)
                .map(|t| t.workspace_id.clone())
            {
                let effective_theme = self.effective_theme_for_workspace(&ws_id);
                let lang = self.storage_lock().settings_ref().language.clone();
                let locale = crate::locale_strings::LocaleStrings::for_language(&lang);
                if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
                    webview2_hooks::update_selection_toolbar_theme(wv, tab_id, &effective_theme);
                    webview2_hooks::update_selection_toolbar_locale(wv, tab_id, &locale);
                }
            }
            self.refresh_tab_pid_cache();
            self.on_work_tab_load_ready(tab_id, None);
            self.warm_spare_tab_if_idle(window);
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
        let mut history_update: Option<(String, String, String, bool)> = None;
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            if tab.favicon != favicon {
                tab.favicon = favicon.clone();
                history_update = Some((
                    tab.url.clone(),
                    tab.title.clone(),
                    tab.workspace_id.clone(),
                    tab.is_private,
                ));
                self.emit_tabs_throttled();
            }
        }
        if let Some((url, title, ws_id, is_private)) = history_update {
            let pending = PENDING_HISTORY_TABS
                .with(|cell| cell.borrow().get(tab_id).map(String::as_str) == Some(url.as_str()));
            if !is_private && !pending && !favicon.is_empty() {
                if let Some(stack) = self.tab_state.tab_nav_history.get_mut(tab_id) {
                    stack.update_current_meta(&url, None, Some(&favicon));
                }
                let mut storage = self.storage_lock();
                let is_forgetful =
                    is_url_forgetful(&url, &storage.settings_ref().shield.forgetful_domains);
                if !is_forgetful {
                    storage.record_history_title_update(&url, &title, Some(favicon), Some(ws_id));
                }
            }
        }
    }

    pub fn on_tab_audible_changed(&mut self, tab_id: &str, is_audible: bool) {
        let mut changed = false;
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            if tab.is_audible != is_audible {
                tab.is_audible = is_audible;
                if is_audible {
                    tab.media_paused = false;
                }
                changed = true;
            }
        }
        if changed {
            if is_audible {
                self.tab_state.pending_suspend_tabs.remove(tab_id);
                self.resume_suspended_tab_if_needed(tab_id);
                if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
                    let _ = webview2_hooks::set_memory_usage_target_low(wv, false);
                    let policy = self.hibernation_lock().policy();
                    webview2_hooks::apply_background_eco_throttle(
                        wv,
                        false,
                        false,
                        policy.background_frame_rate,
                    );
                }
                if let Some(state) = self.tab_state.tab_visual_state.get_mut(tab_id) {
                    state.low_memory = false;
                }
            } else {
                self.apply_eco_throttle_for_tab(tab_id);
            }
            self.emit_tabs_now();
        }
    }

    pub fn on_status_bar_text(&mut self, tab_id: &str, text: String) {
        if self.tab_state.active_tab_id.as_deref() == Some(tab_id) {
            self.emit("event:status-bar-text", json!({ "text": text }));
        }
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

    /// Builds the optional cold-start `bootstrap` bundle attached to `app:get-snapshot`,
    /// matching the exact payload shapes of each individual IPC channel.
    pub(crate) fn build_bootstrap_bundle(&mut self) -> Value {
        let (bookmarks, boosts) = {
            let storage = self.storage_lock();
            (storage.list_bookmarks(), storage.list_boost_configs())
        };
        let tunnel = self.tunnel_status_payload();
        let sidebar = self.sidebar_state_payload();
        let vault_status = self.vault_status_payload();
        let installed_pwas = self
            .runtime
            .installed_pwas
            .lock()
            .map(|p| p.clone())
            .unwrap_or_default();
        let downloads_snap = self
            .runtime
            .shared_downloads
            .lock()
            .map(|d| d.clone())
            .unwrap_or_default();
        json!({
            "bookmarks": bookmarks,
            "downloads": downloads_snap,
            "boosts": boosts,
            "updater": self.session.update_state,
            "tunnel": tunnel,
            "extensions": self.runtime.get_extensions(),
            "profiles": self.runtime.get_profiles(),
            "sidebar": sidebar,
            "vaultStatus": vault_status,
            "installedPwas": installed_pwas,
            "tabFolders": self.runtime.folders_with_live_items_json(),
        })
    }

    pub(super) fn private_workspace_id(&self) -> String {
        self.tab_state
            .workspaces
            .iter()
            .find(|w| w.is_private)
            .map(|w| w.id.clone())
            .unwrap_or_else(|| "ws-private".to_string())
    }
}
