//! Selection toolbar, native context-menu, and Chrome context-action handlers for tabs.

use super::super::{forgetful, BrowserEngine, SELECTION_OPEN_COOLDOWN};
use super::helpers::build_view_source_url;
use crate::events::UserEvent;
use crate::translator::{
    self, langs_match, normalize_lang_code, TranslateError, TranslateErrorCode, TranslateResult,
};
use crate::webview2_hooks;
use aether_core::models::{now_millis, SplitViewState};
use aether_core::omnibox::resolve_omnibox_input_with_custom;
use base64::Engine as _;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;
use tao::window::Window;

pub(super) const SELECTION_MAX_CHARS: usize = 5000;

static SELECTION_CANCEL_FLAGS: LazyLock<Mutex<HashMap<String, Arc<AtomicBool>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) fn normalize_selection_text(raw: &str, max_chars: usize) -> (String, bool) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (String::new(), false);
    }
    let mut iter = trimmed.chars();
    let capped: String = iter.by_ref().take(max_chars).collect();
    let truncated = iter.next().is_some();
    (capped, truncated)
}

pub(crate) fn build_ai_inline_action_payload(
    pilot_dormant: bool,
    raw_action: &str,
    raw_text: &str,
    tab_id: &str,
) -> Option<Value> {
    if pilot_dormant {
        return None;
    }
    let kind = match raw_action {
        "ask-ai-selection" => "ask",
        "rewrite-ai-selection" => "rewrite",
        _ => return None,
    };
    let (text, _truncated) = normalize_selection_text(raw_text, SELECTION_MAX_CHARS);
    if text.is_empty() {
        return None;
    }
    Some(json!({
        "action": kind,
        "text": text,
        "tabId": tab_id,
    }))
}

pub(crate) fn classify_selection_privacy_block(
    is_private: bool,
    is_forgetful: bool,
) -> Option<TranslateError> {
    if is_private {
        return Some(TranslateError::new(
            TranslateErrorCode::BlockedPrivate,
            "External translation is disabled in Private mode.",
        ));
    }
    if is_forgetful {
        return Some(TranslateError::new(
            TranslateErrorCode::BlockedForgetful,
            "External translation is disabled on Forgetful domains.",
        ));
    }
    None
}

pub(crate) fn resolve_selection_target_lang(
    explicit_target: Option<&str>,
    remembered_target: Option<&str>,
    ui_lang: &str,
) -> String {
    if let Some(t) = explicit_target
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| normalize_lang_code(s, false).ok())
    {
        return t;
    }
    if let Some(t) = remembered_target
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| normalize_lang_code(s, false).ok())
    {
        return t;
    }
    normalize_lang_code(ui_lang, false).unwrap_or_else(|_| "en".to_string())
}

pub(crate) fn compute_selection_auto_swap_target(
    detected_source: &str,
    current_target: &str,
    ui_lang: &str,
) -> Option<String> {
    if !langs_match(detected_source, current_target) {
        return None;
    }
    if !langs_match(current_target, "en") {
        return Some("en".to_string());
    }
    if let Ok(ui_norm) = normalize_lang_code(ui_lang, false) {
        if !langs_match(&ui_norm, "en") {
            return Some(ui_norm);
        }
    }
    None
}

fn replace_selection_cancel_flag(tab_id: &str) -> Arc<AtomicBool> {
    let next = Arc::new(AtomicBool::new(false));
    if let Ok(mut map) = SELECTION_CANCEL_FLAGS.lock() {
        if let Some(prev) = map.insert(tab_id.to_string(), Arc::clone(&next)) {
            prev.store(true, Ordering::Release);
        }
    }
    next
}

pub(in crate::browser) fn clear_selection_cancel_flag(tab_id: &str) {
    if let Ok(mut map) = SELECTION_CANCEL_FLAGS.lock() {
        if let Some(prev) = map.remove(tab_id) {
            prev.store(true, Ordering::Release);
        }
    }
}

pub(crate) fn should_deliver_selection_event(
    active_entry: Option<&(String, String)>,
    request_id: &str,
    current_tab_url: Option<&str>,
) -> bool {
    let (Some((active_req, active_url)), Some(current_url)) = (active_entry, current_tab_url)
    else {
        return false;
    };
    active_req == request_id && current_url == active_url
}

impl BrowserEngine {
    fn selection_tab_privacy(&self, tab_id: &str) -> Option<(bool, bool, String)> {
        let tab = self.tabs.iter().find(|t| t.id == tab_id)?;
        let storage = self.storage_lock();
        let is_forgetful =
            forgetful::is_url_forgetful(&tab.url, &storage.settings_ref().shield.forgetful_domains);
        Some((tab.is_private, is_forgetful, tab.url.clone()))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn on_selection_translate_requested(
        &mut self,
        tab_id: String,
        request_id: String,
        text: String,
        source_lang: String,
        explicit_target_lang: Option<String>,
        origin: String,
        already_truncated: bool,
    ) {
        let (trimmed, was_capped) = normalize_selection_text(&text, SELECTION_MAX_CHARS);
        if trimmed.is_empty() {
            return;
        }
        // Fail closed when the tab vanished before this event ran (never default to non-private).
        let Some((is_private, is_forgetful, tab_url)) = self.selection_tab_privacy(&tab_id) else {
            self.active_selection_req_id.remove(&tab_id);
            return;
        };
        let truncated = already_truncated || was_capped;
        let ui_lang = self.storage_lock().settings().language;
        let explicit_norm = explicit_target_lang
            .as_deref()
            .and_then(|s| normalize_lang_code(s, false).ok());
        let source_norm = normalize_lang_code(&source_lang, true).unwrap_or_else(|_| "auto".into());
        let target_lang = resolve_selection_target_lang(
            explicit_norm.as_deref(),
            if is_private || is_forgetful {
                None
            } else {
                self.last_selection_target_lang.as_deref()
            },
            &ui_lang,
        );
        if let Some(ref exp) = explicit_norm {
            if !is_private && !is_forgetful {
                self.last_selection_target_lang = Some(exp.clone());
            }
        }

        let req_id = if request_id.trim().is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            request_id
        };
        let cancel_flag = replace_selection_cancel_flag(&tab_id);
        self.active_selection_req_id
            .insert(tab_id.clone(), (req_id.clone(), tab_url));

        self.on_selection_translation_started(
            &tab_id,
            &req_id,
            &trimmed,
            &source_norm,
            &target_lang,
            truncated,
            &origin,
        );

        if let Some(blocked_err) = classify_selection_privacy_block(is_private, is_forgetful) {
            self.on_selection_translation_result(
                &tab_id,
                &req_id,
                &Err(blocked_err),
                &target_lang,
                truncated,
            );
            return;
        }

        let should_auto_swap = source_norm == "auto" && explicit_norm.is_none();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let mut effective_target = target_lang;
            let first = translator::translate_single_detailed(
                &trimmed,
                &source_norm,
                &effective_target,
                false,
                false,
                Some(&cancel_flag),
            );
            if cancel_flag.load(Ordering::Acquire) {
                return;
            }
            let final_result = match first {
                Ok(res) => {
                    if should_auto_swap {
                        if let Some(ref det) = res.detected_source_lang {
                            if langs_match(det, &effective_target) {
                                if let Some(swap_target) = compute_selection_auto_swap_target(
                                    det,
                                    &effective_target,
                                    &ui_lang,
                                ) {
                                    let swapped = translator::translate_single_detailed(
                                        &trimmed,
                                        "auto",
                                        &swap_target,
                                        false,
                                        false,
                                        Some(&cancel_flag),
                                    );
                                    if cancel_flag.load(Ordering::Acquire) {
                                        return;
                                    }
                                    effective_target = swap_target;
                                    swapped
                                } else {
                                    Err(TranslateError::new(
                                        TranslateErrorCode::SameLanguage,
                                        "Selected text is already in this language. Choose another target language.",
                                    ))
                                }
                            } else {
                                Ok(res)
                            }
                        } else {
                            Ok(res)
                        }
                    } else {
                        Ok(res)
                    }
                }
                Err(err) => {
                    if err.code == TranslateErrorCode::Cancelled {
                        return;
                    }
                    Err(err)
                }
            };
            if cancel_flag.load(Ordering::Acquire) {
                return;
            }
            let _ = proxy.send_event(UserEvent::SelectionTranslationResult {
                tab_id,
                request_id: req_id,
                result: final_result,
                target_lang: effective_target,
                truncated,
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn on_selection_translation_started(
        &self,
        tab_id: &str,
        request_id: &str,
        source_text: &str,
        source_lang: &str,
        target_lang: &str,
        truncated: bool,
        origin: &str,
    ) {
        let current_url = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.url.as_str());
        if !should_deliver_selection_event(
            self.active_selection_req_id.get(tab_id),
            request_id,
            current_url,
        ) {
            return;
        }
        if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
            webview2_hooks::send_selection_translation_start(
                wv,
                tab_id,
                request_id,
                source_text,
                source_lang,
                target_lang,
                truncated,
                origin,
            );
        }
    }

    pub fn on_selection_translation_result(
        &mut self,
        tab_id: &str,
        request_id: &str,
        result: &Result<TranslateResult, TranslateError>,
        target_lang: &str,
        truncated: bool,
    ) {
        let current_url = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.url.as_str());
        if !should_deliver_selection_event(
            self.active_selection_req_id.get(tab_id),
            request_id,
            current_url,
        ) {
            if self
                .active_selection_req_id
                .get(tab_id)
                .is_some_and(|(req, _)| req == request_id)
            {
                self.active_selection_req_id.remove(tab_id);
            }
            return;
        }
        if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
            webview2_hooks::send_selection_translation_result(
                wv,
                tab_id,
                request_id,
                result,
                target_lang,
                truncated,
            );
        }
    }

    pub fn on_selection_toolbar_action(
        &mut self,
        tab_id: String,
        action: String,
        text: String,
        window: &Window,
    ) {
        let (trimmed, was_truncated) = normalize_selection_text(&text, SELECTION_MAX_CHARS);
        if trimmed.is_empty() {
            return;
        }
        let Some((is_private, is_forgetful, _)) = self.selection_tab_privacy(&tab_id) else {
            self.active_selection_req_id.remove(&tab_id);
            return;
        };

        match action.as_str() {
            "copy" => {
                webview2_hooks::write_text_to_clipboard(&trimmed);
            }
            "set-target-lang" => {
                if !is_private && !is_forgetful {
                    if let Ok(norm) = normalize_lang_code(&trimmed, false) {
                        self.last_selection_target_lang = Some(norm);
                    }
                }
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
                self.on_selection_translate_requested(
                    tab_id,
                    uuid::Uuid::new_v4().to_string(),
                    trimmed,
                    "auto".to_string(),
                    None,
                    "context-menu".to_string(),
                    was_truncated,
                );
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

    fn trigger_tab_page_translation(&mut self, tab_id: &str) {
        let _ = self.start_page_translation(
            tab_id.to_string(),
            None,
            Some("auto".to_string()),
            None,
            None,
            String::new(),
        );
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
            "ask-ai-selection" | "rewrite-ai-selection" => {
                if let Some(body) = build_ai_inline_action_payload(
                    self.pilot.is_dormant(),
                    action.as_str(),
                    &payload,
                    &tab_id,
                ) {
                    self.emit("event:ai-inline-action", body);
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

#[cfg(test)]
mod tests {
    use super::{
        classify_selection_privacy_block, compute_selection_auto_swap_target,
        normalize_selection_text, resolve_selection_target_lang,
    };
    use crate::translator::TranslateErrorCode;

    #[test]
    fn selection_privacy_blocks_private_and_forgetful_with_kebab_codes() {
        let priv_err = classify_selection_privacy_block(true, false).expect("private block");
        assert_eq!(priv_err.code, TranslateErrorCode::BlockedPrivate);
        assert_eq!(priv_err.code.as_str(), "blocked-private");

        let forg_err = classify_selection_privacy_block(false, true).expect("forgetful block");
        assert_eq!(forg_err.code, TranslateErrorCode::BlockedForgetful);
        assert_eq!(forg_err.code.as_str(), "blocked-forgetful");

        assert!(classify_selection_privacy_block(false, false).is_none());
    }

    #[test]
    fn selection_target_resolution_and_auto_swap_behave_cleanly() {
        assert_eq!(
            resolve_selection_target_lang(Some("ja"), Some("es"), "tr"),
            "ja"
        );
        assert_eq!(resolve_selection_target_lang(None, Some("es"), "tr"), "es");
        assert_eq!(resolve_selection_target_lang(None, None, "tr-TR"), "tr-TR");
        assert_eq!(
            resolve_selection_target_lang(Some("bad;lang"), Some("de"), "en"),
            "de"
        );

        assert_eq!(
            compute_selection_auto_swap_target("tr", "tr", "tr").as_deref(),
            Some("en")
        );
        assert_eq!(
            compute_selection_auto_swap_target("en", "en", "tr").as_deref(),
            Some("tr")
        );
        assert_eq!(compute_selection_auto_swap_target("en", "en", "en"), None);
        assert_eq!(compute_selection_auto_swap_target("fr", "tr", "tr"), None);
    }

    #[test]
    fn selection_delivery_fails_closed_on_missing_tab_stale_req_or_url_change() {
        use super::should_deliver_selection_event;

        let active = ("req-1".to_string(), "https://example.com/a".to_string());
        assert!(should_deliver_selection_event(
            Some(&active),
            "req-1",
            Some("https://example.com/a")
        ));
        assert!(!should_deliver_selection_event(
            Some(&active),
            "req-1",
            None
        ));
        let empty_active = ("req-1".to_string(), String::new());
        assert!(!should_deliver_selection_event(
            Some(&empty_active),
            "req-1",
            None
        ));
        assert!(!should_deliver_selection_event(
            Some(&active),
            "req-0",
            Some("https://example.com/a")
        ));
        assert!(!should_deliver_selection_event(
            Some(&active),
            "req-1",
            Some("https://example.com/b")
        ));
        assert!(!should_deliver_selection_event(
            None,
            "req-1",
            Some("https://example.com/a")
        ));
    }

    #[test]
    fn normalize_selection_text_trims_and_flags_truncation_by_chars() {
        let (ok, trunc) = normalize_selection_text("  merhaba dünya  ", 50);
        assert_eq!(ok, "merhaba dünya");
        assert!(!trunc);

        let (capped, was_trunc) = normalize_selection_text("çğıöşü", 4);
        assert_eq!(capped, "çğıö");
        assert!(was_trunc);
    }

    #[test]
    fn ai_inline_action_fails_closed_in_pure_mode_and_caps_payload() {
        use super::{build_ai_inline_action_payload, SELECTION_MAX_CHARS};

        // Pure / dormant posture fails closed for both ask and rewrite actions.
        assert_eq!(
            build_ai_inline_action_payload(true, "ask-ai-selection", "hello world", "tab-1"),
            None
        );
        assert_eq!(
            build_ai_inline_action_payload(true, "rewrite-ai-selection", "hello world", "tab-1"),
            None
        );
        // Empty/whitespace or unknown action returns None even when active.
        assert_eq!(
            build_ai_inline_action_payload(false, "ask-ai-selection", "   \n\t ", "tab-1"),
            None
        );
        assert_eq!(
            build_ai_inline_action_payload(false, "unknown-ai-action", "hello", "tab-1"),
            None
        );

        let ask = build_ai_inline_action_payload(false, "ask-ai-selection", "  Explain  ", "tab-7")
            .expect("ask payload");
        assert_eq!(ask["action"], "ask");
        assert_eq!(ask["text"], "Explain");
        assert_eq!(ask["tabId"], "tab-7");

        // Multi-byte UTF-8 input exceeding SELECTION_MAX_CHARS is capped cleanly by char count.
        let oversized = "ş".repeat(SELECTION_MAX_CHARS + 120);
        let rewrite =
            build_ai_inline_action_payload(false, "rewrite-ai-selection", &oversized, "tab-9")
                .expect("rewrite payload");
        assert_eq!(rewrite["action"], "rewrite");
        assert_eq!(rewrite["tabId"], "tab-9");
        let capped_text = rewrite["text"].as_str().expect("text string");
        assert_eq!(capped_text.chars().count(), SELECTION_MAX_CHARS);
        assert!(capped_text.chars().all(|c| c == 'ş'));
    }
}
