use super::super::{BrowserEngine, IpcMessage, IpcReply, PendingAiJob, AI_EXTRACT_PREFIX};
use super::ai_core::{
    ai_concurrency_limit_error, ai_concurrency_saturated, ai_error_payload,
    build_ai_messages_with_firewall, check_ai_page_context_allowed_strict, llm_endpoint_kind,
    mark_streaming_ipc_id, mark_strict_isolation_ipc_id, parse_ai_messages, parse_ai_request_id,
    parse_draft_ai_config, resolve_effective_ai_config, take_streaming_ipc_id,
    take_strict_isolation_ipc_id, try_acquire_ai_request_slot, validate_ai_stream_preflight,
    validate_ollama_list_models_endpoint, with_session_firewall, AiStreamPreflightRequest,
};
use super::ai_workers::{
    cancel_active_ai_requests, spawn_ai_stream_worker, spawn_ai_sync_worker, AiPageContextRequest,
    AiWorkerContext,
};
use crate::events::UserEvent;
use crate::translator;
use crate::webview2_hooks;
use aether_pilot::TabPrivacyContext;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

impl BrowserEngine {
    pub fn on_ai_page_context_ready(&self, req: AiPageContextRequest) {
        let AiPageContextRequest {
            ipc_id,
            request_id,
            cancel_flag,
            messages,
            page_title,
            page_url,
            page_text,
            summarize_lang,
            tab_is_private,
            draft_config,
        } = req;
        let is_stream = take_streaming_ipc_id(&ipc_id);
        let tab_is_strict = take_strict_isolation_ipc_id(&ipc_id)
            || self
                .tabs
                .iter()
                .find(|t| !page_url.is_empty() && t.url == page_url)
                .and_then(|t| {
                    self.tab_state
                        .workspaces
                        .iter()
                        .find(|w| w.id == t.workspace_id)
                })
                .is_some_and(|w| w.strict_isolation);
        let proxy = self.proxy.clone();
        if cancel_flag.load(Ordering::Acquire) {
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload: ai_error_payload(is_stream, &request_id, "Request cancelled", true),
            });
            return;
        }
        let settings = self.storage_lock().settings();
        let (provider, endpoint, model, api_key) =
            resolve_effective_ai_config(&settings, draft_config.as_ref());
        let is_forgetful = super::super::forgetful::is_url_forgetful(
            &page_url,
            &settings.shield.forgetful_domains,
        );
        let tab_privacy = TabPrivacyContext {
            is_private: tab_is_private,
            is_forgetful,
            strict_isolation: tab_is_strict,
        };
        let endpoint_kind = llm_endpoint_kind(&provider, &endpoint);
        let messages = match with_session_firewall(|fw| {
            build_ai_messages_with_firewall(
                messages,
                &page_title,
                &page_url,
                &page_text,
                summarize_lang.as_deref(),
                &tab_privacy,
                endpoint_kind,
                fw,
            )
        }) {
            Ok((msgs, _spotlight)) => msgs,
            Err(_) => {
                let err = "Page context from private or forgetful (or strict-isolation) tabs cannot be sent to external cloud AI providers. Use a local Ollama endpoint instead.";
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: ai_error_payload(is_stream, &request_id, err, false),
                });
                return;
            }
        };
        let concurrency_guard = match try_acquire_ai_request_slot() {
            Ok(guard) => guard,
            Err(err) => {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: ai_error_payload(is_stream, &request_id, &err, false),
                });
                return;
            }
        };

        if is_stream {
            let effective_model = translator::effective_ai_model(&provider, &model);
            spawn_ai_stream_worker(
                AiWorkerContext {
                    proxy: proxy.clone(),
                    cancel_flag,
                    provider: provider.clone(),
                    endpoint,
                    model: effective_model.clone(),
                    api_key,
                    messages,
                    concurrency_guard,
                },
                self.window_id,
                request_id.clone(),
            );
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload: json!({
                    "ok": true,
                    "requestId": request_id,
                    "streaming": true,
                    "provider": provider,
                    "model": effective_model,
                }),
            });
            return;
        }

        spawn_ai_sync_worker(
            AiWorkerContext {
                proxy,
                cancel_flag,
                provider,
                endpoint,
                model,
                api_key,
                messages,
                concurrency_guard,
            },
            ipc_id,
        );
    }

    fn queue_ai_dom_extraction(
        &mut self,
        job: PendingAiJob,
        extract_lang: String,
        is_stream: bool,
    ) -> bool {
        if !self.tab_state.tab_webviews.contains_key(&job.tab_id) {
            return false;
        }
        self.resume_suspended_tab_if_needed(&job.tab_id);
        self.session.active_ai_requests.insert(
            job.request_id.clone(),
            (job.ipc_id.clone(), Arc::clone(&job.cancel_flag)),
        );
        if is_stream {
            mark_streaming_ipc_id(&job.ipc_id);
        }
        let tab_id = job.tab_id.clone();
        let token = format!("{AI_EXTRACT_PREFIX}{}", job.ipc_id);
        self.session.pending_ai_jobs.insert(token.clone(), job);
        if let Some(wv) = self.tab_state.tab_webviews.get(&tab_id) {
            webview2_hooks::extract_translatable_nodes_async(
                wv,
                tab_id,
                extract_lang,
                token,
                self.proxy.clone(),
            );
            true
        } else {
            false
        }
    }

    fn resolve_ai_tab_context(&self, obj: &Value) -> (String, String, String, bool, bool) {
        let tab_id = obj
            .get("tabId")
            .and_then(|v| v.as_str())
            .map(String::from)
            .or_else(|| self.tab_state.active_tab_id.clone())
            .unwrap_or_default();
        let (page_title, page_url, tab_is_private, tab_is_strict) = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| {
                let strict = self
                    .tab_state
                    .workspaces
                    .iter()
                    .find(|w| w.id == t.workspace_id)
                    .is_some_and(|w| w.strict_isolation);
                (t.title.clone(), t.url.clone(), t.is_private, strict)
            })
            .unwrap_or_default();
        (tab_id, page_title, page_url, tab_is_private, tab_is_strict)
    }

    pub(super) fn handle_ai_chat_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        if ai_concurrency_saturated() {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                ai_error_payload(false, &msg.id, &ai_concurrency_limit_error(), false),
            );
        }
        let obj = msg.args.first().cloned().unwrap_or(json!({}));
        let request_id = parse_ai_request_id(&obj, &msg.id);
        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.session
            .active_ai_requests
            .retain(|_, (_, f)| Arc::strong_count(f) > 1);
        let messages = parse_ai_messages(&obj);
        let include_ctx = obj
            .get("includePageContext")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let draft_config = parse_draft_ai_config(&obj);
        let (tab_id, page_title, page_url, tab_is_private, tab_is_strict) =
            self.resolve_ai_tab_context(&obj);
        mark_strict_isolation_ipc_id(&msg.id, tab_is_strict);

        if include_ctx {
            let (provider, endpoint, forgetful_domains) = {
                let storage = self.storage_lock();
                let s = storage.settings_ref();
                let (p, ep, _, _) = resolve_effective_ai_config(s, draft_config.as_ref());
                (p, ep, s.shield.forgetful_domains.clone())
            };
            if let Err(err) = check_ai_page_context_allowed_strict(
                tab_is_private,
                tab_is_strict,
                &page_url,
                &provider,
                &endpoint,
                &forgetful_domains,
            ) {
                let _ = take_strict_isolation_ipc_id(&msg.id);
                return IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    ai_error_payload(false, &request_id, &err, false),
                );
            }
            let job = PendingAiJob {
                ipc_id: msg.id.clone(),
                request_id: request_id.clone(),
                cancel_flag: Arc::clone(&cancel_flag),
                tab_id,
                messages: messages.clone(),
                page_title: page_title.clone(),
                page_url: page_url.clone(),
                summarize_lang: None,
                is_private: tab_is_private,
                draft_config: draft_config.clone(),
            };
            if self.queue_ai_dom_extraction(job, String::new(), false) {
                return IpcReply::Deferred;
            }
        }

        self.session.active_ai_requests.insert(
            request_id.clone(),
            (msg.id.clone(), Arc::clone(&cancel_flag)),
        );
        self.on_ai_page_context_ready(AiPageContextRequest {
            ipc_id: msg.id.clone(),
            request_id,
            cancel_flag,
            messages,
            page_title,
            page_url,
            page_text: String::new(),
            summarize_lang: None,
            tab_is_private,
            draft_config,
        });
        IpcReply::Deferred
    }

    pub(super) fn handle_ai_chat_stream_deferred(&mut self, msg: &IpcMessage) -> IpcReply {
        let obj = msg.args.first().cloned().unwrap_or(json!({}));
        let request_id = parse_ai_request_id(&obj, &msg.id);
        let messages = parse_ai_messages(&obj);
        let include_ctx = obj
            .get("includePageContext")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let summarize_lang = obj
            .get("summarizeLang")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let draft_config = parse_draft_ai_config(&obj);
        let (tab_id, page_title, page_url, tab_is_private, tab_is_strict) =
            self.resolve_ai_tab_context(&obj);

        let settings = self.storage_lock().settings();
        let (provider, endpoint, effective_model, api_key) =
            match validate_ai_stream_preflight(AiStreamPreflightRequest {
                settings: &settings,
                draft: draft_config.as_ref(),
                messages: &messages,
                include_ctx,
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
            };
        if include_ctx || summarize_lang.is_some() {
            if let Err(err) = check_ai_page_context_allowed_strict(
                tab_is_private,
                tab_is_strict,
                &page_url,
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
        mark_strict_isolation_ipc_id(&msg.id, tab_is_strict);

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

        if include_ctx || summarize_lang.is_some() {
            let extract_lang = summarize_lang.clone().unwrap_or_default();
            let job = PendingAiJob {
                ipc_id: msg.id.clone(),
                request_id: request_id.clone(),
                cancel_flag: Arc::clone(&cancel_flag),
                tab_id,
                messages: messages.clone(),
                page_title,
                page_url,
                summarize_lang: summarize_lang.clone(),
                is_private: tab_is_private,
                draft_config,
            };
            if self.queue_ai_dom_extraction(job, extract_lang, true) {
                return IpcReply::Deferred;
            }
            if summarize_lang.is_some() {
                return IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    ai_error_payload(true, &request_id, "No active web page to summarize", false),
                );
            }
        }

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
        if ai_concurrency_saturated() {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                ai_error_payload(false, &msg.id, &ai_concurrency_limit_error(), false),
            );
        }
        let obj = msg.args.first().cloned().unwrap_or(json!({}));
        let request_id = parse_ai_request_id(&obj, &msg.id);
        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.session
            .active_ai_requests
            .retain(|_, (_, f)| Arc::strong_count(f) > 1);
        let (tab_id, page_title, page_url, tab_is_private, tab_is_strict) =
            self.resolve_ai_tab_context(&obj);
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
        IpcReply::Immediate(
            msg.id.clone(),
            true,
            ai_error_payload(false, &request_id, "No active web page to summarize", false),
        )
    }

    pub(super) fn handle_ai_list_models_deferred(&self, msg: &IpcMessage) -> IpcReply {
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
        std::thread::spawn(move || {
            let payload = match translator::list_ollama_models_sync(&endpoint) {
                Ok(models) => json!({ "ok": true, "models": models }),
                Err(err) => json!({ "ok": false, "models": [], "error": err }),
            };
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload,
            });
        });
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
