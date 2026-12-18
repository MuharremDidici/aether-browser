use super::forgetful::is_url_forgetful;
use super::{
    arg_str, extract_origin_strict, BrowserEngine, IpcMessage, IpcReply, MAX_SELECTION_TEXT_LEN,
    SELECTION_OPEN_COOLDOWN,
};
use crate::events::UserEvent;
use crate::translator;
use crate::webview2_hooks;
use aether_core::models::{now_millis, ScreenshotClip, SplitViewState, INTERNAL_PROTOCOL};
use aether_core::omnibox::resolve_omnibox_input_with_custom;
use base64::Engine as _;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;
use tao::window::Window;

thread_local! {
    /// Tabs awaiting a title update after navigation so history records the new page title/favicon.
    static PENDING_HISTORY_TABS: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

pub(super) fn clear_pending_history_tab(tab_id: &str) {
    PENDING_HISTORY_TABS.with(|cell| {
        cell.borrow_mut().remove(tab_id);
    });
}

/// Parses `(tab_id, mode, clip)` for `tab:capture-screenshot` and `screenshot:capture` across all IPC arg shapes.
pub(crate) fn parse_screenshot_request(
    args: &[Value],
    active_tab_id: Option<&str>,
) -> (String, String, Option<ScreenshotClip>) {
    let default_id = || active_tab_id.unwrap_or_default().to_string();
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        let id = obj
            .get("tabId")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(default_id);
        let mode = obj
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or("visible")
            .to_string();
        let clip = obj
            .get("clip")
            .and_then(|v| serde_json::from_value::<ScreenshotClip>(v.clone()).ok());
        return (id, mode, clip);
    }

    let first_str = args.first().and_then(|v| v.as_str()).unwrap_or("");
    if matches!(first_str, "visible" | "full" | "region") {
        let clip = args
            .get(1)
            .and_then(|v| serde_json::from_value::<ScreenshotClip>(v.clone()).ok());
        return (default_id(), first_str.to_string(), clip);
    }

    let id = if first_str.is_empty() {
        default_id()
    } else {
        first_str.to_string()
    };
    let mode = args
        .get(1)
        .and_then(|v| v.as_str())
        .unwrap_or("visible")
        .to_string();
    let clip = args
        .get(2)
        .and_then(|v| serde_json::from_value::<ScreenshotClip>(v.clone()).ok());
    (id, mode, clip)
}

pub(crate) fn build_cdp_screenshot_payload(
    mode: &str,
    file_prefix: &str,
    bytes_opt: Option<Vec<u8>>,
    save_to_disk: bool,
) -> Value {
    match bytes_opt {
        Some(bytes) if !bytes.is_empty() => {
            let (width, height) = webview2_hooks::parse_png_dimensions(&bytes).unwrap_or((0, 0));
            let saved_path = if save_to_disk {
                let dir = dirs::picture_dir()
                    .or_else(dirs::download_dir)
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join("AetherBrowser");
                let _ = std::fs::create_dir_all(&dir);
                let file_path = dir.join(format!("{file_prefix}-{}.png", now_millis()));
                let _ = std::fs::write(&file_path, &bytes);
                file_path.to_string_lossy().to_string()
            } else {
                String::new()
            };
            let data_url = format!(
                "data:image/png;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(&bytes)
            );
            json!({
                "ok": true,
                "savedPath": saved_path,
                "path": saved_path,
                "savedToDisk": save_to_disk,
                "dataUrl": data_url,
                "mode": mode,
                "width": width,
                "height": height,
            })
        }
        _ => Value::Null,
    }
}

pub fn toggle_pin_and_reposition(
    tabs: &mut Vec<aether_core::models::Tab>,
    tab_id: &str,
) -> Option<aether_core::models::Tab> {
    let idx = tabs.iter().position(|t| t.id == tab_id)?;
    let mut tab = tabs.remove(idx);
    tab.is_pinned = !tab.is_pinned;
    let ws = tab.workspace_id.clone();

    let mut last_ws_pinned = None;
    let mut first_ws_unpinned = None;
    for (i, t) in tabs.iter().enumerate() {
        if t.workspace_id == ws {
            if t.is_pinned {
                last_ws_pinned = Some(i);
            } else if first_ws_unpinned.is_none() {
                first_ws_unpinned = Some(i);
            }
        }
    }
    let insert_idx = last_ws_pinned
        .map(|i| i + 1)
        .or(first_ws_unpinned)
        .unwrap_or(tabs.len());
    tabs.insert(insert_idx, tab.clone());
    Some(tab)
}

pub fn reorder_tab_in_list(
    tabs: &mut Vec<aether_core::models::Tab>,
    from_id: &str,
    to_id_or_idx: Result<&str, usize>,
    place_after: bool,
) -> bool {
    let Some(from_idx) = tabs.iter().position(|t| t.id == from_id) else {
        return false;
    };
    let from_pinned = tabs[from_idx].is_pinned;
    let from_ws = tabs[from_idx].workspace_id.clone();
    match to_id_or_idx {
        Ok(to_id) => {
            if to_id == from_id {
                return false;
            }
            let Some(raw_to_idx) = tabs.iter().position(|t| t.id == to_id) else {
                return false;
            };
            if tabs[raw_to_idx].is_pinned != from_pinned || tabs[raw_to_idx].workspace_id != from_ws
            {
                return false;
            }
            let item = tabs.remove(from_idx);
            let adj_to_idx = if from_idx < raw_to_idx {
                raw_to_idx - 1
            } else {
                raw_to_idx
            };
            let insert_at = if place_after {
                adj_to_idx + 1
            } else {
                adj_to_idx
            };
            tabs.insert(insert_at.min(tabs.len()), item);
            true
        }
        Err(idx) => {
            let item = tabs.remove(from_idx);
            let matching_positions: Vec<usize> = tabs
                .iter()
                .enumerate()
                .filter(|(_, t)| t.workspace_id == from_ws && t.is_pinned == from_pinned)
                .map(|(i, _)| i)
                .collect();
            let Some(&first_sib) = matching_positions.first() else {
                tabs.insert(from_idx, item);
                return false;
            };
            let last_sib = matching_positions.last().copied().unwrap_or(first_sib);
            let clamped = idx.clamp(first_sib, last_sib + 1).min(tabs.len());
            if clamped == from_idx {
                tabs.insert(from_idx, item);
                return false;
            }
            tabs.insert(clamped, item);
            true
        }
    }
}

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
            let desired_zoom = super::tab_health::resolve_navigation_zoom(
                origin_changed,
                is_internal,
                tab.zoom_factor,
                persisted_origin_zoom,
                !tab.is_private && !is_forgetful,
            );
            tab.zoom_factor = desired_zoom;
            if (desired_zoom - 1.0).abs() > 0.005 {
                if tab.is_loading {
                    super::tab_health::arm_reload_zoom_guard(tab_id, desired_zoom);
                } else {
                    super::tab_health::arm_reload_zoom_guard_settle(tab_id, desired_zoom);
                }
            } else {
                super::tab_health::clear_reload_zoom_guard(tab_id);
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
                self.emit(
                    "event:translate-state",
                    json!({
                        "tabId": tab_id,
                        "translated": false,
                        "targetLang": "",
                        "count": 0,
                    }),
                );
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
    }

    pub fn on_tab_loading_changed(&mut self, tab_id: &str, loading: bool, window: &Window) {
        let mut flush_info: Option<(String, String, Option<String>, String)> = None;
        let mut reapply_zoom: Option<f64> = None;
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.is_loading = loading;
            if loading {
                if (tab.zoom_factor - 1.0).abs() > 0.005 {
                    super::tab_health::arm_reload_zoom_guard(tab_id, tab.zoom_factor);
                }
            } else {
                let finished_zoom = super::tab_health::normalize_zoom_factor(tab.zoom_factor);
                if (finished_zoom - 1.0).abs() > 0.005 {
                    super::tab_health::arm_reload_zoom_guard_settle(tab_id, finished_zoom);
                } else {
                    super::tab_health::clear_reload_zoom_guard(tab_id);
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
            self.refresh_tab_pid_cache();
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
                if self.chrome.last_selection_open.elapsed() < SELECTION_OPEN_COOLDOWN {
                    return;
                }
                self.chrome.last_selection_open = Instant::now();
                let encoded: String =
                    url::form_urlencoded::byte_serialize(trimmed.as_bytes()).collect();
                let search_url = {
                    let storage = self.storage_lock();
                    let settings = storage.settings_ref();
                    resolve_omnibox_input_with_custom(
                        &trimmed,
                        &settings.default_search_engine_id,
                        &settings.custom_search_engines,
                    )
                };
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
                if self.chrome.last_selection_open.elapsed() < SELECTION_OPEN_COOLDOWN {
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
                        self.chrome.last_selection_open = Instant::now();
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
                let target_lang = self.storage_lock().settings().language;
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let translated =
                        translator::translate_single_scoped(&trimmed, &target_lang, is_private)
                            .unwrap_or(trimmed);
                    let _ = proxy
                        .send_event(UserEvent::SelectionTranslationReady { tab_id, translated });
                });
            }
            _ => {}
        }
    }

    fn open_link_in_window(&mut self, url: String, source_tab_id: &str, window: &Window) {
        if url.is_empty() {
            return;
        }
        let (ws_id, is_priv) = self
            .tabs
            .iter()
            .find(|t| t.id == source_tab_id)
            .map(|t| (Some(t.workspace_id.clone()), Some(t.is_private)))
            .unwrap_or((None, None));
        let win_payload = super::DetachedWindowPayload {
            url: Some(url),
            workspace_id: ws_id,
            is_private: is_priv,
            ..Default::default()
        };
        let _ = self.spawn_new_browser_window(&win_payload, window);
    }

    fn open_link_in_split(&mut self, url: String, source_tab_id: &str, window: &Window) {
        if url.is_empty() {
            return;
        }
        let source_info = self
            .tabs
            .iter()
            .find(|t| t.id == source_tab_id)
            .map(|t| (t.workspace_id.clone(), t.is_private));
        let (ws_id, is_private) = match source_info {
            Some((ws, priv_flag)) => (ws, Some(priv_flag)),
            None => (self.tab_state.active_workspace_id.clone(), None),
        };
        let target_private = is_private.unwrap_or(false);
        let mut left_id = self
            .tab_state
            .active_tab_id
            .clone()
            .filter(|aid| {
                self.tabs.iter().any(|t| {
                    &t.id == aid && t.workspace_id == ws_id && t.is_private == target_private
                })
            })
            .or_else(|| {
                self.tabs
                    .iter()
                    .any(|t| t.id == source_tab_id && t.is_private == target_private)
                    .then(|| source_tab_id.to_string())
            });
        let new_tab = self.create_tab(
            Some(url),
            Some(ws_id),
            None,
            true,
            false,
            is_private,
            Some(source_tab_id.to_string()),
            window,
        );
        if left_id.as_deref() == Some(new_tab.id.as_str())
            || left_id.as_ref().is_some_and(|lid| {
                !self
                    .tabs
                    .iter()
                    .any(|t| t.id == *lid && t.is_private == new_tab.is_private)
            })
        {
            left_id = None;
        }
        if let Some(ref lid) = left_id {
            if self.tabs.iter().any(|t| t.id == *lid && t.is_suspended) {
                self.wake_tab(lid, window);
            }
        }
        self.tab_state.active_tab_id = Some(new_tab.id.clone());
        self.tab_state.split_view = SplitViewState {
            enabled: left_id.is_some(),
            left_tab_id: left_id,
            right_tab_id: Some(new_tab.id),
            active_pane: "right".into(),
            ratio: self.tab_state.split_view.ratio,
            ..Default::default()
        };
        self.layout_webviews(window);
        self.sync_window_title(window);
        self.emit("event:split-view-updated", json!(self.tab_state.split_view));
        self.emit_tabs_now();
        self.persist_session();
    }

    fn open_view_source_for_tab(&mut self, tab_id: &str, window: &Window) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() else {
            return;
        };
        let Some(vs) = build_view_source_url(&tab.url) else {
            return;
        };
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

    fn spawn_save_image_task(&self, ipc_id: String, tab_id: String, img_url: String) {
        let dl_dir = self.resolve_download_dir();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let result =
                translator::download_image_to_dir(&img_url, &dl_dir).map(|(saved_path, size)| {
                    let sha = webview2_hooks::compute_file_sha256(&saved_path);
                    (saved_path, size, sha)
                });
            let _ = proxy.send_event(UserEvent::SaveImageFinished {
                ipc_id,
                tab_id,
                url: img_url,
                result,
            });
        });
    }

    pub fn close_tabs_batch(&mut self, tab_ids: &[String], window: &Window) -> usize {
        let close_set: HashSet<&str> = tab_ids
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        if close_set.is_empty() {
            return 0;
        }
        let closing_ids: Vec<String> = self
            .tabs
            .iter()
            .filter(|t| close_set.contains(t.id.as_str()))
            .map(|t| t.id.clone())
            .collect();
        if closing_ids.is_empty() {
            return 0;
        }
        let active_idx_before = self
            .tab_state
            .active_tab_id
            .as_deref()
            .and_then(|aid| self.tabs.iter().position(|t| t.id == aid));
        let active_ws = self.tab_state.active_workspace_id.clone();

        self.burn_forgetful_origins_for_closing_tabs(&closing_ids);

        let closing_lookup: HashSet<&str> = closing_ids.iter().map(String::as_str).collect();
        let mut removed = Vec::with_capacity(closing_ids.len());
        let mut surviving = Vec::with_capacity(self.tabs.len().saturating_sub(closing_ids.len()));
        for tab in self.tabs.drain(..) {
            if closing_lookup.contains(tab.id.as_str()) {
                removed.push(tab);
            } else {
                surviving.push(tab);
            }
        }
        self.tabs = surviving;

        if let Ok(mut guard) = self.shield.write() {
            for tab in &removed {
                guard.prune_tab(&tab.id);
            }
        }

        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();
        let now = now_millis();
        let mut closed_active = false;
        let mut closed_private = false;
        let mut removed_ids_for_split: Vec<String> = Vec::with_capacity(removed.len());
        for tab in &removed {
            removed_ids_for_split.push(tab.id.clone());
            let (was_active, was_private, _broke_split) =
                self.cleanup_closed_tab_state(tab, &forgetful_domains, now);
            closed_active |= was_active;
            closed_private |= was_private;
        }
        self.tab_state.closed_tabs.truncate(super::MAX_CLOSED_TABS);

        if closed_private {
            self.wipe_private_context_if_empty();
            self.purge_private_downloads_if_empty();
        }
        if self.tab_state.split_view.enabled && !removed_ids_for_split.is_empty() {
            let refs: Vec<&str> = removed_ids_for_split.iter().map(String::as_str).collect();
            self.handle_removed_tabs_in_split(&refs);
        }

        self.finalize_workspace_after_batch_close(
            active_ws,
            closed_active,
            active_idx_before,
            window,
        );
        removed.len()
    }

    fn cleanup_closed_tab_state(
        &mut self,
        tab: &aether_core::models::Tab,
        forgetful_domains: &[String],
        now: u64,
    ) -> (bool, bool, bool) {
        webview2_hooks::cancel_pending_permissions_for_tab(&tab.id);
        PENDING_HISTORY_TABS.with(|cell| {
            cell.borrow_mut().remove(&tab.id);
        });
        let was_active = self.tab_state.active_tab_id.as_deref() == Some(tab.id.as_str());
        let broke_split = self.tab_state.split_view.enabled
            && (self.tab_state.split_view.left_tab_id.as_deref() == Some(tab.id.as_str())
                || self.tab_state.split_view.right_tab_id.as_deref() == Some(tab.id.as_str()));
        if self
            .vault_ui
            .pending_password_prompt
            .as_ref()
            .is_some_and(|p| p.tab_id == tab.id)
        {
            self.clear_pending_password_prompt();
        }
        self.vault_ui.password_form_tabs.remove(&tab.id);
        self.security.tab_certificates.remove(&tab.id);
        self.tab_state.tab_media_states.remove(&tab.id);
        self.tab_state.tab_nav_history.remove(&tab.id);
        self.tab_state.pending_suspend_tabs.remove(&tab.id);
        self.tab_state.tab_visual_state.remove(&tab.id);
        self.remove_tab_webview(&tab.id);

        if !tab.is_private
            && !tab.url.starts_with(INTERNAL_PROTOCOL)
            && !is_url_forgetful(&tab.url, forgetful_domains)
        {
            self.tab_state.closed_tabs.insert(
                0,
                aether_core::models::ClosedTabEntry {
                    url: tab.url.clone(),
                    title: tab.title.clone(),
                    favicon: tab.favicon.clone(),
                    workspace_id: tab.workspace_id.clone(),
                    group_id: tab.group_id.clone(),
                    is_pinned: tab.is_pinned,
                    closed_at: now,
                },
            );
        }
        (was_active, tab.is_private, broke_split)
    }

    fn finalize_workspace_after_batch_close(
        &mut self,
        active_ws: String,
        closed_active: bool,
        active_idx_before: Option<usize>,
        window: &Window,
    ) {
        let ws_is_private = self
            .tab_state
            .workspaces
            .iter()
            .find(|w| w.id == active_ws)
            .map(|w| w.is_private)
            .unwrap_or(false);
        if closed_active {
            self.emit("event:status-bar-text", json!({ "text": "" }));
            if let Some(next_id) =
                select_next_active_tab_after_batch_close(&self.tabs, &active_ws, active_idx_before)
            {
                self.activate_tab(&next_id, window);
            } else {
                self.create_tab(
                    None,
                    Some(active_ws),
                    None,
                    true,
                    false,
                    Some(ws_is_private),
                    None,
                    window,
                );
            }
        } else if !self.tabs.iter().any(|t| t.workspace_id == active_ws) {
            self.create_tab(
                None,
                Some(active_ws),
                None,
                true,
                false,
                Some(ws_is_private),
                None,
                window,
            );
        } else {
            self.layout_webviews(window);
            self.emit_tabs_now();
            self.persist_session();
        }
    }

    /// Shared dispatcher for page/element context-menu actions invoked either natively
    /// (`on_native_context_action`) or via Chrome IPC (`handle_tab_context_action`).
    fn execute_shared_tab_context_action(
        &mut self,
        tab_id: &str,
        action: &str,
        payload: &str,
        window: &Window,
    ) -> bool {
        match action {
            "open-link-tab" if !payload.is_empty() => {
                self.open_new_tab_from_link(payload.to_string(), tab_id, false, window);
            }
            "open-link-tab" | "copy-image" | "search-selection" | "translate-selection"
                if payload.is_empty() => {}
            "open-link-window" => self.open_link_in_window(payload.to_string(), tab_id, window),
            "open-link-split" => self.open_link_in_split(payload.to_string(), tab_id, window),
            "open-link-private" => {
                if let Ok(safe) = super::ipc_data::validate_http_https_url(payload) {
                    let private_ws_id = self.private_workspace_id();
                    self.create_tab(
                        Some(safe),
                        Some(private_ws_id),
                        None,
                        true,
                        false,
                        Some(true),
                        None,
                        window,
                    );
                }
            }
            "open-image-tab" => {
                if let Ok(safe) = super::ipc_data::validate_http_https_url(payload) {
                    self.open_new_tab_from_link(safe, tab_id, false, window);
                }
            }
            "copy-image" => {
                webview2_hooks::write_text_to_clipboard(payload);
            }
            "save-reading-list" => {
                if let Ok(safe) = super::ipc_data::validate_http_https_url(payload) {
                    self.storage_lock()
                        .add_reading_list_item(safe.clone(), safe, None);
                }
            }
            "search-selection" | "translate-selection" => {
                let kind = if action == "search-selection" {
                    "search"
                } else {
                    "translate"
                };
                self.on_selection_toolbar_action(
                    tab_id.to_string(),
                    kind.into(),
                    payload.to_string(),
                    window,
                );
            }
            "translate-page" => self.trigger_tab_page_translation(tab_id),
            "view-source" => self.open_view_source_for_tab(tab_id, window),
            "pip" => {
                if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
                    webview2_hooks::control_tab_media_async(
                        wv,
                        tab_id.to_string(),
                        "pip",
                        String::new(),
                        self.proxy.clone(),
                    );
                }
            }
            "save-pdf" => {
                let dl_dir = self.resolve_download_dir();
                if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
                    webview2_hooks::print_to_pdf_async(
                        wv,
                        dl_dir,
                        String::new(),
                        self.proxy.clone(),
                    );
                }
            }
            "inspect" => {
                if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
                    webview2_hooks::open_devtools(wv);
                }
            }
            _ => return false,
        }
        true
    }

    fn trigger_tab_page_translation(&self, tab_id: &str) {
        let target_lang = self.storage_lock().settings().language;
        if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
            webview2_hooks::extract_translatable_nodes_async(
                wv,
                tab_id.to_string(),
                target_lang,
                String::new(),
                self.proxy.clone(),
            );
        } else {
            self.emit(
                "event:translate-state",
                json!({
                    "tabId": tab_id,
                    "translated": false,
                    "targetLang": target_lang,
                    "count": 0,
                    "error": "Active tab cannot be translated",
                }),
            );
        }
    }

    pub fn on_native_context_action(
        &mut self,
        tab_id: String,
        action: String,
        payload: String,
        window: &Window,
    ) {
        if self.execute_shared_tab_context_action(&tab_id, &action, &payload, window) {
            return;
        }
        match action.as_str() {
            "copy-link" => {
                if !payload.is_empty() {
                    webview2_hooks::write_text_to_clipboard(&payload);
                }
            }
            "save-image" => {
                if let Ok(safe) = super::ipc_data::validate_http_https_url(&payload) {
                    self.spawn_save_image_task(String::new(), tab_id, safe);
                }
            }
            "screenshot" => {
                if !self.should_save_tab_screenshot_to_disk(&tab_id) {
                    self.focus_chrome_ui();
                    self.emit("event:shortcut-triggered", json!("tools.screenshot"));
                    return;
                }
                let dl_dir = self.resolve_download_dir();
                let proxy = self.proxy.clone();
                let is_private = self
                    .tabs
                    .iter()
                    .find(|t| t.id == tab_id)
                    .map(|t| t.is_private)
                    .unwrap_or(false);
                let page_url = self
                    .tabs
                    .iter()
                    .find(|t| t.id == tab_id)
                    .map(|t| t.url.clone())
                    .unwrap_or_default();
                let tab_id_owned = tab_id.clone();
                if let Some(wv) = self.tab_state.tab_webviews.get(&tab_id) {
                    webview2_hooks::capture_fullpage_screenshot_cdp(wv, move |bytes_opt| {
                        let Some(bytes) = bytes_opt else {
                            return;
                        };
                        let dl_dir_bg = dl_dir.clone();
                        let proxy_bg = proxy.clone();
                        let page_url_bg = page_url.clone();
                        let tab_id_bg = tab_id_owned.clone();
                        std::thread::spawn(move || {
                            let _ = std::fs::create_dir_all(&dl_dir_bg);
                            let now = now_millis();
                            let filename = format!("aether-screenshot-{now}.png");
                            let save_path = dl_dir_bg.join(&filename);
                            if std::fs::write(&save_path, &bytes).is_ok() {
                                let sha = webview2_hooks::compute_file_sha256(&save_path);
                                let size = bytes.len() as u64;
                                let item = aether_core::models::DownloadItem {
                                    id: uuid::Uuid::new_v4().to_string(),
                                    filename,
                                    url: page_url_bg,
                                    save_path: save_path.to_string_lossy().to_string(),
                                    mime_type: "image/png".into(),
                                    total_bytes: size,
                                    received_bytes: size,
                                    speed_bytes_per_sec: 0,
                                    state: "completed".into(),
                                    started_at: now,
                                    completed_at: Some(now),
                                    sha256: sha,
                                    is_dangerous: false,
                                    danger_reason: None,
                                };
                                let _ = proxy_bg.send_event(UserEvent::DownloadUpdated {
                                    item,
                                    tab_id: tab_id_bg,
                                    is_private,
                                });
                            }
                        });
                    });
                }
            }
            _ => {}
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

    pub(super) fn should_save_tab_screenshot_to_disk(&self, tab_id: &str) -> bool {
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id) else {
            return true;
        };
        let forgetful_domains = if tab.is_private {
            Vec::new()
        } else {
            self.storage_lock()
                .settings_ref()
                .shield
                .forgetful_domains
                .clone()
        };
        super::forgetful::should_persist_origin_zoom(tab.is_private, &tab.url, &forgetful_domains)
    }

    pub(super) fn handle_ipc_tabs_deferred(&self, msg: &IpcMessage) -> Option<IpcReply> {
        let resolve_tab_id = || {
            msg.args
                .first()
                .and_then(|v| v.as_str())
                .map(String::from)
                .or_else(|| self.tab_state.active_tab_id.clone())
                .unwrap_or_default()
        };
        match msg.channel.as_str() {
            "tab:capture-screenshot" | "tab:screenshot" | "screenshot:capture" => {
                Some(self.handle_tab_screenshot_deferred(msg))
            }
            "tab:get-reader-content" | "tab:reader-mode" => {
                let id = resolve_tab_id();
                let url = self
                    .tabs
                    .iter()
                    .find(|t| t.id == id)
                    .map(|t| t.url.clone())
                    .unwrap_or_default();
                if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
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
                let id = resolve_tab_id();
                let dl_dir = self.resolve_download_dir();
                if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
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
            "tab:pip" => {
                let id = resolve_tab_id();
                if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                    webview2_hooks::control_tab_media_async(
                        wv,
                        id,
                        "pip",
                        msg.id.clone(),
                        self.proxy.clone(),
                    );
                    return Some(IpcReply::Deferred);
                }
                Some(IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    json!({ "ok": false, "error": "Tab webview is not available" }),
                ))
            }
            "tab:context-action" => {
                let obj = msg.args.first().cloned().unwrap_or(json!({}));
                if obj.get("action").and_then(|v| v.as_str()) != Some("save-image") {
                    return None;
                }
                let tab_id = obj
                    .get("tabId")
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.tab_state.active_tab_id.clone())
                    .unwrap_or_default();
                let raw_img_url = obj.get("payload").and_then(|v| v.as_str()).unwrap_or("");
                let Ok(img_url) = super::ipc_data::validate_http_https_url(raw_img_url) else {
                    return Some(IpcReply::Immediate(
                        msg.id.clone(),
                        true,
                        json!({ "ok": false }),
                    ));
                };
                self.spawn_save_image_task(msg.id.clone(), tab_id, img_url);
                Some(IpcReply::Deferred)
            }
            _ => None,
        }
    }

    fn handle_tab_screenshot_deferred(&self, msg: &IpcMessage) -> IpcReply {
        let (id, mode, clip) =
            parse_screenshot_request(&msg.args, self.tab_state.active_tab_id.as_deref());
        let save_to_disk = self.should_save_tab_screenshot_to_disk(&id);
        let Some(wv) = self.tab_state.tab_webviews.get(&id) else {
            return IpcReply::Immediate(msg.id.clone(), true, Value::Null);
        };
        if mode == "region" {
            let Some(c) = clip.filter(|c| c.width > 0 && c.height > 0) else {
                return IpcReply::Immediate(msg.id.clone(), true, Value::Null);
            };
            let proxy = self.proxy.clone();
            let ipc_id = msg.id.clone();
            webview2_hooks::capture_region_screenshot_cdp(wv, c, move |bytes_opt| {
                let payload = build_cdp_screenshot_payload(
                    "region",
                    "aether-region",
                    bytes_opt,
                    save_to_disk,
                );
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload,
                });
            });
        } else if mode == "full" {
            let proxy = self.proxy.clone();
            let ipc_id = msg.id.clone();
            webview2_hooks::capture_fullpage_screenshot_cdp(wv, move |bytes_opt| {
                let payload = build_cdp_screenshot_payload(
                    "full",
                    "aether-fullpage",
                    bytes_opt,
                    save_to_disk,
                );
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload,
                });
            });
        } else {
            webview2_hooks::cdp::capture_screenshot_async_opt(
                wv,
                msg.id.clone(),
                save_to_disk,
                self.proxy.clone(),
            );
        }
        IpcReply::Deferred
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
        json!({
            "bookmarks": bookmarks,
            "downloads": self.session.downloads,
            "boosts": boosts,
            "updater": self.session.update_state,
            "tunnel": tunnel,
            "extensions": self.runtime.get_extensions(),
            "profiles": self.runtime.get_profiles(),
            "sidebar": sidebar,
            "vaultStatus": vault_status,
        })
    }

    pub(super) fn handle_ipc_tabs(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        if let Some(res) = self.handle_ipc_tab_lifecycle(channel, args, window) {
            return Some(res);
        }
        if let Some(res) = self.handle_ipc_tab_navigation(channel, args, window) {
            return Some(res);
        }
        self.handle_ipc_tab_zoom_and_tools(channel, args, window)
    }

    fn handle_ipc_tab_lifecycle(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "app:get-snapshot" => {
                let mut val = json!(self.snapshot(window));
                let bootstrap = self.build_bootstrap_bundle();
                if let Some(obj) = val.as_object_mut() {
                    obj.insert(
                        "uncleanShutdown".into(),
                        json!(self.session.unclean_shutdown),
                    );
                    obj.insert("bootstrap".into(), bootstrap);
                }
                Ok(val)
            }
            "tab:create" => Ok(self.handle_tab_create_ipc(args, window)),
            "tab:close" => {
                self.close_tab(&arg_str(args, 0), window);
                Ok(Value::Null)
            }
            "tabs:close-many" => {
                let ids = parse_tab_ids_arg(args);
                Ok(json!(self.close_tabs_batch(&ids, window)))
            }
            "tabs:close-to-right" => {
                let id = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    obj.get("tabId")
                        .and_then(|v| v.as_str())
                        .map(String::from)
                        .or_else(|| self.tab_state.active_tab_id.clone())
                        .unwrap_or_default()
                } else {
                    let s = arg_str(args, 0);
                    if s.is_empty() {
                        self.tab_state.active_tab_id.clone().unwrap_or_default()
                    } else {
                        s
                    }
                };
                Ok(json!(self.close_tabs_to_right(&id, window)))
            }
            "tab:activate" => {
                self.activate_tab(&arg_str(args, 0), window);
                Ok(Value::Null)
            }
            "tab:reopen-closed" => Ok(self.handle_tab_reopen_closed(window)),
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
                let updated = toggle_pin_and_reposition(&mut self.tabs, &arg_str(args, 0));
                self.emit_tabs_now();
                self.persist_session();
                Ok(json!(updated))
            }
            "tab:set-pin-tier" => {
                let obj = args.first().and_then(|v| v.as_object());
                let id = obj
                    .and_then(|o| {
                        o.get("tabId")
                            .or_else(|| o.get("id"))
                            .and_then(|v| v.as_str())
                    })
                    .map(String::from)
                    .unwrap_or_else(|| arg_str(args, 0));
                let tier = obj
                    .and_then(|o| {
                        o.get("pinTier")
                            .or_else(|| o.get("tier"))
                            .and_then(|v| v.as_str())
                    })
                    .map(String::from)
                    .unwrap_or_else(|| arg_str(args, 1));
                let normalized = match tier.trim() {
                    "essential" | "workspace" | "none" => tier.trim().to_string(),
                    other => {
                        return Some(Err(format!("Invalid pin tier: {other}")));
                    }
                };
                let container_id = obj
                    .and_then(|o| o.get("essentialContainerId").and_then(|v| v.as_str()))
                    .map(String::from);
                let updated = self.tabs.iter_mut().find(|t| t.id == id).map(|t| {
                    t.pin_tier = normalized.clone();
                    t.is_pinned = normalized != "none";
                    if let Some(cid) = container_id {
                        t.essential_container_id = Some(cid);
                    }
                    t.clone()
                });
                self.emit_tabs_now();
                self.persist_session();
                Ok(json!(updated))
            }
            "tab:set-folder" => {
                let obj = args.first().and_then(|v| v.as_object());
                let id = obj
                    .and_then(|o| {
                        o.get("tabId")
                            .or_else(|| o.get("id"))
                            .and_then(|v| v.as_str())
                    })
                    .map(String::from)
                    .unwrap_or_else(|| arg_str(args, 0));
                let folder_id = obj
                    .and_then(|o| o.get("folderId").and_then(|v| v.as_str()))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .or_else(|| {
                        let s = arg_str(args, 1);
                        (!s.trim().is_empty()).then_some(s)
                    });
                let updated = self.tabs.iter_mut().find(|t| t.id == id).map(|t| {
                    t.folder_id = folder_id.clone();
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
                if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                    webview2_hooks::set_webview_muted(wv, muted);
                }
                self.emit_tabs_now();
                self.persist_session();
                Ok(json!(updated))
            }
            "tab:reorder" | "tabs:reorder" => {
                let from_id = arg_str(args, 0);
                let place_after = args.get(2).and_then(|v| v.as_bool()).unwrap_or(false);
                let changed = if let Some(to_id) = args.get(1).and_then(|v| v.as_str()) {
                    reorder_tab_in_list(&mut self.tabs, &from_id, Ok(to_id), place_after)
                } else if let Some(to_idx) =
                    args.get(1).and_then(|v| v.as_u64()).map(|n| n as usize)
                {
                    reorder_tab_in_list(&mut self.tabs, &from_id, Err(to_idx), place_after)
                } else {
                    false
                };
                if changed {
                    self.emit_tabs_now();
                    self.persist_session();
                }
                Ok(Value::Null)
            }
            "tab:detach-to-window" => self.handle_tab_detach_to_window_ipc(args, window),
            "tab:drag-hover" => {
                let active = args.first().and_then(|v| v.as_bool()).unwrap_or(false);
                if let Some(source_window_id) = self.window_id {
                    let _ = self.proxy.send_event(UserEvent::DragTabHover {
                        source_window_id,
                        active,
                    });
                }
                Ok(Value::Null)
            }
            "tabs:get-closed" => Ok(json!(self.tab_state.closed_tabs)),
            _ => return None,
        };
        Some(res)
    }

    fn handle_tab_create_ipc(&mut self, args: &[Value], window: &Window) -> Value {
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
        json!(self.create_tab(
            url,
            ws_id,
            grp_id,
            activate,
            is_pinned,
            is_private,
            parent_tab_id,
            window
        ))
    }

    fn handle_tab_reopen_closed(&mut self, window: &Window) -> Value {
        let Some(entry) = self.tab_state.closed_tabs.first().cloned() else {
            return Value::Null;
        };
        self.tab_state.closed_tabs.remove(0);
        let target_ws = if self
            .tab_state
            .workspaces
            .iter()
            .any(|w| w.id == entry.workspace_id)
        {
            entry.workspace_id
        } else {
            self.tab_state.active_workspace_id.clone()
        };
        let valid_group = entry.group_id.filter(|gid| {
            self.tab_state
                .tab_groups
                .iter()
                .any(|g| g.id == *gid && g.workspace_id == target_ws)
        });
        json!(self.create_tab(
            Some(entry.url),
            Some(target_ws),
            valid_group,
            true,
            entry.is_pinned,
            Some(false),
            None,
            window,
        ))
    }

    fn handle_tab_detach_to_window_ipc(
        &mut self,
        args: &[Value],
        window: &Window,
    ) -> Result<Value, String> {
        let (tab_id, screen_pos) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
            let tid = obj
                .get("tabId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let sx = obj
                .get("screenX")
                .and_then(|v| v.as_i64())
                .map(|n| n as i32);
            let sy = obj
                .get("screenY")
                .and_then(|v| v.as_i64())
                .map(|n| n as i32);
            (tid, sx.zip(sy))
        } else {
            let tid = arg_str(args, 0);
            let pos_obj = args.get(1).and_then(|v| v.as_object());
            let sx = pos_obj
                .and_then(|o| o.get("screenX"))
                .and_then(|v| v.as_i64())
                .map(|n| n as i32);
            let sy = pos_obj
                .and_then(|o| o.get("screenY"))
                .and_then(|v| v.as_i64())
                .map(|n| n as i32);
            (tid, sx.zip(sy))
        };
        self.detach_tab_to_window(&tab_id, screen_pos, window)
            .map(|ok| json!({ "ok": ok }))
    }

    fn handle_ipc_tab_navigation(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "tab:context-action" => Ok(self.handle_tab_context_action(args, window)),
            "tab:navigate" => {
                self.navigate(&arg_str(args, 0), &arg_str(args, 1), window);
                Ok(Value::Null)
            }
            "tab:go-back" => {
                self.go_back_tab(&arg_str(args, 0), window);
                Ok(Value::Null)
            }
            "tab:go-forward" => {
                self.go_forward_tab(&arg_str(args, 0), window);
                Ok(Value::Null)
            }
            "tab:get-nav-history" => {
                let (tab_id, dir) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    (
                        obj.get("tabId")
                            .and_then(|v| v.as_str())
                            .map(String::from)
                            .or_else(|| self.tab_state.active_tab_id.clone())
                            .unwrap_or_default(),
                        obj.get("dir")
                            .and_then(|v| v.as_str())
                            .unwrap_or("back")
                            .to_string(),
                    )
                } else {
                    (
                        args.first()
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .map(String::from)
                            .or_else(|| self.tab_state.active_tab_id.clone())
                            .unwrap_or_default(),
                        args.get(1)
                            .and_then(|v| v.as_str())
                            .unwrap_or("back")
                            .to_string(),
                    )
                };
                let entries = self
                    .tab_state
                    .tab_nav_history
                    .get(&tab_id)
                    .map(|stack| stack.entries_for_dir(&dir))
                    .unwrap_or_default();
                Ok(json!(entries))
            }
            "tab:reload" => {
                let id = arg_str(args, 0);
                let ignore_cache = args.get(1).and_then(|v| v.as_bool()).unwrap_or(false);
                let _ = self.arm_reload_zoom_guard_for_tab(&id);
                let retry_url = self
                    .tabs
                    .iter()
                    .find(|t| t.id == id)
                    .and_then(|t| extract_error_page_retry_url(&t.url));
                if let Some(target_url) = retry_url {
                    self.navigate(&id, &target_url, window);
                } else {
                    let was_suspended = self.tabs.iter().any(|t| t.id == id && t.is_suspended);
                    if was_suspended {
                        self.wake_tab(&id, window);
                    }
                    if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                        webview2_hooks::reload(wv, ignore_cache);
                    } else if !was_suspended {
                        self.wake_tab(&id, window);
                    }
                }
                if !self.overlay_visible
                    && self.tab_state.active_tab_id.as_deref() == Some(id.as_str())
                {
                    self.focus_active_tab();
                }
                Ok(Value::Null)
            }
            "tab:stop" => {
                if let Some(wv) = self.tab_state.tab_webviews.get(&arg_str(args, 0)) {
                    webview2_hooks::stop(wv);
                }
                Ok(Value::Null)
            }
            "tabs:set-scroll-y" => Ok(self.handle_tab_set_scroll_y(args)),
            _ => return None,
        };
        Some(res)
    }

    fn handle_tab_set_scroll_y(&mut self, args: &[Value]) -> Value {
        let (id, scroll_y) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
            (
                obj.get("tabId")
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.tab_state.active_tab_id.clone())
                    .unwrap_or_default(),
                obj.get("scrollY")
                    .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)))
                    .unwrap_or(0),
            )
        } else {
            (
                arg_str(args, 0),
                args.get(1)
                    .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)))
                    .unwrap_or(0),
            )
        };
        let clamped = u32::try_from(scroll_y).unwrap_or(u32::MAX);
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
            tab.scroll_y = Some(clamped);
            self.persist_session();
            json!(true)
        } else {
            json!(false)
        }
    }

    fn handle_ipc_tab_zoom_and_tools(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "tab:set-zoom" => Ok(self.handle_tab_set_zoom(args)),
            "zoom:set" => self.handle_origin_zoom_set(args),
            "zoom:get" => {
                let raw_origin = parse_zoom_get_args(args);
                let factor = normalize_zoom_origin(&raw_origin)
                    .ok()
                    .and_then(|origin| self.runtime.get_origin_zoom(&origin))
                    .unwrap_or(1.0);
                Ok(json!(factor))
            }
            "tab:hibernate" => Ok(json!(self.hibernate_tab(&arg_str(args, 0), window))),
            "tab:wake" => Ok(json!(self.wake_tab(&arg_str(args, 0), window))),
            "tab:hibernate-inactive" => {
                let ids: Vec<String> = self.hibernation_lock().find_all_inactive_tabs(
                    &self.tabs,
                    self.tab_state.active_tab_id.as_deref(),
                    &self.tab_state.split_view,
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
                if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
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
                let id = arg_str(args, 0);
                if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                    webview2_hooks::stop_find(wv);
                }
                if !self.overlay_visible
                    && self.tab_state.active_tab_id.as_deref() == Some(id.as_str())
                {
                    self.focus_active_tab();
                }
                Ok(Value::Null)
            }
            "tab:toggle-devtools" => {
                let id =
                    parse_toggle_devtools_tab_id(args, self.tab_state.active_tab_id.as_deref());
                if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                    webview2_hooks::toggle_devtools(wv);
                }
                Ok(Value::Null)
            }
            "tab:print" => {
                if let Some(wv) = self.tab_state.tab_webviews.get(&arg_str(args, 0)) {
                    let _ = wv.evaluate_script("window.print()");
                }
                Ok(Value::Null)
            }
            "tab:view-source" => {
                self.open_view_source_for_tab(&arg_str(args, 0), window);
                Ok(Value::Null)
            }
            _ => return None,
        };
        Some(res)
    }

    fn handle_tab_set_zoom(&mut self, args: &[Value]) -> Value {
        let id = arg_str(args, 0);
        let factor = args.get(1).and_then(|v| v.as_f64()).unwrap_or(1.0);
        let applied = self.apply_explicit_tab_zoom(&id, factor);
        self.persist_session();
        json!(applied)
    }

    fn handle_origin_zoom_set(&mut self, args: &[Value]) -> Result<Value, String> {
        let (raw_origin, factor) = parse_zoom_set_args(args)?;
        let origin = normalize_zoom_origin(&raw_origin)?;
        let active_private_for_origin = self
            .tab_state
            .active_tab_id
            .as_deref()
            .and_then(|aid| self.tabs.iter().find(|t| t.id == aid))
            .is_some_and(|t| {
                t.is_private && extract_origin_strict(&t.url).as_deref() == Some(origin.as_str())
            });
        let forgetful_domains = if active_private_for_origin {
            Vec::new()
        } else {
            self.storage_lock()
                .settings_ref()
                .shield
                .forgetful_domains
                .clone()
        };
        if super::forgetful::should_persist_origin_zoom(
            active_private_for_origin,
            &origin,
            &forgetful_domains,
        ) {
            self.runtime.set_origin_zoom(&origin, factor);
        }
        let mut matched_ids = Vec::new();
        for tab in &mut self.tabs {
            if extract_origin_strict(&tab.url).as_deref() == Some(origin.as_str()) {
                tab.zoom_factor = factor;
                matched_ids.push(tab.id.clone());
            }
        }
        for id in &matched_ids {
            super::tab_health::clear_reload_zoom_guard(id);
            if let Some(wv) = self.tab_state.tab_webviews.get(id) {
                webview2_hooks::set_zoom_factor(wv, factor);
            }
        }
        if !matched_ids.is_empty() {
            self.emit_tabs_now();
            self.persist_session();
        }
        Ok(json!(factor))
    }

    fn handle_tab_context_action(&mut self, args: &[Value], window: &Window) -> Value {
        let obj = args.first().cloned().unwrap_or(json!({}));
        let tab_id = obj
            .get("tabId")
            .and_then(|v| v.as_str())
            .map(String::from)
            .or_else(|| self.tab_state.active_tab_id.clone())
            .unwrap_or_default();
        let action = obj.get("action").and_then(|v| v.as_str()).unwrap_or("");
        let payload = obj
            .get("payload")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        if self.execute_shared_tab_context_action(&tab_id, action, &payload, window) {
            return json!({ "ok": true });
        }
        match action {
            "copy" => {
                if let Some(wv) = self.tab_state.tab_webviews.get(&tab_id) {
                    let _ = wv.evaluate_script("document.execCommand('copy')");
                }
                if !payload.is_empty() {
                    webview2_hooks::write_text_to_clipboard(&payload);
                }
            }
            "cut" => {
                if let Some(wv) = self.tab_state.tab_webviews.get(&tab_id) {
                    let _ = wv.evaluate_script("document.execCommand('cut')");
                }
            }
            "paste" => {
                if let Some(wv) = self.tab_state.tab_webviews.get(&tab_id) {
                    webview2_hooks::paste_text_in_tab(wv);
                }
            }
            "select-all" => {
                if let Some(wv) = self.tab_state.tab_webviews.get(&tab_id) {
                    let _ = wv.evaluate_script("document.execCommand('selectAll')");
                }
            }
            "copy-text" => {
                webview2_hooks::write_text_to_clipboard(&payload);
            }
            _ => {
                return json!({ "ok": false });
            }
        }
        json!({ "ok": true })
    }

    pub(super) fn go_back_tab(&mut self, tab_id: &str, window: &Window) {
        if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
            if webview2_hooks::go_back(wv) {
                if let Some(stack) = self.tab_state.tab_nav_history.get_mut(tab_id) {
                    stack.step_back();
                }
            }
        } else {
            let fallback_url = self.tabs.iter().find(|t| t.id == tab_id).and_then(|tab| {
                let stack = self.tab_state.tab_nav_history.get_mut(tab_id)?;
                if let Some(prev) = stack.step_back_url() {
                    Some(prev)
                } else if tab.url.starts_with(INTERNAL_PROTOCOL) {
                    let retry = extract_error_page_retry_url(&tab.url);
                    stack.current_url().and_then(|cur| {
                        if retry.as_deref() != Some(cur) && cur != tab.url {
                            Some(cur.to_string())
                        } else {
                            None
                        }
                    })
                } else {
                    None
                }
            });
            if let Some(url) = fallback_url {
                self.navigate(tab_id, &url, window);
            }
        }
        if !self.overlay_visible && self.tab_state.active_tab_id.as_deref() == Some(tab_id) {
            self.focus_active_tab();
        }
    }

    pub(super) fn go_forward_tab(&mut self, tab_id: &str, window: &Window) {
        if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
            if webview2_hooks::go_forward(wv) {
                if let Some(stack) = self.tab_state.tab_nav_history.get_mut(tab_id) {
                    stack.step_forward();
                }
            }
        } else {
            let fallback_url = self
                .tab_state
                .tab_nav_history
                .get_mut(tab_id)
                .and_then(|stack| stack.step_forward_url());
            if let Some(url) = fallback_url {
                self.navigate(tab_id, &url, window);
            }
        }
        if !self.overlay_visible && self.tab_state.active_tab_id.as_deref() == Some(tab_id) {
            self.focus_active_tab();
        }
    }
}

pub(crate) fn build_view_source_url(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.is_empty()
        || lower.starts_with(INTERNAL_PROTOCOL)
        || lower.starts_with("view-source:")
    {
        return None;
    }
    let candidate = format!("view-source:{trimmed}");
    aether_shield::is_valid_view_source_url(&candidate).then_some(candidate)
}

fn parse_tab_ids_arg(args: &[Value]) -> Vec<String> {
    let arr_opt = args.first().and_then(|v| {
        v.as_array()
            .or_else(|| v.get("tabIds").and_then(|ids| ids.as_array()))
    });
    match arr_opt {
        Some(arr) => arr
            .iter()
            .filter_map(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect(),
        None => Vec::new(),
    }
}

fn normalize_zoom_origin(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Missing origin".into());
    }
    Ok(extract_origin_strict(trimmed).unwrap_or_else(|| trimmed.to_ascii_lowercase()))
}

fn parse_zoom_set_args(args: &[Value]) -> Result<(String, f64), String> {
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        let origin = obj
            .get("origin")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let factor = obj.get("factor").and_then(|v| v.as_f64()).unwrap_or(1.0);
        return Ok((origin, factor.clamp(0.25, 3.0)));
    }
    let origin = arg_str(args, 0);
    let factor = args.get(1).and_then(|v| v.as_f64()).unwrap_or(1.0);
    Ok((origin, factor.clamp(0.25, 3.0)))
}

fn parse_zoom_get_args(args: &[Value]) -> String {
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        return obj
            .get("origin")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
    }
    arg_str(args, 0)
}

pub(crate) fn parse_toggle_devtools_tab_id(args: &[Value], active_tab_id: Option<&str>) -> String {
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        if let Some(id) = obj
            .get("tabId")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return id.to_string();
        }
    }
    let positional = arg_str(args, 0);
    let trimmed = positional.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    active_tab_id.unwrap_or_default().to_string()
}

pub(crate) fn select_next_active_tab_after_batch_close(
    surviving: &[aether_core::models::Tab],
    active_ws: &str,
    prev_active_idx: Option<usize>,
) -> Option<String> {
    let ws_tabs: Vec<(usize, &aether_core::models::Tab)> = surviving
        .iter()
        .enumerate()
        .filter(|(_, t)| t.workspace_id == active_ws)
        .collect();
    if ws_tabs.is_empty() {
        return None;
    }
    let target_pos = prev_active_idx.unwrap_or(0);
    // Prefer an awake tab closest to the closed active tab so closing a batch never wakes hibernated neighbors.
    if let Some((_, best_awake)) = ws_tabs
        .iter()
        .filter(|(_, t)| !t.is_suspended && !t.is_hibernated)
        .min_by_key(|(idx, _)| idx.abs_diff(target_pos))
    {
        return Some(best_awake.id.clone());
    }
    ws_tabs
        .iter()
        .min_by_key(|(idx, _)| idx.abs_diff(target_pos))
        .map(|(_, t)| t.id.clone())
}

impl BrowserEngine {
    fn private_workspace_id(&self) -> String {
        self.tab_state
            .workspaces
            .iter()
            .find(|w| w.is_private)
            .map(|w| w.id.clone())
            .unwrap_or_else(|| "ws-private".to_string())
    }
}

pub(crate) fn extract_error_page_retry_url(error_url: &str) -> Option<String> {
    let query = error_url
        .strip_prefix("aether://error")?
        .split('?')
        .nth(1)?;
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        if k == "url" {
            let trimmed = v.trim();
            if !trimmed.is_empty() && !trimmed.starts_with("aether://error") {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_core::models::Tab;

    fn mk_tab(id: &str, ws: &str, pinned: bool, suspended: bool) -> Tab {
        Tab {
            id: id.into(),
            url: format!("https://{id}.example.com"),
            title: id.into(),
            favicon: String::new(),
            workspace_id: ws.into(),
            group_id: None,
            island_id: None,
            is_pinned: pinned,
            is_private: ws == "ws-private",
            is_loading: false,
            is_audible: false,
            is_muted: false,
            is_pip: false,
            is_hibernated: suspended,
            is_suspended: suspended,
            media_paused: false,
            can_go_back: false,
            can_go_forward: false,
            zoom_factor: 1.0,
            last_active_at: 0,
            memory_kb: 0,
            cpu_percent: 0.0,
            blocked_count: None,
            parent_tab_id: None,
            scroll_y: None,
            thumbnail_url: None,
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: 0,
        }
    }

    #[test]
    fn reorder_numeric_index_respects_pinned_and_workspace_boundaries() {
        let mut tabs = vec![
            mk_tab("p1", "ws-1", true, false),
            mk_tab("u1", "ws-1", false, false),
            mk_tab("u2", "ws-1", false, false),
            mk_tab("w2", "ws-2", false, false),
        ];

        // Trying to move unpinned u2 to index 0 must stop after pinned p1 (index 1).
        assert!(reorder_tab_in_list(&mut tabs, "u2", Err(0), false));
        let ids: Vec<&str> = tabs.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["p1", "u2", "u1", "w2"]);

        // Trying to move u2 past the end into ws-2 must stay before w2.
        assert!(reorder_tab_in_list(&mut tabs, "u2", Err(99), false));
        let ids2: Vec<&str> = tabs.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids2, vec!["p1", "u1", "u2", "w2"]);

        // Cross-workspace or cross-pin string target must be rejected.
        assert!(!reorder_tab_in_list(&mut tabs, "u1", Ok("w2"), false));
        assert!(!reorder_tab_in_list(&mut tabs, "u1", Ok("p1"), false));
    }

    #[test]
    fn view_source_blocks_double_prefix_and_internal_urls() {
        assert_eq!(
            build_view_source_url("https://example.com/a"),
            Some("view-source:https://example.com/a".into())
        );
        assert_eq!(
            build_view_source_url("view-source:https://example.com"),
            None
        );
        assert_eq!(
            build_view_source_url("VIEW-SOURCE:https://example.com"),
            None
        );
        assert_eq!(build_view_source_url("aether://settings"), None);
    }

    #[test]
    fn batch_close_prefers_awake_neighbor_before_hibernated_tab() {
        let mut hib_only = mk_tab("hib_flag", "ws-1", false, false);
        hib_only.is_hibernated = true;
        let surviving = vec![
            mk_tab("susp", "ws-1", false, true),
            hib_only,
            mk_tab("awake", "ws-1", false, false),
            mk_tab("other_ws", "ws-2", false, false),
        ];
        assert_eq!(
            select_next_active_tab_after_batch_close(&surviving, "ws-1", Some(0)),
            Some("awake".into())
        );
    }

    #[test]
    fn extract_error_page_retry_url_extracts_original_target_and_skips_loop() {
        assert_eq!(
            super::extract_error_page_retry_url(
                "aether://error?url=https%3A%2F%2Fexample.com%2Fa%3Fb%3D1&kind=net&code=ERR"
            ),
            Some("https://example.com/a?b=1".into())
        );
        assert_eq!(
            super::extract_error_page_retry_url(
                "aether://error?url=aether%3A%2F%2Ferror%3Fx%3D1&kind=net"
            ),
            None
        );
        assert_eq!(
            super::extract_error_page_retry_url("https://example.com"),
            None
        );
    }

    #[test]
    fn parse_tab_ids_and_zoom_args_handle_arrays_and_objects() {
        assert_eq!(
            parse_tab_ids_arg(&[json!(["t1", " t2 ", ""])]),
            vec!["t1".to_string(), "t2".to_string()]
        );
        assert_eq!(
            parse_tab_ids_arg(&[json!({ "tabIds": ["t3"] })]),
            vec!["t3".to_string()]
        );
        assert_eq!(
            parse_zoom_set_args(&[json!({ "origin": "https://example.com/foo", "factor": 5.0 })])
                .unwrap(),
            ("https://example.com/foo".into(), 3.0)
        );
        assert_eq!(
            normalize_zoom_origin("https://example.com:8443/path").unwrap(),
            "https://example.com:8443"
        );
    }

    #[test]
    fn clear_pending_history_tab_removes_stale_entry_on_close() {
        super::PENDING_HISTORY_TABS.with(|cell| {
            let mut map = cell.borrow_mut();
            map.insert("tab-leak-test".into(), "https://example.com".into());
        });
        super::clear_pending_history_tab("tab-leak-test");
        super::PENDING_HISTORY_TABS.with(|cell| {
            assert!(!cell.borrow().contains_key("tab-leak-test"));
        });
    }

    #[test]
    fn toggle_devtools_tab_id_supports_string_object_and_active_fallback() {
        assert_eq!(
            parse_toggle_devtools_tab_id(&[json!("t-1")], Some("t-active")),
            "t-1"
        );
        assert_eq!(
            parse_toggle_devtools_tab_id(&[json!({ "tabId": "t-2" })], Some("t-active")),
            "t-2"
        );
        assert_eq!(
            parse_toggle_devtools_tab_id(&[], Some("t-active")),
            "t-active"
        );
        assert_eq!(
            parse_toggle_devtools_tab_id(&[json!({ "tabId": "  " })], Some("t-active")),
            "t-active"
        );
    }
}
