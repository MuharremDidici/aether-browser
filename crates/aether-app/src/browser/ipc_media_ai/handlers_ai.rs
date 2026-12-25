use super::super::{
    BrowserEngine, DraftAiConfig, IpcMessage, IpcReply, PendingAiJob, AI_EXTRACT_PREFIX,
};
use super::ai_core::{
    ai_concurrency_limit_error, ai_concurrency_saturated, ai_error_payload,
    apply_visual_attachment_policy_and_guard, attach_memory_to_messages,
    build_ai_messages_with_firewall, build_ai_messages_with_multi_tab_firewall,
    build_rewrite_messages_with_firewall, check_ai_page_context_allowed_strict,
    check_visual_attachment_policy, clear_ai_attachments, format_memory_preferences_block,
    is_external_ai_provider, is_http_or_https_url, llm_endpoint_kind, mark_streaming_ipc_id,
    mark_strict_isolation_ipc_id, parse_ai_attachments, parse_ai_messages, parse_ai_request_id,
    parse_captured_viewport_png, parse_draft_ai_config, reset_session_firewall,
    resolve_effective_ai_config, store_ai_attachments, take_ai_attachments, take_streaming_ipc_id,
    take_strict_isolation_ipc_id, try_acquire_ai_request_slot, validate_ai_stream_preflight,
    validate_ollama_list_models_endpoint, with_session_firewall, AiStreamPreflightRequest,
    TabContextInput, CAPTURE_PRIVACY_CLOUD_ERROR, MAX_CONTEXT_TABS, MULTI_TAB_CONTEXT_CHAR_LIMIT,
    SINGLE_TAB_CONTEXT_CHAR_LIMIT,
};
use super::ai_workers::{
    cancel_active_ai_requests, spawn_ai_stream_worker, spawn_ai_sync_worker, AiPageContextRequest,
    AiWorkerContext,
};
use crate::events::UserEvent;
use crate::translator::{self, AiImageAttachment};
use crate::webview2_hooks;
use aether_core::models::AiPosture;
use aether_pilot::{
    enforce_llm_policy, LlmEndpointKind, PromptInjectionFirewall, TabPrivacyContext,
};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

const AI_DISABLED_PURE_ERROR: &str = "AI Assistant is disabled in Pure mode";
pub(super) const MT_REQ_PREFIX: &str = "__aether_mt__:";
const MT_COLLECTOR_TTL: Duration = Duration::from_secs(120);

struct MultiTabSlot {
    page_title: String,
    page_url: String,
    page_text: String,
    privacy: TabPrivacyContext,
    received: bool,
}

struct MultiTabCollector {
    request_id: String,
    is_stream: bool,
    summarize_lang: Option<String>,
    memory_block: Option<String>,
    messages: Vec<(String, String)>,
    draft_config: Option<DraftAiConfig>,
    tabs: Vec<MultiTabSlot>,
    received_count: usize,
    created_at: Instant,
}

struct ResolvedTabContext {
    tab_id: String,
    page_title: String,
    page_url: String,
    is_private: bool,
    strict_isolation: bool,
}

static MULTI_TAB_COLLECTORS: LazyLock<Mutex<HashMap<String, MultiTabCollector>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn insert_multi_tab_collector(ipc_id: String, collector: MultiTabCollector) {
    let mut expired_ids = Vec::new();
    if let Ok(mut map) = MULTI_TAB_COLLECTORS.lock() {
        let now = Instant::now();
        map.retain(|id, c| {
            let keep = now.duration_since(c.created_at) < MT_COLLECTOR_TTL;
            if !keep {
                expired_ids.push(id.clone());
            }
            keep
        });
        map.insert(ipc_id, collector);
    }
    for expired in expired_ids {
        clear_ai_attachments(&expired);
    }
}

fn remove_multi_tab_collector(ipc_id: &str) -> Option<MultiTabCollector> {
    MULTI_TAB_COLLECTORS
        .lock()
        .ok()
        .and_then(|mut map| map.remove(ipc_id))
}

fn encode_multi_tab_request_id(idx: usize, request_id: &str) -> String {
    format!("{MT_REQ_PREFIX}{idx}::{request_id}")
}

fn parse_multi_tab_slot(encoded_request_id: &str) -> Option<usize> {
    let rest = encoded_request_id.strip_prefix(MT_REQ_PREFIX)?;
    let (idx_str, _) = rest.split_once("::")?;
    idx_str.parse::<usize>().ok()
}

fn parse_context_tab_ids(obj: &Value) -> Vec<String> {
    let Some(arr) = obj.get("contextTabIds").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in arr {
        let Some(raw) = item.as_str() else {
            continue;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() || !seen.insert(trimmed.to_string()) {
            continue;
        }
        out.push(trimmed.to_string());
    }
    out
}

fn is_skippable_context_url(url: &str) -> bool {
    let trimmed = url.trim().to_ascii_lowercase();
    trimmed.is_empty()
        || trimmed.starts_with("aether://")
        || trimmed.starts_with("about:")
        || trimmed.starts_with("chrome://")
        || trimmed.starts_with("edge://")
}

fn is_internal_screenshot_url(url: &str) -> bool {
    let trimmed = url.trim().to_ascii_lowercase();
    trimmed.is_empty()
        || trimmed.starts_with("aether://")
        || trimmed.starts_with("about:")
        || trimmed.starts_with("chrome:")
        || trimmed.starts_with("edge:")
}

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

    fn is_ai_disabled_in_pure(&self) -> bool {
        let dormant = self.pilot_is_dormant();
        dormant || self.storage_lock().settings_ref().ai_posture == AiPosture::Pure
    }

    fn is_active_workspace_private(&self) -> bool {
        let ws_id = &self.tab_state.active_workspace_id;
        ws_id == "ws-private"
            || self
                .tab_state
                .workspaces
                .iter()
                .find(|w| &w.id == ws_id)
                .is_some_and(|w| w.is_private)
    }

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

    fn resolve_context_tabs(&self, raw_ids: &[String]) -> Vec<ResolvedTabContext> {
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

    fn resolve_attachment_privacy_and_taints(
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
            if is_http_or_https_url(&tab.url) {
                taint_urls.push(tab.url.clone());
            }
        }
        (privacy_contexts, taint_urls, unresolved)
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_ai_request_ready(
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
        let settings = self.storage_lock().settings();
        let (provider, endpoint, model, api_key) =
            resolve_effective_ai_config(&settings, draft_config.as_ref());
        let endpoint_kind = llm_endpoint_kind(&provider, &endpoint);
        let (_, _, active_url, active_private, active_strict) =
            self.resolve_ai_tab_context(&json!({}));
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
        let settings = self.storage_lock().settings();
        let (provider, endpoint, model, api_key) =
            resolve_effective_ai_config(&settings, draft_config.as_ref());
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

    #[allow(clippy::too_many_arguments)]
    fn queue_multi_tab_dom_extractions(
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
                let (ws_private, strict) = self
                    .tab_state
                    .workspaces
                    .iter()
                    .find(|w| w.id == t.workspace_id)
                    .map(|w| (w.is_private || w.id == "ws-private", w.strict_isolation))
                    .unwrap_or((t.workspace_id == "ws-private", false));
                (
                    t.title.clone(),
                    t.url.clone(),
                    t.is_private || ws_private,
                    strict,
                )
            })
            .unwrap_or_default();
        (tab_id, page_title, page_url, tab_is_private, tab_is_strict)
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
            self.resolve_ai_tab_context(&obj);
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
            self.resolve_ai_tab_context(&obj);

        let settings = self.storage_lock().settings();
        let using_explicit_multi = !raw_ctx_tab_ids.is_empty();
        let (provider, endpoint, effective_model, api_key) =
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
            };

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
        let (_, _, page_url, tab_is_private, tab_is_strict) = self.resolve_ai_tab_context(&obj);
        let settings = self.storage_lock().settings();
        let (provider, endpoint, model, api_key) =
            resolve_effective_ai_config(&settings, draft_config.as_ref());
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
        webview2_hooks::cdp::capture_viewport_screenshot_raw_cdp(wv, move |raw_opt| {
            std::thread::spawn(move || {
                let payload = parse_captured_viewport_png(raw_opt, &source_tab_id, is_private);
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload,
                });
            });
        });
        IpcReply::Deferred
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

#[cfg(test)]
mod collector_tests {
    use super::*;

    fn sample_attachment() -> AiImageAttachment {
        AiImageAttachment {
            mime_type: "image/png".to_string(),
            base64_data: "AAAA".to_string(),
            source_tab_id: Some("tab-1".to_string()),
            width: Some(1),
            height: Some(1),
        }
    }

    fn make_collector(request_id: &str, created_at: Instant) -> MultiTabCollector {
        MultiTabCollector {
            request_id: request_id.to_string(),
            is_stream: false,
            summarize_lang: None,
            memory_block: None,
            messages: Vec::new(),
            draft_config: None,
            tabs: Vec::new(),
            received_count: 0,
            created_at,
        }
    }

    #[test]
    fn expired_collector_eviction_clears_single_attachment_store() {
        let expired_id = format!("ipc-mt-expired-{}", uuid::Uuid::new_v4());
        let fresh_id = format!("ipc-mt-fresh-{}", uuid::Uuid::new_v4());
        let att = vec![sample_attachment()];

        store_ai_attachments(&expired_id, att.clone());
        insert_multi_tab_collector(
            expired_id.clone(),
            make_collector(
                "req-expired",
                Instant::now() - MT_COLLECTOR_TTL - Duration::from_secs(1),
            ),
        );

        store_ai_attachments(&fresh_id, att.clone());
        insert_multi_tab_collector(
            fresh_id.clone(),
            make_collector("req-fresh", Instant::now()),
        );

        assert!(remove_multi_tab_collector(&expired_id).is_none());
        assert!(take_ai_attachments(&expired_id).is_empty());

        assert!(remove_multi_tab_collector(&fresh_id).is_some());
        assert_eq!(take_ai_attachments(&fresh_id), att);
        assert!(take_ai_attachments(&fresh_id).is_empty());
    }
}
