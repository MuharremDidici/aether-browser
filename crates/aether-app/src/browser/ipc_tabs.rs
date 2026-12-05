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
use std::path::PathBuf;
use std::time::Instant;
use tao::window::Window;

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

fn build_cdp_screenshot_payload(mode: &str, file_prefix: &str, bytes_opt: Option<Vec<u8>>) -> Value {
    match bytes_opt {
        Some(bytes) if !bytes.is_empty() => {
            let (width, height) = webview2_hooks::parse_png_dimensions(&bytes).unwrap_or((0, 0));
            let dir = dirs::picture_dir()
                .or_else(dirs::download_dir)
                .unwrap_or_else(|| PathBuf::from("."))
                .join("AetherBrowser");
            let _ = std::fs::create_dir_all(&dir);
            let file_path = dir.join(format!("{file_prefix}-{}.png", now_millis()));
            let _ = std::fs::write(&file_path, &bytes);
            let data_url = format!(
                "data:image/png;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(&bytes)
            );
            json!({
                "ok": true,
                "savedPath": file_path.to_string_lossy().to_string(),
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
    let target_idx = match to_id_or_idx {
        Ok(to_id) => {
            if to_id == from_id {
                return false;
            }
            let Some(raw_to_idx) = tabs.iter().position(|t| t.id == to_id) else {
                return false;
            };
            if tabs[raw_to_idx].is_pinned != from_pinned {
                return false;
            }
            let item = tabs.remove(from_idx);
            let adj_to_idx = if from_idx < raw_to_idx {
                raw_to_idx - 1
            } else {
                raw_to_idx
            };
            let insert_at = if place_after { adj_to_idx + 1 } else { adj_to_idx };
            tabs.insert(insert_at.min(tabs.len()), item);
            return true;
        }
        Err(idx) => idx,
    };
    let item = tabs.remove(from_idx);
    let clamped = target_idx.min(tabs.len());
    tabs.insert(clamped, item);
    true
}

impl BrowserEngine {
    // --- Event Callbacks from WebView2 ---
    pub fn on_tab_title_changed(&mut self, tab_id: &str, title: String, window: &Window) {
        let is_forgetful = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| {
                super::forgetful::is_url_forgetful(
                    &t.url,
                    &self.storage.settings_ref().shield.forgetful_domains,
                )
            })
            .unwrap_or(false);
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.title = title.clone();
            if !tab.is_private && !is_forgetful {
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

    pub fn on_tab_navigated(&mut self, tab_id: &str, url: String, window: &Window) {
        let old_url = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.url.clone());
        let new_origin = extract_origin_strict(&url);
        let origin_changed = url.starts_with(INTERNAL_PROTOCOL)
            || old_url
                .as_deref()
                .and_then(extract_origin_strict)
                .as_ref()
                != new_origin.as_ref();
        if origin_changed {
            self.password_form_tabs.remove(tab_id);
        }
        if let Some(ref p) = self.pending_password_prompt {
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
                self.tab_certificates.remove(tab_id);
            }
            if old.split('#').next() != url.split('#').next() {
                self.tab_media_states.remove(tab_id);
            }
        }
        let internal_changed = old_url
            .as_deref()
            .map(|old| old.starts_with(INTERNAL_PROTOCOL) != url.starts_with(INTERNAL_PROTOCOL))
            .unwrap_or(false);
        let is_forgetful = super::forgetful::is_url_forgetful(
            &url,
            &self.storage.settings_ref().shield.forgetful_domains,
        );
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            if tab.url.split('#').next() != url.split('#').next() {
                tab.scroll_y = None;
            }
            tab.url = url.clone();
            if !tab.is_private && !is_forgetful {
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
            if internal_changed {
                self.layout_webviews(window);
            }
            self.sync_telemetry_active();
            self.emit_tabs_now();
            if self.active_tab_id.as_deref() == Some(tab_id) {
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
                self.pending_suspend_tabs.remove(tab_id);
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    if tab.is_suspended {
                        if let Some(wv) = self.tab_webviews.get(tab_id) {
                            webview2_hooks::resume_webview(wv);
                        }
                        tab.is_suspended = false;
                    }
                }
                if let Some(wv) = self.tab_webviews.get(tab_id) {
                    let _ = webview2_hooks::set_memory_usage_target_low(wv, false);
                    let policy = self.hibernation.policy();
                    webview2_hooks::apply_background_eco_throttle(
                        wv,
                        false,
                        false,
                        policy.background_frame_rate,
                    );
                }
                if let Some(state) = self.tab_visual_state.get_mut(tab_id) {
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
                if self.last_selection_open.elapsed() < SELECTION_OPEN_COOLDOWN {
                    return;
                }
                self.last_selection_open = Instant::now();
                let encoded: String =
                    url::form_urlencoded::byte_serialize(trimmed.as_bytes()).collect();
                let search_url = {
                    let settings = self.storage.settings_ref();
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
                    self.open_new_tab_from_link(payload, &tab_id, false, window);
                }
            }
            "open-link-window" => {
                if !payload.is_empty() {
                    let (ws_id, is_priv) = self
                        .tabs
                        .iter()
                        .find(|t| t.id == tab_id)
                        .map(|t| (Some(t.workspace_id.clone()), Some(t.is_private)))
                        .unwrap_or((None, None));
                    let win_payload = super::DetachedWindowPayload {
                        url: Some(payload),
                        workspace_id: ws_id,
                        is_private: is_priv,
                        ..Default::default()
                    };
                    let _ = self.spawn_new_browser_window(&win_payload, window);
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
                let (id, mode, clip) =
                    parse_screenshot_request(&msg.args, self.active_tab_id.as_deref());
                if let Some(wv) = self.tab_webviews.get(&id) {
                    if mode == "region" {
                        let Some(c) = clip.filter(|c| c.width > 0 && c.height > 0) else {
                            return Some(IpcReply::Immediate(msg.id.clone(), true, Value::Null));
                        };
                        let proxy = self.proxy.clone();
                        let ipc_id = msg.id.clone();
                        webview2_hooks::capture_region_screenshot_cdp(wv, c, move |bytes_opt| {
                            let payload = build_cdp_screenshot_payload(
                                "region",
                                "aether-region",
                                bytes_opt,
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
                            );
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
                        if let Ok((ref saved_path, _)) = result {
                            crate::limiter::write_motw(saved_path, &img_url);
                        }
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
            // Bootstrap
            "app:get-snapshot" => {
                let mut val = json!(self.snapshot(window));
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("uncleanShutdown".into(), json!(self.unclean_shutdown));
                }
                Ok(val)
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
                Ok(json!(closed))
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
                let updated = toggle_pin_and_reposition(&mut self.tabs, &id);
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
                let place_after = args.get(2).and_then(|v| v.as_bool()).unwrap_or(false);
                let changed = if let Some(to_id) = args.get(1).and_then(|v| v.as_str()) {
                    reorder_tab_in_list(&mut self.tabs, &from_id, Ok(to_id), place_after)
                } else if let Some(to_idx) = args.get(1).and_then(|v| v.as_u64()).map(|n| n as usize)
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
            "tab:detach-to-window" => {
                let (tab_id, screen_pos) =
                    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                        let tid = obj
                            .get("tabId")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let sx = obj.get("screenX").and_then(|v| v.as_i64()).map(|n| n as i32);
                        let sy = obj.get("screenY").and_then(|v| v.as_i64()).map(|n| n as i32);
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
            "tabs:set-scroll-y" => {
                let (id, scroll_y) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    (
                        obj.get("tabId")
                            .and_then(|v| v.as_str())
                            .map(String::from)
                            .or_else(|| self.active_tab_id.clone())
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
                    Ok(json!(true))
                } else {
                    Ok(json!(false))
                }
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
                let id = arg_str(args, 0);
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::stop_find(wv);
                }
                if !self.overlay_visible && self.active_tab_id.as_deref() == Some(id.as_str()) {
                    self.focus_active_tab();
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
                    self.open_new_tab_from_link(payload, &tab_id, false, window);
                }
            }
            "open-link-window" => {
                if !payload.is_empty() {
                    let (ws_id, is_priv) = self
                        .tabs
                        .iter()
                        .find(|t| t.id == tab_id)
                        .map(|t| (Some(t.workspace_id.clone()), Some(t.is_private)))
                        .unwrap_or((None, None));
                    let win_payload = super::DetachedWindowPayload {
                        url: Some(payload),
                        workspace_id: ws_id,
                        is_private: is_priv,
                        ..Default::default()
                    };
                    let _ = self.spawn_new_browser_window(&win_payload, window);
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
}
