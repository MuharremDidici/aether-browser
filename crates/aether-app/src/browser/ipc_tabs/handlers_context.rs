//! Selection toolbar, native context-menu, and Chrome context-action handlers for tabs.

use super::super::{BrowserEngine, MAX_SELECTION_TEXT_LEN, SELECTION_OPEN_COOLDOWN};
use super::helpers::build_view_source_url;
use crate::events::UserEvent;
use crate::translator;
use crate::webview2_hooks;
use aether_core::models::{now_millis, SplitViewState};
use aether_core::omnibox::resolve_omnibox_input_with_custom;
use base64::Engine as _;
use serde_json::{json, Value};
use std::time::Instant;
use tao::window::Window;

impl BrowserEngine {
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
        let win_payload = super::super::DetachedWindowPayload {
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

    pub(super) fn open_view_source_for_tab(&mut self, tab_id: &str, window: &Window) {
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

    pub(super) fn spawn_save_image_task(&self, ipc_id: String, tab_id: String, img_url: String) {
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
                if let Ok(safe) = super::super::ipc_data::validate_http_https_url(payload) {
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
                if let Ok(safe) = super::super::ipc_data::validate_http_https_url(payload) {
                    self.open_new_tab_from_link(safe, tab_id, false, window);
                }
            }
            "copy-image" => {
                webview2_hooks::write_text_to_clipboard(payload);
            }
            "save-reading-list" => {
                if let Ok(safe) = super::super::ipc_data::validate_http_https_url(payload) {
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
                if let Ok(safe) = super::super::ipc_data::validate_http_https_url(&payload) {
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
                    let dl_dir_cb = dl_dir.clone();
                    let proxy_cb = proxy.clone();
                    let page_url_cb = page_url.clone();
                    let tab_id_cb = tab_id_owned.clone();
                    webview2_hooks::cdp::capture_fullpage_screenshot_raw_cdp(wv, move |raw_opt| {
                        let Some(raw) = raw_opt else {
                            return;
                        };
                        let dl_dir_bg = dl_dir_cb.clone();
                        let proxy_bg = proxy_cb.clone();
                        let page_url_bg = page_url_cb.clone();
                        let tab_id_bg = tab_id_cb.clone();
                        webview2_hooks::capture::spawn_bg_task(move || {
                            let bytes_opt = serde_json::from_str::<Value>(&raw)
                                .ok()
                                .and_then(|v| {
                                    v.get("data").and_then(|d| d.as_str()).map(str::to_string)
                                })
                                .and_then(|b64| {
                                    base64::engine::general_purpose::STANDARD.decode(b64).ok()
                                });
                            let Some(bytes) = bytes_opt else {
                                return;
                            };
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

    pub(super) fn handle_tab_context_action(&mut self, args: &[Value], window: &Window) -> Value {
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
}
