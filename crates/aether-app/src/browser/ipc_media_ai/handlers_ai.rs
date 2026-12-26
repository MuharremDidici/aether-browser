//! Deferred IPC handlers for AI chat, streaming, summarize, rewrite, screenshot, models, and cancel.

use super::super::{BrowserEngine, IpcMessage, IpcReply, PendingAiJob};
use super::ai_collectors::{
    is_internal_screenshot_url, is_skippable_context_url, parse_context_tab_ids,
    remove_multi_tab_collector, ResolvedTabContext,
};
use super::ai_core::{
    ai_concurrency_limit_error, ai_concurrency_saturated, ai_error_payload,
    apply_visual_attachment_policy_and_guard, attach_memory_to_messages,
    build_rewrite_messages_with_firewall, check_ai_page_context_allowed_strict,
    check_visual_attachment_policy, clear_ai_attachments, is_external_ai_provider,
    llm_endpoint_kind, mark_strict_isolation_ipc_id, parse_ai_attachments, parse_ai_messages,
    parse_ai_request_id, parse_captured_viewport_png, parse_draft_ai_config,
    reset_session_firewall, resolve_effective_ai_config, take_streaming_ipc_id,
    take_strict_isolation_ipc_id, try_acquire_ai_request_slot, validate_ai_stream_preflight,
    validate_ollama_list_models_endpoint, with_session_firewall, AiStreamPreflightRequest,
    CAPTURE_PRIVACY_CLOUD_ERROR,
};
use super::ai_workers::{
    cancel_active_ai_requests, spawn_ai_stream_worker, spawn_ai_sync_worker, AiWorkerContext,
};
use crate::events::UserEvent;
use crate::translator;
use crate::webview2_hooks;
use aether_core::models::AiPosture;
use aether_pilot::{
    enforce_llm_policy, LlmEndpointKind, PromptInjectionFirewall, TabPrivacyContext,
};
use serde_json::json;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use zeroize::Zeroizing;

pub(super) const AI_DISABLED_PURE_ERROR: &str = "AI Assistant is disabled in Pure mode";

impl BrowserEngine {
    pub(in crate::browser) fn ai_is_external_provider(provider: &str, endpoint: &str) -> bool {
        is_external_ai_provider(provider, endpoint)
    }

    pub(in crate::browser) fn ai_llm_endpoint_kind(
        provider: &str,
        endpoint: &str,
    ) -> LlmEndpointKind {
        llm_endpoint_kind(provider, endpoint)
    }

    pub(in crate::browser) fn ai_with_session_firewall<R>(
        f: impl FnOnce(&mut PromptInjectionFirewall) -> R,
    ) -> R {
        with_session_firewall(f)
    }

    pub(in crate::browser) fn ai_reset_session_firewall() {
        reset_session_firewall();
    }

    pub(super) fn is_ai_disabled_in_pure(&self) -> bool {
        let dormant = self.pilot_is_dormant();
        dormant || self.storage_lock().settings_ref().ai_posture == AiPosture::Pure
    }

    pub(super) fn is_active_workspace_private(&self) -> bool {
        let ws_id = &self.tab_state.active_workspace_id;
        ws_id == "ws-private"
            || self
                .tab_state
                .workspaces
                .iter()
                .find(|w| &w.id == ws_id)
                .is_some_and(|w| w.is_private)
    }

    pub(super) fn handle_ai_chat_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        let obj = msg.args.first().cloned().unwrap_or(json!({}));
        let request_id = parse_ai_request_id(&obj, &msg.id);
        if self.is_ai_disabled_in_pure() {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                ai_error_payload(false, &request_id, AI_DISABLED_PURE_ERROR, false),
            );
        }
        if ai_concurrency_saturated() {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                ai_error_payload(false, &request_id, &ai_concurrency_limit_error(), false),
            );
        }
        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.session
            .active_ai_requests
            .retain(|_, (_, f)| Arc::strong_count(f) > 1);
        let messages = parse_ai_messages(&obj);
        let attachments = match parse_ai_attachments(&obj) {
            Ok(list) => list,
            Err(err) => {
                return IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    ai_error_payload(false, &request_id, &err, false),
                );
            }
        };
        let include_ctx = obj
            .get("includePageContext")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let raw_ctx_tab_ids = parse_context_tab_ids(&obj);
        let draft_config = parse_draft_ai_config(&obj);
        let (tab_id, page_title, page_url, tab_is_private, tab_is_strict) =
            match self.resolve_ai_tab_context(&obj) {
                Ok(ctx) => ctx,
                Err(err) => {
                    return IpcReply::Immediate(
                        msg.id.clone(),
                        true,
                        ai_error_payload(false, &request_id, &err, false),
                    );
                }
            };
        let (provider, endpoint, forgetful_domains) = {
            let storage = self.storage_lock();
            let s = storage.settings_ref();
            let (p, ep, _, _) = resolve_effective_ai_config(s, draft_config.as_ref());
            (p, ep, s.shield.forgetful_domains.clone())
        };

        let context_tabs = if !raw_ctx_tab_ids.is_empty() {
            self.resolve_context_tabs(&raw_ctx_tab_ids)
        } else if include_ctx {
            if is_skippable_context_url(&page_url) {
                Vec::new()
            } else {
                vec![ResolvedTabContext {
                    tab_id: tab_id.clone(),
                    page_title: page_title.clone(),
                    page_url: page_url.clone(),
                    is_private: tab_is_private,
                    strict_isolation: tab_is_strict,
                }]
            }
        } else {
            Vec::new()
        };

        let (img_privacy, _img_taint_urls, img_unresolved) = self
            .resolve_attachment_privacy_and_taints(
                &attachments,
                tab_is_private,
                tab_is_strict,
                &page_url,
                &forgetful_domains,
            );
        if !attachments.is_empty() {
            let endpoint_kind = llm_endpoint_kind(&provider, &endpoint);
            if let Err(err) = check_visual_attachment_policy(
                &attachments,
                &img_privacy,
                &img_unresolved,
                endpoint_kind,
            ) {
                return IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    ai_error_payload(false, &request_id, &err, false),
                );
            }
            if context_tabs.is_empty() && !messages.iter().any(|(r, _)| r == "user") {
                return IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    ai_error_payload(
                        false,
                        &request_id,
                        "At least one user message is required when attaching images",
                        false,
                    ),
                );
            }
        }

        let any_private = tab_is_private
            || self.is_active_workspace_private()
            || context_tabs.iter().any(|t| t.is_private)
            || img_privacy.iter().any(|p| p.is_private);
        let memory_block = self.collect_memory_block(&obj, any_private);

        // Enforce Layer-2 privacy across EVERY context tab before dispatching or extracting.
        for t in &context_tabs {
            if let Err(err) = check_ai_page_context_allowed_strict(
                t.is_private,
                t.strict_isolation,
                &t.page_url,
                &provider,
                &endpoint,
                &forgetful_domains,
            ) {
                return IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    ai_error_payload(false, &request_id, &err, false),
                );
            }
        }

        let attachments = if !context_tabs.is_empty() {
            match self.queue_multi_tab_dom_extractions(
                msg.id.clone(),
                request_id.clone(),
                Arc::clone(&cancel_flag),
                messages.clone(),
                attachments,
                &context_tabs,
                &forgetful_domains,
                None,
                memory_block.clone(),
                draft_config.clone(),
                false,
            ) {
                Ok(()) => return IpcReply::Deferred,
                Err(returned_attachments) => returned_attachments,
            }
        } else {
            attachments
        };

        self.session.active_ai_requests.insert(
            request_id.clone(),
            (msg.id.clone(), Arc::clone(&cancel_flag)),
        );
        self.dispatch_ai_request_ready(
            msg.id.clone(),
            request_id,
            false,
            cancel_flag,
            draft_config,
            messages,
            attachments,
            Vec::new(),
            None,
            memory_block,
        );
        IpcReply::Deferred
    }

    pub(super) fn handle_ai_chat_stream_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        let obj = msg.args.first().cloned().unwrap_or(json!({}));
        let request_id = parse_ai_request_id(&obj, &msg.id);
        if self.is_ai_disabled_in_pure() {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                ai_error_payload(true, &request_id, AI_DISABLED_PURE_ERROR, false),
            );
        }
        let messages = parse_ai_messages(&obj);
        let attachments = match parse_ai_attachments(&obj) {
            Ok(list) => list,
            Err(err) => {
                return IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    ai_error_payload(true, &request_id, &err, false),
                );
            }
        };
        let include_ctx = obj
            .get("includePageContext")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let raw_ctx_tab_ids = parse_context_tab_ids(&obj);
        let summarize_lang = obj
            .get("summarizeLang")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let draft_config = parse_draft_ai_config(&obj);
        let (tab_id, page_title, page_url, tab_is_private, tab_is_strict) =
            match self.resolve_ai_tab_context(&obj) {
                Ok(ctx) => ctx,
                Err(err) => {
                    return IpcReply::Immediate(
                        msg.id.clone(),
                        true,
                        ai_error_payload(true, &request_id, &err, false),
                    );
                }
            };

        let settings = self.storage_lock().settings();
        let using_explicit_multi = !raw_ctx_tab_ids.is_empty();
        let (provider, endpoint, effective_model, raw_api_key) = {
            super::ai_core::set_ai_key_origins_data_dir(&self.runtime.data_dir);
            match validate_ai_stream_preflight(AiStreamPreflightRequest {
                settings: &settings,
                draft: draft_config.as_ref(),
                messages: &messages,
                include_ctx: include_ctx && !using_explicit_multi,
                summarize_lang: summarize_lang.as_deref(),
                tab_is_private,
                page_url: &page_url,
            }) {
                Ok(cfg) => cfg,
                Err(err) => {
                    return IpcReply::Immediate(
                        msg.id.clone(),
                        true,
                        ai_error_payload(true, &request_id, &err, false),
                    );
                }
            }
        };
        let api_key = Zeroizing::new(raw_api_key);

        let context_tabs = if using_explicit_multi {
            self.resolve_context_tabs(&raw_ctx_tab_ids)
        } else if include_ctx || summarize_lang.is_some() {
            if summarize_lang.is_none() && is_skippable_context_url(&page_url) {
                Vec::new()
            } else {
                vec![ResolvedTabContext {
                    tab_id: tab_id.clone(),
                    page_title: page_title.clone(),
                    page_url: page_url.clone(),
                    is_private: tab_is_private,
                    strict_isolation: tab_is_strict,
                }]
            }
        } else {
            Vec::new()
        };

        let endpoint_kind = llm_endpoint_kind(&provider, &endpoint);
        let (img_privacy, img_taint_urls, img_unresolved) = self
            .resolve_attachment_privacy_and_taints(
                &attachments,
                tab_is_private,
                tab_is_strict,
                &page_url,
                &settings.shield.forgetful_domains,
            );
        if !attachments.is_empty() {
            if let Err(err) = check_visual_attachment_policy(
                &attachments,
                &img_privacy,
                &img_unresolved,
                endpoint_kind,
            ) {
                return IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    ai_error_payload(true, &request_id, &err, false),
                );
            }
            if context_tabs.is_empty()
                && summarize_lang.is_none()
                && !messages.iter().any(|(r, _)| r == "user")
            {
                return IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    ai_error_payload(
                        true,
                        &request_id,
                        "At least one user message is required when attaching images",
                        false,
                    ),
                );
            }
        }

        for t in &context_tabs {
            if let Err(err) = check_ai_page_context_allowed_strict(
                t.is_private,
                t.strict_isolation,
                &t.page_url,
                &provider,
                &endpoint,
                &settings.shield.forgetful_domains,
            ) {
                return IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    ai_error_payload(true, &request_id, &err, false),
                );
            }
        }
        let any_private = tab_is_private
            || self.is_active_workspace_private()
            || context_tabs.iter().any(|t| t.is_private)
            || img_privacy.iter().any(|p| p.is_private);
        let memory_block = self.collect_memory_block(&obj, any_private);

        if ai_concurrency_saturated() {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                ai_error_payload(true, &request_id, &ai_concurrency_limit_error(), false),
            );
        }

        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.session
            .active_ai_requests
            .retain(|_, (_, f)| Arc::strong_count(f) > 1);

        let attachments = if !context_tabs.is_empty() {
            match self.queue_multi_tab_dom_extractions(
                msg.id.clone(),
                request_id.clone(),
                Arc::clone(&cancel_flag),
                messages.clone(),
                attachments,
                &context_tabs,
                &settings.shield.forgetful_domains,
                summarize_lang.clone(),
                memory_block.clone(),
                draft_config,
                true,
            ) {
                Ok(()) => return IpcReply::Deferred,
                Err(returned_attachments) => {
                    if summarize_lang.is_some() {
                        return IpcReply::Immediate(
                            msg.id.clone(),
                            true,
                            ai_error_payload(
                                true,
                                &request_id,
                                "No active web page to summarize",
                                false,
                            ),
                        );
                    }
                    returned_attachments
                }
            }
        } else {
            attachments
        };

        let messages = match with_session_firewall(|fw| {
            apply_visual_attachment_policy_and_guard(
                attach_memory_to_messages(messages, memory_block.as_deref()),
                &attachments,
                &img_privacy,
                &img_taint_urls,
                &img_unresolved,
                endpoint_kind,
                fw,
            )
        }) {
            Ok(msgs) => msgs,
            Err(err) => {
                return IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    ai_error_payload(true, &request_id, &err, false),
                );
            }
        };
        let concurrency_guard = match try_acquire_ai_request_slot() {
            Ok(guard) => guard,
            Err(err) => {
                return IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    ai_error_payload(true, &request_id, &err, false),
                );
            }
        };
        self.session.active_ai_requests.insert(
            request_id.clone(),
            (msg.id.clone(), Arc::clone(&cancel_flag)),
        );
        spawn_ai_stream_worker(
            AiWorkerContext {
                proxy: self.proxy.clone(),
                cancel_flag,
                provider: provider.clone(),
                endpoint,
                model: effective_model.clone(),
                api_key,
                messages,
                attachments,
                concurrency_guard,
            },
            self.window_id,
            request_id.clone(),
        );
        IpcReply::Immediate(
            msg.id.clone(),
            true,
            json!({
                "ok": true,
                "requestId": request_id,
                "streaming": true,
                "provider": provider,
                "model": effective_model,
            }),
        )
    }

    pub(super) fn handle_ai_summarize_tab_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        let obj = msg.args.first().cloned().unwrap_or(json!({}));
        let request_id = parse_ai_request_id(&obj, &msg.id);
        if self.is_ai_disabled_in_pure() {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                ai_error_payload(false, &request_id, AI_DISABLED_PURE_ERROR, false),
            );
        }
        if ai_concurrency_saturated() {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                ai_error_payload(false, &request_id, &ai_concurrency_limit_error(), false),
            );
        }
        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.session
            .active_ai_requests
            .retain(|_, (_, f)| Arc::strong_count(f) > 1);
        let (tab_id, page_title, page_url, tab_is_private, tab_is_strict) =
            match self.resolve_ai_tab_context(&obj) {
                Ok(ctx) => ctx,
                Err(err) => {
                    return IpcReply::Immediate(
                        msg.id.clone(),
                        true,
                        ai_error_payload(false, &request_id, &err, false),
                    );
                }
            };
        let lang = obj
            .get("language")
            .and_then(|v| v.as_str())
            .map(String::from)
            .unwrap_or_else(|| self.storage_lock().settings().language);

        let (provider, endpoint, forgetful_domains) = {
            let storage = self.storage_lock();
            let s = storage.settings_ref();
            (
                s.ai_provider.clone(),
                s.ai_endpoint.clone(),
                s.shield.forgetful_domains.clone(),
            )
        };
        if let Err(err) = check_ai_page_context_allowed_strict(
            tab_is_private,
            tab_is_strict,
            &page_url,
            &provider,
            &endpoint,
            &forgetful_domains,
        ) {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                ai_error_payload(false, &request_id, &err, false),
            );
        }
        mark_strict_isolation_ipc_id(&msg.id, tab_is_strict);

        let job = PendingAiJob {
            ipc_id: msg.id.clone(),
            request_id: request_id.clone(),
            cancel_flag,
            tab_id,
            messages: Vec::new(),
            page_title,
            page_url,
            summarize_lang: Some(lang.clone()),
            is_private: tab_is_private,
            draft_config: None,
        };
        if self.queue_ai_dom_extraction(job, lang, false) {
            return IpcReply::Deferred;
        }
        let _ = take_strict_isolation_ipc_id(&msg.id);
        IpcReply::Immediate(
            msg.id.clone(),
            true,
            ai_error_payload(false, &request_id, "No active web page to summarize", false),
        )
    }

    pub(super) fn handle_ai_rewrite_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        let obj = msg.args.first().cloned().unwrap_or(json!({}));
        let request_id = parse_ai_request_id(&obj, &msg.id);
        if self.is_ai_disabled_in_pure() {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                ai_error_payload(false, &request_id, AI_DISABLED_PURE_ERROR, false),
            );
        }
        if ai_concurrency_saturated() {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                ai_error_payload(false, &request_id, &ai_concurrency_limit_error(), false),
            );
        }
        let text = obj.get("text").and_then(|v| v.as_str()).unwrap_or("");
        let mode = obj
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or("improve");
        let custom_prompt = obj.get("customPrompt").and_then(|v| v.as_str());
        let lang = obj.get("lang").and_then(|v| v.as_str());
        let draft_config = parse_draft_ai_config(&obj);
        let (_, _, page_url, tab_is_private, tab_is_strict) =
            match self.resolve_ai_tab_context(&obj) {
                Ok(ctx) => ctx,
                Err(err) => {
                    return IpcReply::Immediate(
                        msg.id.clone(),
                        true,
                        ai_error_payload(false, &request_id, &err, false),
                    );
                }
            };
        super::ai_core::set_ai_key_origins_data_dir(&self.runtime.data_dir);
        let settings = self.storage_lock().settings();
        let (provider, endpoint, model, raw_api_key) =
            resolve_effective_ai_config(&settings, draft_config.as_ref());
        let api_key = Zeroizing::new(raw_api_key);
        let is_forgetful = super::super::forgetful::is_url_forgetful(
            &page_url,
            &settings.shield.forgetful_domains,
        );
        let active_ws_strict = self
            .tab_state
            .workspaces
            .iter()
            .find(|w| w.id == self.tab_state.active_workspace_id)
            .is_some_and(|w| w.strict_isolation);
        let tab_privacy = TabPrivacyContext {
            is_private: tab_is_private || self.is_active_workspace_private(),
            is_forgetful,
            strict_isolation: tab_is_strict || active_ws_strict,
        };
        let endpoint_kind = llm_endpoint_kind(&provider, &endpoint);
        let messages = match with_session_firewall(|fw| {
            build_rewrite_messages_with_firewall(
                text,
                mode,
                custom_prompt,
                lang,
                &page_url,
                &tab_privacy,
                endpoint_kind,
                fw,
            )
        }) {
            Ok((msgs, _spotlight)) => msgs,
            Err(err) => {
                return IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    ai_error_payload(false, &request_id, &err, false),
                );
            }
        };
        if let Err(err) =
            translator::validate_ai_chat_preflight(&provider, &endpoint, &api_key, &messages, false)
        {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                ai_error_payload(false, &request_id, &err, false),
            );
        }
        let concurrency_guard = match try_acquire_ai_request_slot() {
            Ok(guard) => guard,
            Err(err) => {
                return IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    ai_error_payload(false, &request_id, &err, false),
                );
            }
        };
        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.session
            .active_ai_requests
            .retain(|_, (_, f)| Arc::strong_count(f) > 1);
        self.session.active_ai_requests.insert(
            request_id.clone(),
            (msg.id.clone(), Arc::clone(&cancel_flag)),
        );
        spawn_ai_sync_worker(
            AiWorkerContext {
                proxy: self.proxy.clone(),
                cancel_flag,
                provider,
                endpoint,
                model,
                api_key,
                messages,
                attachments: Vec::new(),
                concurrency_guard,
            },
            msg.id.clone(),
        );
        IpcReply::Deferred
    }

    pub(in crate::browser) fn handle_ai_capture_tab_screenshot_deferred(
        &mut self,
        msg: &IpcMessage,
    ) -> IpcReply {
        if self.is_ai_disabled_in_pure() {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                json!({ "ok": false, "error": AI_DISABLED_PURE_ERROR }),
            );
        }
        let obj = msg.args.first();
        let tab_id = obj
            .and_then(|v| {
                v.as_str()
                    .or_else(|| v.get("tabId").and_then(|t| t.as_str()))
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| self.tab_state.active_tab_id.clone())
            .unwrap_or_default();
        let draft_config = obj.and_then(parse_draft_ai_config);

        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id) else {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                json!({ "ok": false, "error": "Tab not found" }),
            );
        };
        let locked_ids = self.locked_workspace_ids();
        if locked_ids.iter().any(|id| *id == tab.workspace_id.as_str()) {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                json!({ "ok": false, "error": "Cannot capture screenshot from a locked workspace" }),
            );
        }
        if is_internal_screenshot_url(&tab.url) {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                json!({ "ok": false, "error": "Cannot capture screenshot of an internal browser page" }),
            );
        }

        let (ws_private, ws_strict) = self
            .tab_state
            .workspaces
            .iter()
            .find(|w| w.id == tab.workspace_id)
            .map(|w| (w.is_private || w.id == "ws-private", w.strict_isolation))
            .unwrap_or((tab.workspace_id == "ws-private", false));
        let is_private = tab.is_private || ws_private;
        let tab_url = tab.url.clone();
        let (provider, endpoint, forgetful_domains) = {
            let storage = self.storage_lock();
            let s = storage.settings_ref();
            let (p, ep, _, _) = resolve_effective_ai_config(s, draft_config.as_ref());
            (p, ep, s.shield.forgetful_domains.clone())
        };
        let is_forgetful = super::super::forgetful::is_url_forgetful(&tab_url, &forgetful_domains);
        let privacy = TabPrivacyContext {
            is_private,
            is_forgetful,
            strict_isolation: ws_strict,
        };
        let endpoint_kind = llm_endpoint_kind(&provider, &endpoint);
        if aether_pilot::is_file_url(&tab_url) && !endpoint_kind.is_local_only() {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                json!({
                    "ok": false,
                    "error": "Local file:// page screenshots are blocked for cloud AI providers. Switch to a local vision model (Ollama).",
                }),
            );
        }
        if enforce_llm_policy(&privacy, endpoint_kind).is_err() {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                json!({ "ok": false, "error": CAPTURE_PRIVACY_CLOUD_ERROR }),
            );
        }

        if !self.tab_state.tab_webviews.contains_key(&tab_id) {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                json!({ "ok": false, "error": "Tab has no active WebView to capture" }),
            );
        }
        self.resume_suspended_tab_if_needed(&tab_id);
        let Some(wv) = self.tab_state.tab_webviews.get(&tab_id) else {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                json!({ "ok": false, "error": "Tab has no active WebView to capture" }),
            );
        };

        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let source_tab_id = tab_id;
        let taint_url = tab_url;
        webview2_hooks::cdp::capture_viewport_screenshot_raw_cdp(wv, move |raw_opt| {
            let proxy_err = proxy.clone();
            let ipc_err = ipc_id.clone();
            if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
                let payload = parse_captured_viewport_png(raw_opt, &source_tab_id, is_private);
                if payload.get("ok").and_then(serde_json::Value::as_bool) == Some(true)
                    && (aether_pilot::is_http_or_https_url(&taint_url)
                        || aether_pilot::is_file_url(&taint_url))
                {
                    BrowserEngine::ai_with_session_firewall(|fw| {
                        let _ = fw.taint_tracker.mark_tainted(&taint_url);
                    });
                }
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
                        "error": format!("Screenshot processing queue saturated: {err}"),
                    }),
                });
            }
        });
        IpcReply::Deferred
    }

    pub(super) fn handle_ai_list_models_deferred(&self, msg: &IpcMessage) -> IpcReply {
        if self.is_ai_disabled_in_pure() {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                json!({ "ok": false, "models": [], "error": AI_DISABLED_PURE_ERROR }),
            );
        }
        let requested_endpoint = msg
            .args
            .first()
            .and_then(|v| {
                v.as_str()
                    .or_else(|| v.get("endpoint").and_then(|e| e.as_str()))
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let raw_endpoint =
            requested_endpoint.unwrap_or_else(|| self.storage_lock().settings().ai_endpoint);
        let endpoint = match validate_ollama_list_models_endpoint(&raw_endpoint) {
            Ok(valid) => valid,
            Err(err) => {
                return IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    json!({ "ok": false, "models": [], "error": err }),
                );
            }
        };
        let ipc_id = msg.id.clone();
        let proxy = self.proxy.clone();
        let proxy_err = proxy.clone();
        let ipc_err = ipc_id.clone();
        if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
            let payload = match translator::list_ollama_models_sync(&endpoint) {
                Ok(models) => json!({ "ok": true, "models": models }),
                Err(err) => json!({ "ok": false, "models": [], "error": err }),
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
                    "models": [],
                    "error": format!("Background pool unavailable: {err}"),
                }),
            });
        }
        IpcReply::Deferred
    }

    pub(super) fn handle_ai_cancel_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        let req_id = msg.args.first().and_then(|v| {
            v.as_str()
                .or_else(|| v.get("requestId").and_then(|r| r.as_str()))
        });
        let cancelled_ids = cancel_active_ai_requests(
            &mut self.session.active_ai_requests,
            &mut self.session.pending_ai_jobs,
            req_id,
        );
        let any_cancelled = !cancelled_ids.is_empty();
        for cid in cancelled_ids {
            let _ = remove_multi_tab_collector(&cid);
            clear_ai_attachments(&cid);
            let _ = take_strict_isolation_ipc_id(&cid);
            let is_stream = take_streaming_ipc_id(&cid);
            let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                id: cid.clone(),
                ok: true,
                payload: ai_error_payload(
                    is_stream,
                    req_id.unwrap_or(&cid),
                    "Request cancelled",
                    true,
                ),
            });
        }
        IpcReply::Immediate(msg.id.clone(), true, json!(any_cancelled))
    }
}
