//! AI page-context gathering, attachment privacy/taint checks, and worker dispatch.

use super::super::{BrowserEngine, DraftAiConfig, PendingAiJob, AI_EXTRACT_PREFIX};
use super::ai_collectors::{
    encode_multi_tab_request_id, insert_multi_tab_collector, is_skippable_context_url,
    parse_multi_tab_slot, remove_multi_tab_collector, MultiTabCollector, MultiTabSlot,
    ResolvedTabContext, MULTI_TAB_COLLECTORS,
};
use super::ai_core::{
    ai_error_payload, apply_visual_attachment_policy_and_guard, build_ai_messages_with_firewall,
    build_ai_messages_with_multi_tab_firewall, check_visual_attachment_policy,
    clear_ai_attachments, format_memory_preferences_block, is_http_or_https_url, llm_endpoint_kind,
    mark_streaming_ipc_id, resolve_effective_ai_config, store_ai_attachments, take_ai_attachments,
    take_streaming_ipc_id, take_strict_isolation_ipc_id, try_acquire_ai_request_slot,
    with_session_firewall, TabContextInput, MAX_CONTEXT_TABS, MULTI_TAB_CONTEXT_CHAR_LIMIT,
    SINGLE_TAB_CONTEXT_CHAR_LIMIT,
};
use super::ai_workers::{
    spawn_ai_stream_worker, spawn_ai_sync_worker, AiPageContextRequest, AiWorkerContext,
};
use super::handlers_ai::AI_DISABLED_PURE_ERROR;
use crate::events::UserEvent;
use crate::translator::{self, AiImageAttachment};
use crate::webview2_hooks;
use aether_pilot::TabPrivacyContext;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;
use zeroize::Zeroizing;

impl BrowserEngine {
    pub(super) fn collect_memory_block(&self, obj: &Value, any_private: bool) -> Option<String> {
        let include_memory = obj
            .get("includeMemory")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        if !include_memory || any_private || self.pilot_is_dormant() {
            return None;
        }
        let facts = {
            let slot = self.pilot_lock();
            slot.runtime()
                .map(|rt| rt.memory.search(""))
                .unwrap_or_default()
        };
        format_memory_preferences_block(&facts, any_private)
    }

    pub(super) fn resolve_context_tabs(&self, raw_ids: &[String]) -> Vec<ResolvedTabContext> {
        let locked: HashSet<String> = self
            .locked_workspace_ids()
            .into_iter()
            .map(String::from)
            .collect();
        let mut out = Vec::new();
        for id in raw_ids {
            if out.len() >= MAX_CONTEXT_TABS {
                break;
            }
            let Some(tab) = self.tabs.iter().find(|t| &t.id == id) else {
                continue;
            };
            if locked.contains(tab.workspace_id.as_str()) || is_skippable_context_url(&tab.url) {
                continue;
            }
            let (ws_private, strict_isolation) = self
                .tab_state
                .workspaces
                .iter()
                .find(|w| w.id == tab.workspace_id)
                .map(|w| (w.is_private || w.id == "ws-private", w.strict_isolation))
                .unwrap_or((tab.workspace_id == "ws-private", false));
            out.push(ResolvedTabContext {
                tab_id: tab.id.clone(),
                page_title: tab.title.clone(),
                page_url: tab.url.clone(),
                is_private: tab.is_private || ws_private,
                strict_isolation,
            });
        }
        out
    }

    pub(super) fn resolve_attachment_privacy_and_taints(
        &self,
        attachments: &[AiImageAttachment],
        active_tab_is_private: bool,
        active_tab_is_strict: bool,
        active_page_url: &str,
        forgetful_domains: &[String],
    ) -> (Vec<TabPrivacyContext>, Vec<String>, Vec<String>) {
        if attachments.is_empty() {
            return (Vec::new(), Vec::new(), Vec::new());
        }
        let mut privacy_contexts = Vec::new();
        let mut taint_urls = Vec::new();
        let mut unresolved = Vec::new();
        let locked: HashSet<String> = self
            .locked_workspace_ids()
            .into_iter()
            .map(String::from)
            .collect();

        let active_ws_private = self.is_active_workspace_private();
        let active_ws_strict = self
            .tab_state
            .workspaces
            .iter()
            .find(|w| w.id == self.tab_state.active_workspace_id)
            .is_some_and(|w| w.strict_isolation);
        let active_is_private = active_tab_is_private || active_ws_private;
        let active_is_strict = active_tab_is_strict || active_ws_strict;
        let active_is_forgetful =
            super::super::forgetful::is_url_forgetful(active_page_url, forgetful_domains);
        let any_untagged = attachments.iter().any(|a| {
            a.source_tab_id
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
        });
        if active_is_private || active_is_strict || (any_untagged && active_is_forgetful) {
            privacy_contexts.push(TabPrivacyContext {
                is_private: active_is_private,
                is_forgetful: active_is_forgetful,
                strict_isolation: active_is_strict,
            });
        }

        let mut seen_ids = HashSet::new();
        for att in attachments {
            let Some(sid) = att
                .source_tab_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            if !seen_ids.insert(sid.to_string()) {
                continue;
            }
            let Some(tab) = self.tabs.iter().find(|t| t.id == sid) else {
                unresolved.push(sid.to_string());
                continue;
            };
            if locked.contains(tab.workspace_id.as_str()) {
                unresolved.push(sid.to_string());
                continue;
            }
            let (ws_private, ws_strict) = self
                .tab_state
                .workspaces
                .iter()
                .find(|w| w.id == tab.workspace_id)
                .map(|w| (w.is_private || w.id == "ws-private", w.strict_isolation))
                .unwrap_or((tab.workspace_id == "ws-private", false));
            privacy_contexts.push(TabPrivacyContext {
                is_private: tab.is_private || ws_private,
                is_forgetful: super::super::forgetful::is_url_forgetful(
                    &tab.url,
                    forgetful_domains,
                ),
                strict_isolation: ws_strict,
            });
            if is_http_or_https_url(&tab.url) || aether_pilot::is_file_url(&tab.url) {
                taint_urls.push(tab.url.clone());
            }
        }
        (privacy_contexts, taint_urls, unresolved)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn dispatch_ai_request_ready(
        &self,
        ipc_id: String,
        request_id: String,
        is_stream: bool,
        cancel_flag: Arc<AtomicBool>,
        draft_config: Option<DraftAiConfig>,
        messages: Vec<(String, String)>,
        attachments: Vec<AiImageAttachment>,
        tabs: Vec<TabContextInput>,
        summarize_lang: Option<String>,
        memory_block: Option<String>,
    ) {
        clear_ai_attachments(&ipc_id);
        let proxy = self.proxy.clone();
        if cancel_flag.load(Ordering::Acquire) {
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload: ai_error_payload(is_stream, &request_id, "Request cancelled", true),
            });
            return;
        }
        if self.is_ai_disabled_in_pure() {
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload: ai_error_payload(is_stream, &request_id, AI_DISABLED_PURE_ERROR, false),
            });
            return;
        }
        super::ai_core::set_ai_key_origins_data_dir(&self.runtime.data_dir);
        let settings = self.storage_lock().settings();
        let (provider, endpoint, model, raw_api_key) =
            resolve_effective_ai_config(&settings, draft_config.as_ref());
        let api_key = Zeroizing::new(raw_api_key);
        let endpoint_kind = llm_endpoint_kind(&provider, &endpoint);
        let (_, _, active_url, active_private, active_strict) =
            match self.resolve_ai_tab_context(&json!({})) {
                Ok(ctx) => ctx,
                Err(err) => {
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: ai_error_payload(is_stream, &request_id, &err, false),
                    });
                    return;
                }
            };
        let (img_privacy, img_taint_urls, img_unresolved) = self
            .resolve_attachment_privacy_and_taints(
                &attachments,
                active_private,
                active_strict,
                &active_url,
                &settings.shield.forgetful_domains,
            );
        let effective_memory = if tabs.iter().any(|t| t.privacy.is_private)
            || img_privacy.iter().any(|p| p.is_private)
        {
            None
        } else {
            memory_block.as_deref()
        };
        let messages = match with_session_firewall(|fw| {
            // Check attachment Layer-2 policy up front before tainting any tab origin.
            check_visual_attachment_policy(
                &attachments,
                &img_privacy,
                &img_unresolved,
                endpoint_kind,
            )?;
            let (msgs, _spotlights) = build_ai_messages_with_multi_tab_firewall(
                messages,
                &tabs,
                summarize_lang.as_deref(),
                effective_memory,
                endpoint_kind,
                fw,
            )
            .map_err(|_| {
                "Page context from private or forgetful (or strict-isolation) tabs cannot be sent to external cloud AI providers. Use a local Ollama endpoint instead.".to_string()
            })?;
            apply_visual_attachment_policy_and_guard(
                msgs,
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
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: ai_error_payload(is_stream, &request_id, &err, false),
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
                    attachments,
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
                attachments,
                concurrency_guard,
            },
            ipc_id,
        );
    }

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

        if let Some(slot_idx) = parse_multi_tab_slot(&request_id) {
            if cancel_flag.load(Ordering::Acquire) {
                let _ = take_streaming_ipc_id(&ipc_id);
                let _ = take_strict_isolation_ipc_id(&ipc_id);
                clear_ai_attachments(&ipc_id);
                if let Some(collector) = remove_multi_tab_collector(&ipc_id) {
                    let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: ai_error_payload(
                            collector.is_stream,
                            &collector.request_id,
                            "Request cancelled",
                            true,
                        ),
                    });
                }
                return;
            }
            let ready_collector = {
                let Ok(mut map) = MULTI_TAB_COLLECTORS.lock() else {
                    clear_ai_attachments(&ipc_id);
                    return;
                };
                let Some(collector) = map.get_mut(&ipc_id) else {
                    drop(map);
                    clear_ai_attachments(&ipc_id);
                    return;
                };
                let char_limit = if collector.tabs.len() > 1 {
                    MULTI_TAB_CONTEXT_CHAR_LIMIT
                } else {
                    SINGLE_TAB_CONTEXT_CHAR_LIMIT
                };
                if let Some(slot) = collector.tabs.get_mut(slot_idx) {
                    if !slot.received {
                        slot.page_text = page_text.chars().take(char_limit).collect();
                        slot.received = true;
                        collector.received_count += 1;
                    }
                }
                if collector.received_count < collector.tabs.len() {
                    None
                } else {
                    map.remove(&ipc_id)
                }
            };
            let Some(collector) = ready_collector else {
                return;
            };
            let _ = take_streaming_ipc_id(&ipc_id);
            let _ = take_strict_isolation_ipc_id(&ipc_id);
            let attachments = take_ai_attachments(&ipc_id);
            let tabs = collector
                .tabs
                .into_iter()
                .map(|s| TabContextInput {
                    page_title: s.page_title,
                    page_url: s.page_url,
                    page_text: s.page_text,
                    privacy: s.privacy,
                })
                .collect();
            self.dispatch_ai_request_ready(
                ipc_id,
                collector.request_id,
                collector.is_stream,
                cancel_flag,
                collector.draft_config,
                collector.messages,
                attachments,
                tabs,
                collector.summarize_lang,
                collector.memory_block,
            );
            return;
        }

        let is_stream = take_streaming_ipc_id(&ipc_id);
        let attachments = take_ai_attachments(&ipc_id);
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
        if self.is_ai_disabled_in_pure() {
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload: ai_error_payload(is_stream, &request_id, AI_DISABLED_PURE_ERROR, false),
            });
            return;
        }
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
        let (img_privacy, img_taint_urls, img_unresolved) = self
            .resolve_attachment_privacy_and_taints(
                &attachments,
                tab_is_private,
                tab_is_strict,
                &page_url,
                &settings.shield.forgetful_domains,
            );
        let messages = match with_session_firewall(|fw| {
            check_visual_attachment_policy(
                &attachments,
                &img_privacy,
                &img_unresolved,
                endpoint_kind,
            )?;
            let (msgs, _spotlight) = build_ai_messages_with_firewall(
                messages,
                &page_title,
                &page_url,
                &page_text,
                summarize_lang.as_deref(),
                &tab_privacy,
                endpoint_kind,
                fw,
            )
            .map_err(|_| {
                "Page context from private or forgetful (or strict-isolation) tabs cannot be sent to external cloud AI providers. Use a local Ollama endpoint instead.".to_string()
            })?;
            apply_visual_attachment_policy_and_guard(
                msgs,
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
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: ai_error_payload(is_stream, &request_id, &err, false),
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
                    attachments,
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
                attachments,
                concurrency_guard,
            },
            ipc_id,
        );
    }

    pub(super) fn queue_ai_dom_extraction(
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

    #[allow(clippy::too_many_arguments)]
    pub(super) fn queue_multi_tab_dom_extractions(
        &mut self,
        ipc_id: String,
        request_id: String,
        cancel_flag: Arc<AtomicBool>,
        messages: Vec<(String, String)>,
        attachments: Vec<AiImageAttachment>,
        tabs: &[ResolvedTabContext],
        forgetful_domains: &[String],
        summarize_lang: Option<String>,
        memory_block: Option<String>,
        draft_config: Option<DraftAiConfig>,
        is_stream: bool,
    ) -> Result<(), Vec<AiImageAttachment>> {
        let live_tabs: Vec<&ResolvedTabContext> = tabs
            .iter()
            .filter(|t| self.tab_state.tab_webviews.contains_key(&t.tab_id))
            .collect();
        if live_tabs.is_empty() {
            clear_ai_attachments(&ipc_id);
            return Err(attachments);
        }
        store_ai_attachments(&ipc_id, attachments);
        let slots: Vec<MultiTabSlot> = live_tabs
            .iter()
            .map(|t| MultiTabSlot {
                page_title: t.page_title.clone(),
                page_url: t.page_url.clone(),
                page_text: String::new(),
                privacy: TabPrivacyContext {
                    is_private: t.is_private,
                    is_forgetful: super::super::forgetful::is_url_forgetful(
                        &t.page_url,
                        forgetful_domains,
                    ),
                    strict_isolation: t.strict_isolation,
                },
                received: false,
            })
            .collect();
        insert_multi_tab_collector(
            ipc_id.clone(),
            MultiTabCollector {
                request_id: request_id.clone(),
                is_stream,
                summarize_lang: summarize_lang.clone(),
                memory_block,
                messages: messages.clone(),
                draft_config: draft_config.clone(),
                tabs: slots,
                received_count: 0,
                created_at: Instant::now(),
            },
        );
        self.session.active_ai_requests.insert(
            request_id.clone(),
            (ipc_id.clone(), Arc::clone(&cancel_flag)),
        );
        if is_stream {
            mark_streaming_ipc_id(&ipc_id);
        }
        let extract_lang = summarize_lang.clone().unwrap_or_default();
        for (idx, t) in live_tabs.iter().enumerate() {
            self.resume_suspended_tab_if_needed(&t.tab_id);
            let token = format!("{AI_EXTRACT_PREFIX}{ipc_id}::mt::{idx}");
            let job = PendingAiJob {
                ipc_id: ipc_id.clone(),
                request_id: encode_multi_tab_request_id(idx, &request_id),
                cancel_flag: Arc::clone(&cancel_flag),
                tab_id: t.tab_id.clone(),
                messages: messages.clone(),
                page_title: t.page_title.clone(),
                page_url: t.page_url.clone(),
                summarize_lang: summarize_lang.clone(),
                is_private: t.is_private,
                draft_config: draft_config.clone(),
            };
            self.session.pending_ai_jobs.insert(token.clone(), job);
            if let Some(wv) = self.tab_state.tab_webviews.get(&t.tab_id) {
                webview2_hooks::extract_translatable_nodes_async(
                    wv,
                    t.tab_id.clone(),
                    extract_lang.clone(),
                    token,
                    self.proxy.clone(),
                );
            }
        }
        Ok(())
    }

    /// Resolves AI context for the target tab (`tabId` or active tab).
    /// Returns `Err(...)` (fail-closed) when the target tab belongs to a locked workspace.
    pub(super) fn resolve_ai_tab_context(
        &self,
        obj: &Value,
    ) -> Result<(String, String, String, bool, bool), String> {
        let tab_id = obj
            .get("tabId")
            .and_then(|v| v.as_str())
            .map(String::from)
            .or_else(|| self.tab_state.active_tab_id.clone())
            .unwrap_or_default();
        let locked = self.locked_workspace_ids();
        if let Some(t) = self.tabs.iter().find(|t| t.id == tab_id) {
            if locked.contains(t.workspace_id.as_str()) {
                return Err("Cannot access AI context for a tab in a locked workspace".to_string());
            }
            let (ws_private, strict) = self
                .tab_state
                .workspaces
                .iter()
                .find(|w| w.id == t.workspace_id)
                .map(|w| (w.is_private || w.id == "ws-private", w.strict_isolation))
                .unwrap_or((t.workspace_id == "ws-private", false));
            return Ok((
                t.id.clone(),
                t.title.clone(),
                t.url.clone(),
                t.is_private || ws_private,
                strict,
            ));
        }
        Ok((tab_id, String::new(), String::new(), false, false))
    }
}
