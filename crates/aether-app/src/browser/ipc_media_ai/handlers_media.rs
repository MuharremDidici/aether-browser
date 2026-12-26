use super::super::{
    arg_str, BrowserEngine, IpcMessage, IpcReply, TabMediaState, AI_EXTRACT_PREFIX,
};
use super::ai_collectors::MT_REQ_PREFIX;
use super::ai_core::{ai_error_payload, take_streaming_ipc_id};
use super::media_helpers::{
    build_google_translate_url, parse_media_control_args, parse_tab_and_lang_args, plan_redock_pip,
    should_update_media_paused,
};
use super::translate_state::{
    build_page_error_result, build_translate_state_event, parse_page_translate_args,
};
use crate::events::UserEvent;
use crate::translator::{
    self, TranslateError, TranslateErrorCode, TranslatePageStatus, TranslateRenderMode,
};
use crate::webview2_hooks;
use aether_core::models::{TabMediaInfo, INTERNAL_PROTOCOL};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use tao::window::Window;

impl BrowserEngine {
    /// Centralized translation egress privacy guard shared across all 4 translation paths.
    /// Fails closed on private windows, private/strict-isolation workspaces (even with no active tab),
    /// private tabs, and forgetful domains.
    pub(in crate::browser) fn translation_privacy_block(
        &self,
        tab_id: Option<&str>,
        explicit_url: Option<&str>,
    ) -> Option<TranslateErrorCode> {
        if self.is_private_window_context() {
            return Some(TranslateErrorCode::BlockedPrivate);
        }
        let tab = tab_id.and_then(|id| self.tabs.iter().find(|t| t.id == id));
        if let Some(t) = tab {
            if t.is_private {
                return Some(TranslateErrorCode::BlockedPrivate);
            }
            if let Some(ws) = self
                .tab_state
                .workspaces
                .iter()
                .find(|w| w.id == t.workspace_id)
            {
                if ws.is_private || ws.strict_isolation {
                    return Some(TranslateErrorCode::BlockedPrivate);
                }
            } else if t.workspace_id == "ws-private" {
                return Some(TranslateErrorCode::BlockedPrivate);
            }
        } else {
            let active_ws_id = &self.tab_state.active_workspace_id;
            if active_ws_id == "ws-private"
                || self
                    .tab_state
                    .workspaces
                    .iter()
                    .find(|w| &w.id == active_ws_id)
                    .is_some_and(|w| w.is_private || w.strict_isolation)
            {
                return Some(TranslateErrorCode::BlockedPrivate);
            }
        }
        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();
        let candidate_url = explicit_url.or_else(|| tab.map(|t| t.url.as_str()));
        if candidate_url
            .is_some_and(|u| super::super::forgetful::is_url_forgetful(u, &forgetful_domains))
        {
            return Some(TranslateErrorCode::BlockedForgetful);
        }
        None
    }

    pub fn on_tab_media_state_changed(&mut self, tab_id: &str, is_pip: bool) {
        let prev_map = self
            .tab_state
            .tab_media_states
            .get(tab_id)
            .map(|m| m.is_pip)
            .unwrap_or(false);
        if is_pip {
            self.tab_state
                .tab_media_states
                .insert(tab_id.to_string(), TabMediaState { is_pip: true });
            self.tab_state.pending_suspend_tabs.remove(tab_id);
        } else {
            self.tab_state.tab_media_states.remove(tab_id);
        }
        let mut prev_tab = None;
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            prev_tab = Some(tab.is_pip);
            tab.is_pip = is_pip;
        }
        if prev_map != is_pip || (prev_tab.is_some() && prev_tab != Some(is_pip)) {
            self.apply_memory_target_all();
            self.apply_eco_throttle_for_tab(tab_id);
            self.emit_tabs_now();
        }
    }

    pub fn on_translate_dom_extracted(
        &mut self,
        tab_id: String,
        target_lang: String,
        ipc_id: String,
        texts: Vec<String>,
    ) {
        // Intercept Aether Work multi-tab DOM extractions before generic AI assistant jobs.
        if ipc_id.starts_with(super::super::work_orchestrator::WORK_EXTRACT_PREFIX) {
            let joined = texts.join("\n");
            self.on_work_tab_extracted(&ipc_id, &tab_id, &joined);
            return;
        }
        // Intercept AI Assistant DOM text extractions cleanly
        if ipc_id.starts_with(AI_EXTRACT_PREFIX) {
            if let Some(job) = self.session.pending_ai_jobs.remove(&ipc_id) {
                if job.cancel_flag.load(Ordering::Acquire) {
                    let is_stream = take_streaming_ipc_id(&job.ipc_id);
                    self.session.active_ai_requests.remove(&job.request_id);
                    let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                        id: job.ipc_id,
                        ok: true,
                        payload: ai_error_payload(
                            is_stream,
                            &job.request_id,
                            "Request cancelled",
                            true,
                        ),
                    });
                    return;
                }
                let page_text: String = texts.join("\n").chars().take(12_000).collect();
                let _ = self.proxy.send_event(UserEvent::AiPageContextReady {
                    ipc_id: job.ipc_id,
                    request_id: job.request_id,
                    cancel_flag: job.cancel_flag,
                    messages: job.messages,
                    page_title: job.page_title,
                    page_url: job.page_url,
                    page_text,
                    summarize_lang: job.summarize_lang,
                    is_private: job.is_private,
                    draft_config: job.draft_config,
                });
            }
            return;
        }

        let privacy_block = self.translation_privacy_block(Some(&tab_id), None);
        let blocked_privacy = privacy_block.is_some();
        let proxy = self.proxy.clone();
        if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
            let res = translator::translate_batch_scoped(texts, &target_lang, blocked_privacy);
            let _ = proxy.send_event(UserEvent::TranslateBatchReady {
                tab_id,
                target_lang,
                ipc_id,
                translated: res,
            });
        }) {
            eprintln!("[aether-translate] background pool saturated for batch translation: {err}");
        }
    }

    pub fn on_translate_dom_extract_failed(&mut self, tab_id: String, ipc_id: String) {
        if ipc_id.starts_with(super::super::work_orchestrator::WORK_EXTRACT_PREFIX) {
            self.on_work_tab_extracted(&ipc_id, &tab_id, "");
            return;
        }
        if ipc_id.starts_with(AI_EXTRACT_PREFIX) {
            if let Some(job) = self.session.pending_ai_jobs.remove(&ipc_id) {
                if job.request_id.starts_with(MT_REQ_PREFIX) {
                    let _ = self.proxy.send_event(UserEvent::AiPageContextReady {
                        ipc_id: job.ipc_id,
                        request_id: job.request_id,
                        cancel_flag: job.cancel_flag,
                        messages: job.messages,
                        page_title: job.page_title,
                        page_url: job.page_url,
                        page_text: String::new(),
                        summarize_lang: job.summarize_lang,
                        is_private: job.is_private,
                        draft_config: job.draft_config,
                    });
                    return;
                }
                let is_stream = take_streaming_ipc_id(&job.ipc_id);
                self.session.active_ai_requests.remove(&job.request_id);
                let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                    id: job.ipc_id,
                    ok: true,
                    payload: ai_error_payload(
                        is_stream,
                        &job.request_id,
                        "Failed to extract page content",
                        false,
                    ),
                });
            }
            return;
        }
        let target_lang = self.default_translate_lang();
        let tab_url = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.url.clone())
            .unwrap_or_default();
        let err = TranslateError::new(
            TranslateErrorCode::ParseError,
            "Failed to extract page content for translation",
        );
        let rev = self.next_translate_revision(&tab_id);
        self.emit(
            "event:translate-state",
            build_translate_state_event(
                &tab_id,
                false,
                &target_lang,
                "auto",
                None,
                TranslateRenderMode::Replace,
                TranslatePageStatus::Error,
                0,
                0,
                0,
                None,
                Some(&err),
                &tab_url,
                "",
                rev,
            ),
        );
        if !ipc_id.is_empty() {
            let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload: build_page_error_result(
                    &err,
                    &target_lang,
                    TranslateRenderMode::Replace,
                    None,
                    0,
                    0,
                    0,
                ),
            });
        }
    }

    pub fn on_translate_batch_ready(
        &mut self,
        tab_id: String,
        target_lang: String,
        ipc_id: String,
        translated: Result<Vec<String>, String>,
    ) {
        let rev = self.next_translate_revision(&tab_id);
        let tab_url = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.url.clone())
            .unwrap_or_default();
        match translated {
            Ok(items) => {
                let count = items.len();
                self.emit(
                    "event:translate-state",
                    build_translate_state_event(
                        &tab_id,
                        count > 0,
                        &target_lang,
                        "auto",
                        None,
                        TranslateRenderMode::Replace,
                        if count > 0 {
                            TranslatePageStatus::Translated
                        } else {
                            TranslatePageStatus::Error
                        },
                        count,
                        count,
                        0,
                        Some("google-free"),
                        None,
                        &tab_url,
                        "",
                        rev,
                    ),
                );
                if !ipc_id.is_empty() {
                    let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: json!({
                            "ok": count > 0,
                            "status": if count > 0 { "translated" } else { "error" },
                            "count": count,
                            "totalCount": count,
                            "targetLang": target_lang,
                        }),
                    });
                }
            }
            Err(err_msg) => {
                let err = TranslateError::new(TranslateErrorCode::Network, err_msg);
                self.emit(
                    "event:translate-state",
                    build_translate_state_event(
                        &tab_id,
                        false,
                        &target_lang,
                        "auto",
                        None,
                        TranslateRenderMode::Replace,
                        TranslatePageStatus::Error,
                        0,
                        0,
                        0,
                        None,
                        Some(&err),
                        &tab_url,
                        "",
                        rev,
                    ),
                );
                if !ipc_id.is_empty() {
                    let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: build_page_error_result(
                            &err,
                            &target_lang,
                            TranslateRenderMode::Replace,
                            None,
                            0,
                            0,
                            0,
                        ),
                    });
                }
            }
        }
    }

    pub(super) fn handle_tab_translate_in_place_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        let parsed = parse_page_translate_args(&msg.args, self.tab_state.active_tab_id.as_deref());
        self.start_page_translation(
            parsed.tab_id,
            parsed.target_lang,
            parsed.source_lang,
            parsed.mode,
            parsed.request_id,
            msg.id.clone(),
        )
    }

    pub(super) fn handle_translate_text_deferred(&self, msg: &IpcMessage) -> IpcReply {
        let default_lang = self.default_translate_lang();
        let (text, raw_target_lang, source_lang, requested_tab_id) =
            if let Some(obj) = msg.args.first().and_then(|v| v.as_object()) {
                (
                    obj.get("text")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    obj.get("targetLang")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .unwrap_or_else(|| default_lang.clone()),
                    obj.get("sourceLang")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("auto")
                        .to_string(),
                    obj.get("tabId")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from),
                )
            } else {
                let opt_obj = msg.args.get(2).and_then(|v| v.as_object());
                (
                    arg_str(&msg.args, 0),
                    msg.args
                        .get(1)
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .unwrap_or_else(|| default_lang.clone()),
                    opt_obj
                        .and_then(|o| o.get("sourceLang"))
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("auto")
                        .to_string(),
                    opt_obj
                        .and_then(|o| o.get("tabId"))
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from),
                )
            };
        let scoped_tab_id = requested_tab_id
            .as_deref()
            .or(self.tab_state.active_tab_id.as_deref());
        if let Some(id) = scoped_tab_id {
            if self.tabs.iter().all(|t| t.id != id) && requested_tab_id.is_some() {
                return IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    json!({
                        "ok": false,
                        "errorCode": TranslateErrorCode::Cancelled.as_str(),
                        "error": "Target tab is no longer open.",
                        "targetLang": raw_target_lang,
                    }),
                );
            }
        }
        let privacy_block = self.translation_privacy_block(scoped_tab_id, None);
        let (is_private, is_forgetful) = match privacy_block {
            Some(TranslateErrorCode::BlockedForgetful) => (false, true),
            Some(_) => (true, false),
            None => (false, false),
        };
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let proxy_err = proxy.clone();
        let ipc_err = ipc_id.clone();
        let lang_err = raw_target_lang.clone();
        if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
            let payload = match translator::translate_single_detailed(
                &text,
                &source_lang,
                &raw_target_lang,
                is_private,
                is_forgetful,
                None,
            ) {
                Ok(res) => json!({
                    "ok": true,
                    "translatedText": res.translated_text,
                    "detectedSourceLang": res.detected_source_lang,
                    "targetLang": res.target_lang,
                    "provider": res.provider,
                    "cached": res.cached,
                    "truncated": res.truncated,
                }),
                Err(err) => json!({
                    "ok": false,
                    "errorCode": err.code.as_str(),
                    "error": err.message,
                    "targetLang": raw_target_lang,
                }),
            };
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload,
            });
        }) {
            let _ = proxy_err.send_event(UserEvent::ResolveIpc {
                id: ipc_err,
                ok: true,
                payload: json!({
                    "ok": false,
                    "errorCode": TranslateErrorCode::Network.as_str(),
                    "error": format!("Translation queue saturated: {err}"),
                    "targetLang": lang_err,
                }),
            });
        }
        IpcReply::Deferred
    }

    pub(super) fn handle_media_control_deferred(&mut self, msg: &IpcMessage) -> Option<IpcReply> {
        let (tab_id, action) = parse_media_control_args(&msg.args);
        if !matches!(action.as_str(), "pip" | "play" | "pause" | "toggle") {
            return None;
        }
        let is_hibernated = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.is_hibernated)
            .unwrap_or(false);
        if is_hibernated {
            return Some(IpcReply::Immediate(
                msg.id.clone(),
                true,
                json!({ "ok": false, "error": "Tab is hibernated" }),
            ));
        }
        if !self.tab_state.tab_webviews.contains_key(&tab_id) {
            return Some(IpcReply::Immediate(
                msg.id.clone(),
                true,
                json!({ "ok": false, "error": "Tab has no active WebView" }),
            ));
        }
        let mut tabs_changed = self.resume_suspended_tab_if_needed(&tab_id);
        let has_pip = self
            .tab_state
            .tab_media_states
            .get(&tab_id)
            .is_some_and(|m| m.is_pip);
        if action != "pip" {
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                let has_known_media = tab.is_audible || tab.is_muted || tab.media_paused || has_pip;
                if let Some(next_paused) =
                    should_update_media_paused(has_known_media, tab.media_paused, &action)
                {
                    if tab.media_paused != next_paused {
                        tab.media_paused = next_paused;
                        tabs_changed = true;
                    }
                }
            }
        }
        if let Some(wv) = self.tab_state.tab_webviews.get(&tab_id) {
            webview2_hooks::control_tab_media_async(
                wv,
                tab_id,
                &action,
                msg.id.clone(),
                self.proxy.clone(),
            );
        }
        if tabs_changed {
            self.emit_tabs_now();
        }
        Some(IpcReply::Deferred)
    }

    pub(super) fn handle_media_redock_pip(&mut self, args: &[Value], window: &Window) -> Value {
        let tab_id = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
            obj.get("tabId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        } else {
            arg_str(args, 0)
        };
        if let Some((workspace_id, _needs_switch)) =
            plan_redock_pip(&self.tabs, &self.tab_state.active_workspace_id, &tab_id)
        {
            if let Some(wv) = self.tab_state.tab_webviews.get(&tab_id) {
                webview2_hooks::toggle_pip_for_tab(wv, tab_id.clone(), false, self.proxy.clone());
            }
            self.on_tab_media_state_changed(&tab_id, false);
            if window.is_minimized() {
                window.set_minimized(false);
            }
            if !window.is_visible() {
                window.set_visible(true);
            }
            window.set_focus();
            self.activate_tab(&tab_id, window);
            json!({
                "ok": true,
                "tabId": tab_id,
                "workspaceId": workspace_id,
            })
        } else {
            json!({
                "ok": false,
                "error": "Tab not found",
            })
        }
    }

    pub(super) fn handle_tab_translate_restore(&mut self, args: &[Value]) -> Value {
        let id = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
            obj.get("tabId")
                .and_then(|v| v.as_str())
                .map(String::from)
                .or_else(|| self.tab_state.active_tab_id.clone())
                .unwrap_or_default()
        } else {
            args.first()
                .and_then(|v| v.as_str())
                .map(String::from)
                .or_else(|| self.tab_state.active_tab_id.clone())
                .unwrap_or_default()
        };
        self.cancel_page_translation(&id, false, true);
        let rev = self.next_translate_revision(&id);
        let tab_url = self
            .tabs
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.url.clone())
            .unwrap_or_default();
        self.emit(
            "event:translate-state",
            build_translate_state_event(
                &id,
                false,
                "",
                "auto",
                None,
                TranslateRenderMode::Replace,
                TranslatePageStatus::Idle,
                0,
                0,
                0,
                None,
                None,
                &tab_url,
                "",
                rev,
            ),
        );
        json!({ "ok": true })
    }

    pub(super) fn handle_tab_translate(
        &mut self,
        args: &[Value],
        window: &Window,
    ) -> Result<Value, String> {
        let default_lang = self.default_translate_lang();
        let (id, target_lang) = parse_tab_and_lang_args(
            args,
            self.tab_state.active_tab_id.as_deref(),
            false,
            &default_lang,
        );
        if let Some(tab) = self.tabs.iter().find(|t| t.id == id).cloned() {
            if self
                .translation_privacy_block(Some(&tab.id), Some(&tab.url))
                .is_some()
            {
                return Err(
                    "External translation is disabled on Private, Strict-isolation, and Forgetful contexts."
                        .to_string(),
                );
            }
            if !tab.url.starts_with(INTERNAL_PROTOCOL) {
                let translate_url = build_google_translate_url(&tab.url, &target_lang);
                self.navigate(&id, &translate_url, window);
                return Ok(json!(true));
            }
        }
        Ok(json!(false))
    }

    pub(super) fn handle_media_list(&self) -> Value {
        let sessions: Vec<TabMediaInfo> = self
            .tabs
            .iter()
            .filter_map(|t| {
                let is_pip = self
                    .tab_state
                    .tab_media_states
                    .get(&t.id)
                    .map(|m| m.is_pip)
                    .unwrap_or(false);
                if !(t.is_audible || t.is_muted || t.media_paused || is_pip) {
                    return None;
                }
                Some(TabMediaInfo {
                    tab_id: t.id.clone(),
                    title: t.title.clone(),
                    url: t.url.clone(),
                    favicon: (!t.favicon.is_empty()).then(|| t.favicon.clone()),
                    is_audible: t.is_audible,
                    is_muted: t.is_muted,
                    is_paused: t.media_paused,
                    is_pip,
                    workspace_id: Some(t.workspace_id.clone()),
                })
            })
            .collect();
        json!(sessions)
    }

    pub(super) fn handle_media_mute_control(&mut self, args: &[Value]) -> Value {
        let (tab_id, action) = parse_media_control_args(args);
        let ok = match action.as_str() {
            "mute" | "unmute" => {
                let muted = action == "mute";
                if let Some(wv) = self.tab_state.tab_webviews.get(&tab_id) {
                    webview2_hooks::set_webview_muted(wv, muted);
                    if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                        t.is_muted = muted;
                    }
                    self.emit_tabs_now();
                    true
                } else {
                    false
                }
            }
            _ => false,
        };
        json!({ "ok": ok })
    }
}
