//! Multi-tab Aether Work expedition lifecycle, lazy-tab waking, DOM extraction fan-in,
//! synthesis worker spawning, and WorkCanvas IPC getters/exporters.

use super::super::forgetful;
use super::super::ipc_media_ai::{
    ai_concurrency_limit_error, ai_concurrency_saturated, resolve_effective_ai_config,
};
use super::super::BrowserEngine;
use super::canvas::{normalize_link_id, sanitize_citation_url};
use super::worker::spawn_work_worker;
use super::{
    canvas_to_json, expedition_to_json, parse_work_extract_token, sanitize_single_line,
    truncate_chars, PendingWorkCollector, WorkTabSlot, MAX_GOAL_CHARS, MAX_WORK_TABS,
    SINGLE_WORK_TAB_TEXT_CHARS, WORK_EXTRACT_PREFIX,
};
use crate::events::UserEvent;
use crate::translator;
use crate::webview2_hooks::{self, WorkExtractedLink};
use aether_core::models::{now_millis, Tab, INTERNAL_PROTOCOL};
use aether_pilot::{
    enforce_llm_policy, ActionKind, Expedition, ExpeditionStatus, TabPrivacyContext, WorkCanvas,
    DEFAULT_PILOT_MAX_STEPS, HARD_PILOT_MAX_STEPS,
};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const MAX_EXPEDITION_DURATION_SECS: u64 = 180;

/// Schedules a delayed `WorkTabExtractTrigger` on the shared bounded timer scheduler
/// instead of spawning a dedicated sleeping OS thread.
pub(super) fn schedule_work_wake_timer(
    proxy: tao::event_loop::EventLoopProxy<UserEvent>,
    window_id: Option<tao::window::WindowId>,
    tab_id: String,
    token: String,
    delay: Duration,
) {
    let fallback_proxy = proxy.clone();
    let fallback_tab = tab_id.clone();
    let fallback_tok = token.clone();
    if let Err(err) =
        crate::browser::bg_pool::shared_timer_scheduler().schedule_after(delay, move || {
            let _ = proxy.send_event(UserEvent::WorkTabExtractTrigger {
                window_id,
                tab_id,
                token,
            });
        })
    {
        eprintln!(
            "[aether-work] timer scheduler unavailable ({err}); dispatching immediately for tab '{fallback_tab}'"
        );
        let _ = fallback_proxy.send_event(UserEvent::WorkTabExtractTrigger {
            window_id,
            tab_id: fallback_tab,
            token: fallback_tok,
        });
    }
}

fn schedule_expedition_deadline_timer(
    proxy: tao::event_loop::EventLoopProxy<UserEvent>,
    window_id: Option<tao::window::WindowId>,
    expedition_id: String,
    cancel_flag: Arc<AtomicBool>,
    max_duration_secs: u64,
) {
    let _ = crate::browser::bg_pool::shared_timer_scheduler().schedule_after(
        Duration::from_secs(max_duration_secs),
        move || {
            if !cancel_flag.swap(true, Ordering::AcqRel) {
                let _ = proxy.send_event(UserEvent::WorkExpeditionFinished {
                    window_id,
                    expedition_id,
                    ok: false,
                    canvas: None,
                    summary: String::new(),
                    error: Some(format!(
                        "Expedition exceeded {max_duration_secs}s maxDurationSecs deadline"
                    )),
                });
            }
        },
    );
}

impl BrowserEngine {
    fn work_expeditions_json(&self) -> Vec<Value> {
        let slot = self.pilot_lock();
        slot.runtime()
            .map(|rt| {
                rt.expeditions
                    .list()
                    .into_iter()
                    .map(expedition_to_json)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn emit_work_updated(&self, expedition: Option<&Expedition>, canvas_id: Option<&str>) {
        let expeditions = self.work_expeditions_json();
        let canvas_val = canvas_id
            .and_then(|id| self.work_state.canvases.get(id))
            .map(|stored| canvas_to_json(&stored.canvas, stored.created_at_unix));
        self.emit(
            "event:work-updated",
            json!({
                "expedition": expedition.map(expedition_to_json),
                "canvas": canvas_val,
                "expeditions": expeditions,
                "activeExpeditionId": self.work_state.active_expedition_id,
            }),
        );
    }

    /// Cancels all active Aether Work expeditions, clears pending DOM collectors, and wipes
    /// in-memory canvases when the browser is in `Pure` mode.
    pub(crate) fn cancel_all_work_expeditions(&mut self) {
        for flag in self.work_state.active_cancels.values() {
            flag.store(true, Ordering::Release);
        }
        self.work_state.active_cancels.clear();
        self.work_state.pending_collectors.clear();
        self.work_state.pending_load_extractions.clear();
        let is_dormant = {
            let mut slot = self.pilot_lock();
            if let Some(rt) = slot.runtime_mut() {
                rt.expeditions.cancel_all();
            }
            slot.is_dormant()
        };
        if is_dormant {
            self.work_state.clear_canvases();
        }
        self.emit_work_updated(None, None);
    }

    fn resolve_work_candidate_tabs(
        &self,
        requested_ids: Option<&[String]>,
        workspace_filter: Option<&str>,
    ) -> Result<Vec<Tab>, String> {
        let locked: HashSet<String> = self
            .locked_workspace_ids()
            .into_iter()
            .map(String::from)
            .collect();
        let is_eligible = |tab: &Tab| {
            !tab.url.trim().is_empty()
                && !tab.url.starts_with(INTERNAL_PROTOCOL)
                && !locked.contains(tab.workspace_id.as_str())
        };

        let target_ws = workspace_filter
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(self.tab_state.active_workspace_id.as_str());
        let mut tabs = if let Some(ids) = requested_ids.filter(|list| !list.is_empty()) {
            let mut selected = Vec::new();
            let mut seen = HashSet::new();
            for raw_id in ids {
                let id = raw_id.trim();
                if id.is_empty() || !seen.insert(id.to_string()) {
                    continue;
                }
                let Some(tab) = self.tabs.iter().find(|t| t.id == id) else {
                    return Err(format!("Tab '{id}' not found"));
                };
                if locked.contains(tab.workspace_id.as_str()) {
                    return Err(format!("Workspace '{}' is locked", tab.workspace_id));
                }
                if workspace_filter.is_some_and(|ws| tab.workspace_id != ws) {
                    continue;
                }
                if tab.url.starts_with(INTERNAL_PROTOCOL) || tab.url.trim().is_empty() {
                    continue;
                }
                selected.push(tab.clone());
            }
            selected
        } else {
            self.tabs
                .iter()
                .filter(|t| t.workspace_id == target_ws && is_eligible(t))
                .cloned()
                .collect()
        };
        tabs.truncate(MAX_WORK_TABS);
        Ok(tabs)
    }

    fn tab_privacy_context(&self, tab: &Tab, forgetful_domains: &[String]) -> TabPrivacyContext {
        let ws = self
            .tab_state
            .workspaces
            .iter()
            .find(|w| w.id == tab.workspace_id);
        TabPrivacyContext {
            is_private: tab.is_private
                || tab.workspace_id == "ws-private"
                || ws.is_some_and(|w| w.is_private),
            is_forgetful: forgetful::is_url_forgetful(&tab.url, forgetful_domains),
            strict_isolation: ws.is_some_and(|w| w.strict_isolation),
        }
    }

    /// Starts a multi-tab Aether Work expedition with strict Layer-2 privacy enforcement
    /// across every candidate tab. When `window` is `Some`, lazy-restored or hibernated
    /// background tabs are automatically woken hidden behind `aether://work` and extracted
    /// once loaded (with a 7-second safety fallback timer).
    pub(crate) fn handle_work_expedition_start(
        &mut self,
        args: &[Value],
        window: Option<&tao::window::Window>,
    ) -> Value {
        if self.pilot_is_dormant() {
            return json!({ "ok": false, "error": "Aether Work is disabled in Pure mode" });
        }
        let Some(obj) = args.first().and_then(|v| v.as_object()) else {
            return json!({ "ok": false, "error": "Expected object payload for work:expedition-start" });
        };
        let raw_goal = obj
            .get("goal")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        if raw_goal.is_empty() {
            return json!({ "ok": false, "error": "Expedition goal cannot be empty" });
        }
        let goal = truncate_chars(raw_goal, MAX_GOAL_CHARS);
        let max_steps = obj
            .get("maxSteps")
            .or_else(|| obj.get("max_steps"))
            .and_then(|v| v.as_u64())
            .map(|n| (n.min(u64::from(u32::MAX)) as u32).clamp(1, HARD_PILOT_MAX_STEPS))
            .unwrap_or(DEFAULT_PILOT_MAX_STEPS);

        let requested_tab_ids: Option<Vec<String>> = obj
            .get("tabIds")
            .or_else(|| obj.get("tab_ids"))
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            });

        let max_duration_secs = obj
            .get("maxDurationSecs")
            .or_else(|| obj.get("max_duration_secs"))
            .and_then(|v| v.as_u64())
            .filter(|&s| s > 0)
            .map(|s| s.min(MAX_EXPEDITION_DURATION_SECS))
            .unwrap_or(MAX_EXPEDITION_DURATION_SECS);
        let has_allowed_origins_filter = obj
            .get("allowedOrigins")
            .or_else(|| obj.get("allowed_origins"))
            .is_some();
        let allowed_origins: Vec<String> = obj
            .get("allowedOrigins")
            .or_else(|| obj.get("allowed_origins"))
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::trim))
                    .filter(|s| !s.is_empty())
                    .filter_map(|s| aether_pilot::canonical_origin(s).ok())
                    .collect()
            })
            .unwrap_or_default();
        if has_allowed_origins_filter && allowed_origins.is_empty() {
            return json!({
                "ok": false,
                "error": "Expedition blocked: allowedOrigins contains no valid HTTP(S) origins"
            });
        }

        let workspace_filter = obj
            .get("workspaceId")
            .or_else(|| obj.get("workspace_id"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let mut candidate_tabs = match self
            .resolve_work_candidate_tabs(requested_tab_ids.as_deref(), workspace_filter)
        {
            Ok(tabs) => tabs,
            Err(err) => return json!({ "ok": false, "error": err }),
        };
        if !allowed_origins.is_empty() {
            candidate_tabs.retain(|tab| {
                aether_pilot::canonical_origin(&tab.url)
                    .ok()
                    .is_some_and(|o| allowed_origins.contains(&o))
            });
        }
        if candidate_tabs.is_empty() {
            return json!({ "ok": false, "error": "No eligible web tabs available for expedition" });
        }

        crate::browser::ipc_media_ai::set_ai_key_origins_data_dir(&self.runtime.data_dir);
        let (forgetful_domains, provider, endpoint, model, api_key, endpoint_kind) = {
            let settings = self.storage_lock().settings();
            let (p, ep, m, k) = resolve_effective_ai_config(&settings, None);
            let ek = Self::ai_llm_endpoint_kind(&p, &ep);
            (
                settings.shield.forgetful_domains,
                p,
                ep,
                m,
                Zeroizing::new(k),
                ek,
            )
        };
        if allowed_origins
            .iter()
            .any(|orig| forgetful::is_url_forgetful(orig, &forgetful_domains))
        {
            return json!({
                "ok": false,
                "error": "Expedition blocked: allowedOrigins includes a forgetful domain"
            });
        }

        if self.is_private_window_context() && !endpoint_kind.is_local_only() {
            return json!({
                "ok": false,
                "error": "Private workspaces require a local LLM endpoint for Aether Work"
            });
        }

        let mut slots = Vec::with_capacity(candidate_tabs.len());
        for tab in &candidate_tabs {
            let privacy = self.tab_privacy_context(tab, &forgetful_domains);
            if let Err(violation) = enforce_llm_policy(&privacy, endpoint_kind) {
                return json!({ "ok": false, "error": violation.to_string() });
            }
            slots.push(WorkTabSlot {
                tab_id: tab.id.clone(),
                title: tab.title.clone(),
                url: tab.url.clone(),
                text: String::new(),
                links: Vec::new(),
                extracted_chars: 0,
                privacy,
                received: false,
            });
        }

        if let Err(err) = translator::validate_ai_chat_preflight(
            &provider,
            &endpoint,
            &api_key,
            &[("user".to_string(), goal.clone())],
            false,
        ) {
            return json!({ "ok": false, "error": err });
        }
        if ai_concurrency_saturated() {
            return json!({ "ok": false, "error": ai_concurrency_limit_error() });
        }
        let effective_model = translator::effective_ai_model(&provider, &model);

        let exp_res = {
            let mut slot = self.pilot_lock();
            slot.runtime_mut()
                .ok_or_else(|| "Aether Work is disabled in Pure mode".to_string())
                .and_then(|rt| {
                    rt.expeditions
                        .start_expedition(&goal, max_steps)
                        .map_err(|e| e.to_string())
                })
        };
        let exp = match exp_res {
            Ok(e) => e,
            Err(err) => return json!({ "ok": false, "error": err }),
        };

        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.work_state
            .active_cancels
            .insert(exp.id.clone(), Arc::clone(&cancel_flag));
        self.work_state.active_expedition_id = Some(exp.id.clone());
        self.emit_work_updated(Some(&exp), None);

        let mut received_count = 0usize;
        let mut live_dispatches = Vec::new();
        let mut wake_dispatches = Vec::new();
        for (idx, slot) in slots.iter_mut().enumerate() {
            if self.tab_state.tab_webviews.contains_key(&slot.tab_id) {
                let token = format!("{WORK_EXTRACT_PREFIX}{}::{idx}", exp.id);
                live_dispatches.push((slot.tab_id.clone(), token));
            } else if window.is_some() {
                let token = format!("{WORK_EXTRACT_PREFIX}{}::{idx}", exp.id);
                wake_dispatches.push((slot.tab_id.clone(), slot.url.clone(), token));
            } else {
                slot.text = format!("Title: {}\nURL: {}", slot.title, slot.url);
                slot.received = true;
                received_count += 1;
            }
        }

        let deadline = Instant::now() + Duration::from_secs(max_duration_secs);
        let collector = PendingWorkCollector {
            expedition_id: exp.id.clone(),
            goal,
            cancel_flag: Arc::clone(&cancel_flag),
            provider,
            endpoint,
            model: effective_model,
            api_key,
            endpoint_kind,
            slots,
            received_count,
            deadline,
            max_duration_secs,
        };
        schedule_expedition_deadline_timer(
            self.proxy.clone(),
            self.window_id,
            exp.id.clone(),
            cancel_flag,
            max_duration_secs,
        );

        if collector.received_count >= collector.slots.len() {
            spawn_work_worker(self.proxy.clone(), self.window_id, collector);
        } else {
            self.work_state
                .pending_collectors
                .insert(exp.id.clone(), collector);
            for (tab_id, token) in live_dispatches {
                self.resume_suspended_tab_if_needed(&tab_id);
                if let Some(wv) = self.tab_state.tab_webviews.get(&tab_id) {
                    webview2_hooks::extract_work_dom_async(wv, tab_id, token, self.proxy.clone());
                } else {
                    self.on_work_tab_extracted(&token, &tab_id, "");
                }
            }
            if let Some(win) = window {
                if !wake_dispatches.is_empty() {
                    let wake_delay = deadline
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_secs(7));
                    for (tab_id, url, token) in wake_dispatches {
                        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                            tab.is_hibernated = false;
                            tab.is_suspended = false;
                        }
                        self.work_state
                            .pending_load_extractions
                            .entry(tab_id.clone())
                            .or_default()
                            .push(token.clone());
                        self.ensure_tab_webview(&tab_id, &url, win);
                        if !self.tab_state.tab_webviews.contains_key(&tab_id) {
                            self.remove_pending_load_token(&tab_id, &token);
                            self.on_work_tab_extracted(&token, &tab_id, "");
                        } else {
                            schedule_work_wake_timer(
                                self.proxy.clone(),
                                self.window_id,
                                tab_id.clone(),
                                token.clone(),
                                wake_delay,
                            );
                        }
                    }
                    self.layout_webviews(win);
                }
            }
        }

        json!({
            "ok": true,
            "expedition": expedition_to_json(&exp),
        })
    }

    fn remove_pending_load_token(&mut self, tab_id: &str, token: &str) {
        let should_remove_key =
            if let Some(list) = self.work_state.pending_load_extractions.get_mut(tab_id) {
                list.retain(|t| t != token);
                list.is_empty()
            } else {
                false
            };
        if should_remove_key {
            self.work_state.pending_load_extractions.remove(tab_id);
        }
    }

    fn clear_pending_load_tokens_for_expedition(&mut self, expedition_id: &str) {
        let prefix = format!("{WORK_EXTRACT_PREFIX}{expedition_id}::");
        self.work_state
            .pending_load_extractions
            .retain(|_, tokens| {
                tokens.retain(|t| !t.starts_with(&prefix));
                !tokens.is_empty()
            });
    }

    /// Triggers DOM extraction for any Aether Work expedition waiting on a freshly woken tab
    /// to finish loading (or when its 7-second safety timer fires).
    pub(crate) fn on_work_tab_load_ready(&mut self, tab_id: &str, only_token: Option<&str>) {
        let tokens: Vec<String> = match only_token {
            Some(target) => {
                let found = self
                    .work_state
                    .pending_load_extractions
                    .get_mut(tab_id)
                    .map(|list| {
                        let had = list.iter().any(|t| t == target);
                        list.retain(|t| t != target);
                        had
                    })
                    .unwrap_or(false);
                if self
                    .work_state
                    .pending_load_extractions
                    .get(tab_id)
                    .is_some_and(Vec::is_empty)
                {
                    self.work_state.pending_load_extractions.remove(tab_id);
                }
                if found {
                    vec![target.to_string()]
                } else {
                    Vec::new()
                }
            }
            None => self
                .work_state
                .pending_load_extractions
                .remove(tab_id)
                .unwrap_or_default(),
        };
        for token in tokens {
            let Some((exp_id, _)) = parse_work_extract_token(&token) else {
                continue;
            };
            if !self.work_state.pending_collectors.contains_key(exp_id) {
                continue;
            }
            self.resume_suspended_tab_if_needed(tab_id);
            if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
                webview2_hooks::extract_work_dom_async(
                    wv,
                    tab_id.to_string(),
                    token,
                    self.proxy.clone(),
                );
            } else {
                self.on_work_tab_extracted(&token, tab_id, "");
            }
        }
    }

    /// Receives one tab's extracted DOM text and sanitized `http(s)` links (or empty fallback
    /// on error) and launches the synthesis worker once all slots arrive.
    pub(crate) fn on_work_tab_extracted_with_links(
        &mut self,
        request_id: &str,
        _tab_id: &str,
        text: &str,
        raw_links: Vec<WorkExtractedLink>,
    ) {
        let Some((exp_id_ref, idx)) = parse_work_extract_token(request_id) else {
            return;
        };
        let sanitized_links: Vec<WorkExtractedLink> = raw_links
            .into_iter()
            .filter_map(|link| {
                let id = normalize_link_id(&link.id)?;
                let url = sanitize_citation_url(&link.url)?;
                let label = sanitize_single_line(&link.label, 220);
                Some(WorkExtractedLink { id, url, label })
            })
            .collect();
        let exp_id = exp_id_ref.to_string();
        let ready_collector = {
            let Some(collector) = self.work_state.pending_collectors.get_mut(&exp_id) else {
                return;
            };
            if collector.cancel_flag.load(Ordering::Acquire) || Instant::now() >= collector.deadline
            {
                collector.cancel_flag.store(true, Ordering::Release);
                self.work_state.pending_collectors.remove(&exp_id);
                return;
            }
            if let Some(slot) = collector.slots.get_mut(idx) {
                if !slot.received {
                    let trimmed = text.trim();
                    if trimmed.is_empty() {
                        slot.text = format!("Title: {}\nURL: {}", slot.title, slot.url);
                        slot.extracted_chars = 0;
                    } else {
                        let clipped = truncate_chars(trimmed, SINGLE_WORK_TAB_TEXT_CHARS);
                        slot.extracted_chars = clipped.chars().count();
                        slot.text = clipped;
                    }
                    slot.links = sanitized_links;
                    slot.received = true;
                    collector.received_count = collector.received_count.saturating_add(1);
                }
            }
            if collector.received_count >= collector.slots.len() {
                self.work_state.pending_collectors.remove(&exp_id)
            } else {
                None
            }
        };

        if let Some(collector) = ready_collector {
            spawn_work_worker(self.proxy.clone(), self.window_id, collector);
        }
    }

    /// Receives one tab's extracted DOM text (or empty fallback on error) and launches the
    /// synthesis worker once all slots arrive.
    pub(crate) fn on_work_tab_extracted(&mut self, request_id: &str, tab_id: &str, text: &str) {
        self.on_work_tab_extracted_with_links(request_id, tab_id, text, Vec::new());
    }

    /// Finalizes a finished Aether Work expedition on the UI STA thread and emits `event:work-updated`.
    pub(crate) fn on_work_expedition_finished(
        &mut self,
        expedition_id: String,
        ok: bool,
        canvas: Option<WorkCanvas>,
        summary: String,
        error: Option<String>,
    ) {
        self.work_state.active_cancels.remove(&expedition_id);
        self.work_state.pending_collectors.remove(&expedition_id);
        self.clear_pending_load_tokens_for_expedition(&expedition_id);
        let now_unix = now_millis() / 1000;

        let mut step_urls = Vec::new();
        if ok {
            let mut seen_tabs = HashSet::new();
            let mut seen_urls = HashSet::new();
            if let Some(ref c) = canvas {
                for row in &c.rows {
                    for cell in &row.cells {
                        for cite in &cell.citations {
                            let trimmed_tab = cite.tab_id.trim();
                            if !trimmed_tab.is_empty() {
                                if seen_tabs.insert(trimmed_tab.to_string()) {
                                    let tab_url = self
                                        .tabs
                                        .iter()
                                        .find(|t| t.id == trimmed_tab)
                                        .map(|t| t.url.clone())
                                        .unwrap_or_else(|| cite.url.clone());
                                    step_urls.push(tab_url);
                                }
                            } else if seen_urls.insert(cite.url.clone()) {
                                step_urls.push(cite.url.clone());
                            }
                        }
                    }
                }
            }
        }

        let mut cached_id: Option<String> = None;
        let updated_exp: Option<Expedition> = {
            let mut slot = self.pilot_lock();
            slot.runtime_mut().and_then(|rt| {
                let current = rt.expeditions.get(&expedition_id)?.clone();
                if current.status == ExpeditionStatus::Cancelled {
                    return Some(current);
                }
                if ok {
                    let mut steps_left = current.max_steps.saturating_sub(current.steps_used);
                    for url in step_urls {
                        if steps_left <= 1 {
                            break;
                        }
                        let _ = rt.expeditions.record_step(
                            &expedition_id,
                            ActionKind::ReadDom,
                            &url,
                            "Extracted and cited tab content",
                            now_unix,
                        );
                        steps_left = steps_left.saturating_sub(1);
                    }
                    if steps_left > 0 {
                        let _ = rt.expeditions.record_step(
                            &expedition_id,
                            ActionKind::ReadDom,
                            "aether://work",
                            if summary.is_empty() {
                                "Synthesized comparison matrix"
                            } else {
                                &summary
                            },
                            now_unix,
                        );
                    }
                    let _ = rt.expeditions.complete(&expedition_id);
                    cached_id = Some(expedition_id.clone());
                } else {
                    let err_msg = error
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("Expedition failed");
                    let _ = rt.expeditions.record_step(
                        &expedition_id,
                        ActionKind::ReadDom,
                        "aether://work",
                        err_msg,
                        now_unix,
                    );
                    let _ = rt.expeditions.cancel(&expedition_id);
                }
                rt.expeditions.get(&expedition_id).cloned()
            })
        };

        if let (Some(id), Some(canvas_data)) = (cached_id.clone(), canvas) {
            self.work_state
                .store_canvas(id.clone(), canvas_data, now_unix);
            self.work_state.active_expedition_id = Some(id);
        }
        self.emit_work_updated(updated_exp.as_ref(), cached_id.as_deref());
    }

    /// Cancels a single active Aether Work expedition by `expeditionId` / `id`.
    pub(crate) fn handle_work_expedition_cancel(&mut self, args: &[Value]) -> Value {
        let id = args
            .first()
            .and_then(|v| {
                v.as_str().or_else(|| {
                    v.get("expeditionId")
                        .or_else(|| v.get("id"))
                        .and_then(|i| i.as_str())
                })
            })
            .map(str::trim)
            .unwrap_or("");
        if id.is_empty() {
            return json!({ "ok": false, "error": "Missing expeditionId" });
        }
        if let Some(flag) = self.work_state.active_cancels.remove(id) {
            flag.store(true, Ordering::Release);
        }
        self.work_state.pending_collectors.remove(id);
        self.clear_pending_load_tokens_for_expedition(id);
        let exp = {
            let mut slot = self.pilot_lock();
            match slot.runtime_mut() {
                Some(rt) => {
                    if let Err(err) = rt.expeditions.cancel(id) {
                        return json!({ "ok": false, "error": err.to_string() });
                    }
                    rt.expeditions.get(id).cloned()
                }
                None => {
                    return json!({ "ok": false, "error": "Aether Work is disabled in Pure mode" })
                }
            }
        };
        let canvas_id = self.work_state.canvases.contains_key(id).then_some(id);
        self.emit_work_updated(exp.as_ref(), canvas_id);
        json!({
            "ok": true,
            "cancelled": true,
            "expedition": exp.as_ref().map(expedition_to_json),
        })
    }

    /// Returns the requested (or active/most recent) `WorkCanvas` and expedition list.
    pub(crate) fn handle_work_canvas_get(&self, args: &[Value]) -> Value {
        if self.pilot_is_dormant() {
            return json!({ "ok": false, "error": "Aether Work is disabled in Pure mode" });
        }
        let requested_id = args
            .first()
            .and_then(|v| {
                v.as_str().or_else(|| {
                    v.get("expeditionId")
                        .or_else(|| v.get("id"))
                        .and_then(|i| i.as_str())
                })
            })
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let target_id = requested_id
            .or(self.work_state.active_expedition_id.as_deref())
            .or_else(|| self.work_state.canvas_order.last().map(String::as_str));
        let canvas = target_id
            .and_then(|id| self.work_state.canvases.get(id))
            .map(|stored| canvas_to_json(&stored.canvas, stored.created_at_unix));
        json!({
            "ok": true,
            "activeExpeditionId": self.work_state.active_expedition_id,
            "expeditions": self.work_expeditions_json(),
            "canvas": canvas,
        })
    }

    /// Exports a cached `WorkCanvas` as GitHub-Flavored Markdown with clickable citation chips.
    pub(crate) fn handle_work_canvas_export_md(&self, args: &[Value]) -> Value {
        if self.pilot_is_dormant() {
            return json!({ "ok": false, "error": "Aether Work is disabled in Pure mode" });
        }
        let requested_id = args
            .first()
            .and_then(|v| {
                v.as_str().or_else(|| {
                    v.get("expeditionId")
                        .or_else(|| v.get("id"))
                        .and_then(|i| i.as_str())
                })
            })
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let Some(id) = requested_id
            .or(self.work_state.active_expedition_id.as_deref())
            .or_else(|| self.work_state.canvas_order.last().map(String::as_str))
        else {
            return json!({ "ok": false, "error": "No work canvas available to export" });
        };
        let Some(stored) = self.work_state.canvases.get(id) else {
            return json!({ "ok": false, "error": format!("Work canvas not found for expedition '{id}'") });
        };
        json!({
            "ok": true,
            "expeditionId": id,
            "title": stored.canvas.title,
            "markdown": stored.canvas.to_markdown(),
        })
    }
}
