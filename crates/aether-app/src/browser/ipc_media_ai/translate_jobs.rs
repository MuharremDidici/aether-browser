//! Progressive full-page translation job registry, viewport-first streaming, cancellation,
//! bilingual mode toggle, restore, and debounced SPA re-scan orchestration.

use super::super::{forgetful, BrowserEngine, IpcMessage, IpcReply};
use crate::events::UserEvent;
use crate::translator::{
    self, langs_match, normalize_lang_code, TranslateError, TranslateErrorCode,
    TranslatePageStatus, TranslateRenderMode,
};
use crate::webview2_hooks::{
    self, PageTranslateApplyItem, PageTranslateExtractPayload, PageTranslateSegment,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const CHUNK_MAX_ITEMS: usize = 40;
const CHUNK_MAX_CHARS: usize = 2400;
const MAX_PARALLEL_CHUNK_WORKERS: usize = 3;
const SCROLL_RESCAN_DEBOUNCE: Duration = Duration::from_millis(400);
const POST_SETTLE_DELAY: Duration = Duration::from_millis(1200);

pub(crate) struct TranslateJobState {
    pub job_id: String,
    pub request_id: String,
    pub ipc_id: String,
    pub nav_epoch: u64,
    pub revision: u64,
    pub tab_url: String,
    pub source_lang: String,
    pub target_lang: String,
    pub mode: TranslateRenderMode,
    pub secret: String,
    pub cancel_flag: Arc<AtomicBool>,
    pub status: TranslatePageStatus,
    pub total_count: usize,
    pub translated_count: usize,
    pub failed_count: usize,
    pub skipped_count: usize,
    pub detected_source_lang: Option<String>,
    pub provider: Option<String>,
    pub first_error: Option<TranslateError>,
    pub post_settle_scan_done: bool,
    pub initial_resolved: bool,
    pub is_extracting: bool,
    pub lang_counts: HashMap<String, usize>,
}

impl TranslateJobState {
    fn to_event_payload(&self, tab_id: &str) -> Value {
        let translated = self.translated_count > 0
            && matches!(
                self.status,
                TranslatePageStatus::Translating
                    | TranslatePageStatus::Translated
                    | TranslatePageStatus::Partial
                    | TranslatePageStatus::Cancelled
            );
        build_translate_state_event(
            tab_id,
            translated,
            &self.target_lang,
            &self.source_lang,
            self.detected_source_lang.as_deref(),
            self.mode,
            self.status,
            self.translated_count,
            self.total_count,
            self.skipped_count,
            self.provider.as_deref(),
            self.first_error.as_ref(),
            &self.tab_url,
            &self.request_id,
            self.revision,
        )
    }
}

pub(super) fn base_url_eq(a: &str, b: &str) -> bool {
    a.split('#').next().unwrap_or(a) == b.split('#').next().unwrap_or(b)
}

pub(super) fn is_http_or_https(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

pub(super) fn majority_lang(counts: &HashMap<String, usize>) -> Option<String> {
    counts
        .iter()
        .max_by(|(la, ca), (lb, cb)| ca.cmp(cb).then_with(|| lb.cmp(la)))
        .map(|(lang, _)| lang.clone())
}

pub(super) fn is_same_language_majority(
    lang_counts: &HashMap<String, usize>,
    target_lang: &str,
) -> Option<String> {
    let total: usize = lang_counts.values().sum();
    if total == 0 {
        return None;
    }
    let matching: usize = lang_counts
        .iter()
        .filter(|(lang, _)| langs_match(lang, target_lang))
        .map(|(_, c)| *c)
        .sum();
    let min_needed = if total >= 3 {
        (total * 7).div_ceil(10)
    } else {
        total
    };
    if matching >= min_needed {
        majority_lang(lang_counts)
    } else {
        None
    }
}

#[derive(Debug, Clone)]
pub(super) struct SegmentChunk {
    pub tier: u8,
    pub is_html: bool,
    pub segments: Vec<PageTranslateSegment>,
}

/// Packs segments sorted by tier (0=viewport/title, 1=near, 2=rest) into homogeneous
/// plain-text or inline-HTML chunks bounded by `CHUNK_MAX_ITEMS` and `CHUNK_MAX_CHARS`.
pub(super) fn pack_segment_chunks(mut segments: Vec<PageTranslateSegment>) -> Vec<SegmentChunk> {
    segments.sort_by_key(|s| (s.tier, s.id));
    let mut chunks: Vec<SegmentChunk> = Vec::new();
    let mut current: Vec<PageTranslateSegment> = Vec::new();
    let mut cur_tier = 0u8;
    let mut cur_html = false;
    let mut cur_chars = 0usize;

    for seg in segments {
        let len = seg.text.chars().count();
        let must_flush = !current.is_empty()
            && (seg.tier != cur_tier
                || seg.is_html != cur_html
                || current.len() >= CHUNK_MAX_ITEMS
                || cur_chars + len > CHUNK_MAX_CHARS);
        if must_flush {
            chunks.push(SegmentChunk {
                tier: cur_tier,
                is_html: cur_html,
                segments: std::mem::take(&mut current),
            });
            cur_chars = 0;
        }
        if current.is_empty() {
            cur_tier = seg.tier;
            cur_html = seg.is_html;
        }
        cur_chars += len;
        current.push(seg);
    }
    if !current.is_empty() {
        chunks.push(SegmentChunk {
            tier: cur_tier,
            is_html: cur_html,
            segments: current,
        });
    }
    chunks
}

pub(super) struct ParsedPageTranslateArgs {
    pub tab_id: String,
    pub target_lang: Option<String>,
    pub source_lang: Option<String>,
    pub mode: Option<TranslateRenderMode>,
    pub request_id: Option<String>,
}

pub(super) fn parse_page_translate_args(
    args: &[Value],
    active_tab_id: Option<&str>,
) -> ParsedPageTranslateArgs {
    if let Some(obj) = args.first().and_then(Value::as_object) {
        ParsedPageTranslateArgs {
            tab_id: obj
                .get("tabId")
                .and_then(Value::as_str)
                .map(String::from)
                .or_else(|| active_tab_id.map(String::from))
                .unwrap_or_default(),
            target_lang: obj
                .get("targetLang")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from),
            source_lang: obj
                .get("sourceLang")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from),
            mode: obj
                .get("mode")
                .and_then(Value::as_str)
                .map(TranslateRenderMode::parse),
            request_id: obj
                .get("requestId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from),
        }
    } else {
        let opt_obj = args.get(2).and_then(Value::as_object);
        ParsedPageTranslateArgs {
            tab_id: args
                .first()
                .and_then(Value::as_str)
                .map(String::from)
                .or_else(|| active_tab_id.map(String::from))
                .unwrap_or_default(),
            target_lang: args
                .get(1)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from),
            source_lang: opt_obj
                .and_then(|o| o.get("sourceLang"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from),
            mode: opt_obj
                .and_then(|o| o.get("mode"))
                .and_then(Value::as_str)
                .map(TranslateRenderMode::parse),
            request_id: opt_obj
                .and_then(|o| o.get("requestId"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_translate_state_event(
    tab_id: &str,
    translated: bool,
    target_lang: &str,
    source_lang: &str,
    detected_source_lang: Option<&str>,
    mode: TranslateRenderMode,
    status: TranslatePageStatus,
    count: usize,
    total_count: usize,
    skipped_count: usize,
    provider: Option<&str>,
    error: Option<&TranslateError>,
    url: &str,
    request_id: &str,
    revision: u64,
) -> Value {
    let mut obj = json!({
        "tabId": tab_id,
        "translated": translated,
        "targetLang": target_lang,
        "sourceLang": source_lang,
        "mode": mode.as_str(),
        "status": status.as_str(),
        "count": count,
        "totalCount": total_count,
        "skippedCount": skipped_count,
        "url": url,
        "requestId": request_id,
        "revision": revision,
    });
    if let Some(map) = obj.as_object_mut() {
        if let Some(det) = detected_source_lang {
            map.insert("detectedSourceLang".to_string(), json!(det));
        }
        if let Some(prov) = provider {
            map.insert("provider".to_string(), json!(prov));
        }
        if let Some(err) = error {
            map.insert("errorCode".to_string(), json!(err.code.as_str()));
            map.insert("error".to_string(), json!(err.message));
        }
    }
    obj
}

pub(super) fn build_page_error_result(
    err: &TranslateError,
    target_lang: &str,
    mode: TranslateRenderMode,
    detected_source_lang: Option<&str>,
    count: usize,
    total_count: usize,
    skipped_count: usize,
) -> Value {
    let mut obj = json!({
        "ok": false,
        "status": TranslatePageStatus::Error.as_str(),
        "count": count,
        "totalCount": total_count,
        "skippedCount": skipped_count,
        "targetLang": target_lang,
        "mode": mode.as_str(),
        "errorCode": err.code.as_str(),
        "error": err.message,
    });
    if let (Some(map), Some(det)) = (obj.as_object_mut(), detected_source_lang) {
        map.insert("detectedSourceLang".to_string(), json!(det));
    }
    obj
}

impl BrowserEngine {
    pub(in crate::browser) fn next_translate_revision(&mut self, tab_id: &str) -> u64 {
        let entry = self
            .translate_revisions
            .entry(tab_id.to_string())
            .or_insert(0);
        *entry += 1;
        *entry
    }

    pub(in crate::browser) fn bump_translate_nav_epoch(&mut self, tab_id: &str) -> u64 {
        let entry = self
            .translate_nav_epochs
            .entry(tab_id.to_string())
            .or_insert(0);
        *entry += 1;
        *entry
    }

    pub(in crate::browser) fn current_translate_nav_epoch(&self, tab_id: &str) -> u64 {
        self.translate_nav_epochs.get(tab_id).copied().unwrap_or(0)
    }

    pub(in crate::browser) fn default_translate_lang(&self) -> String {
        let lang = self
            .storage_lock()
            .settings_ref()
            .language
            .trim()
            .to_string();
        if lang.is_empty() {
            "en".to_string()
        } else {
            lang
        }
    }

    fn resolve_job_ipc(&self, ipc_id: &str, payload: Value) {
        if !ipc_id.is_empty() {
            let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id.to_string(),
                ok: true,
                payload,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fail_page_translate(
        &mut self,
        tab_id: &str,
        target_lang: &str,
        source_lang: &str,
        mode: TranslateRenderMode,
        url: &str,
        request_id: &str,
        ipc_id: &str,
        err: TranslateError,
    ) -> IpcReply {
        let rev = self.next_translate_revision(tab_id);
        let ev = build_translate_state_event(
            tab_id,
            false,
            target_lang,
            source_lang,
            None,
            mode,
            TranslatePageStatus::Error,
            0,
            0,
            0,
            None,
            Some(&err),
            url,
            request_id,
            rev,
        );
        self.emit("event:translate-state", ev);
        let res = build_page_error_result(&err, target_lang, mode, None, 0, 0, 0);
        IpcReply::Immediate(ipc_id.to_string(), true, res)
    }

    /// Cancels any active translation job on `tab_id` (optionally emitting `cancelled` or restoring DOM).
    pub(in crate::browser) fn cancel_page_translation(
        &mut self,
        tab_id: &str,
        emit_cancelled: bool,
        restore_dom: bool,
    ) {
        self.translate_scroll_timers.remove(tab_id);
        let removed = self.translate_jobs.remove(tab_id);
        if let Some(mut job) = removed {
            job.cancel_flag.store(true, Ordering::Release);
            if restore_dom {
                if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
                    webview2_hooks::restore_page_translation(wv, &job.secret);
                }
            }
            if !job.initial_resolved && !job.ipc_id.is_empty() {
                let err =
                    TranslateError::new(TranslateErrorCode::Cancelled, "Translation cancelled.");
                self.resolve_job_ipc(
                    &job.ipc_id,
                    build_page_error_result(
                        &err,
                        &job.target_lang,
                        job.mode,
                        job.detected_source_lang.as_deref(),
                        job.translated_count,
                        job.total_count,
                        job.skipped_count,
                    ),
                );
            }
            if emit_cancelled {
                let rev = self.next_translate_revision(tab_id);
                job.revision = rev;
                job.status = TranslatePageStatus::Cancelled;
                job.first_error = Some(TranslateError::new(
                    TranslateErrorCode::Cancelled,
                    "Translation cancelled.",
                ));
                self.emit("event:translate-state", job.to_event_payload(tab_id));
            }
        }
    }

    pub(in crate::browser) fn on_tab_closed_cancel_translate(&mut self, tab_id: &str) {
        self.bump_translate_nav_epoch(tab_id);
        self.cancel_page_translation(tab_id, false, false);
        self.translate_revisions.remove(tab_id);
        self.translate_nav_epochs.remove(tab_id);
        self.translate_scroll_timers.remove(tab_id);
        self.active_selection_req_id.remove(tab_id);
    }

    pub(in crate::browser) fn on_tab_navigated_reset_translate(
        &mut self,
        tab_id: &str,
        new_url: &str,
    ) {
        self.bump_translate_nav_epoch(tab_id);
        self.active_selection_req_id.remove(tab_id);
        self.cancel_page_translation(tab_id, false, false);
        let rev = self.next_translate_revision(tab_id);
        let ev = build_translate_state_event(
            tab_id,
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
            new_url,
            "",
            rev,
        );
        self.emit("event:translate-state", ev);
    }

    pub(in crate::browser) fn start_page_translation(
        &mut self,
        tab_id: String,
        target_lang_opt: Option<String>,
        source_lang_opt: Option<String>,
        mode_opt: Option<TranslateRenderMode>,
        request_id_opt: Option<String>,
        ipc_id: String,
    ) -> IpcReply {
        let fallback_lang = self.default_translate_lang();
        let raw_target = target_lang_opt.unwrap_or(fallback_lang);
        let raw_source = source_lang_opt.unwrap_or_else(|| "auto".to_string());
        let mode = mode_opt.unwrap_or(TranslateRenderMode::Replace);
        let request_id = request_id_opt.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() else {
            return self.fail_page_translate(
                &tab_id,
                &raw_target,
                &raw_source,
                mode,
                "",
                &request_id,
                &ipc_id,
                TranslateError::new(
                    TranslateErrorCode::Unknown,
                    "Target tab could not be found.",
                ),
            );
        };

        // Preflight privacy, forgetful domain, URL, and WebView checks BEFORE scraping DOM.
        if tab.is_private {
            return self.fail_page_translate(
                &tab_id,
                &raw_target,
                &raw_source,
                mode,
                &tab.url,
                &request_id,
                &ipc_id,
                TranslateError::new(
                    TranslateErrorCode::BlockedPrivate,
                    "External translation is disabled in Private mode to prevent page text from leaving your device.",
                ),
            );
        }
        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();
        if forgetful::is_url_forgetful(&tab.url, &forgetful_domains) {
            return self.fail_page_translate(
                &tab_id,
                &raw_target,
                &raw_source,
                mode,
                &tab.url,
                &request_id,
                &ipc_id,
                TranslateError::new(
                    TranslateErrorCode::BlockedForgetful,
                    "External translation is disabled on Forgetful domains to prevent page text from leaving your device.",
                ),
            );
        }
        if !is_http_or_https(&tab.url) {
            return self.fail_page_translate(
                &tab_id,
                &raw_target,
                &raw_source,
                mode,
                &tab.url,
                &request_id,
                &ipc_id,
                TranslateError::new(
                    TranslateErrorCode::UnsupportedUrl,
                    "Only HTTP and HTTPS web pages can be translated.",
                ),
            );
        }
        if tab.is_hibernated
            || tab.is_suspended
            || !self.tab_state.tab_webviews.contains_key(&tab_id)
        {
            return self.fail_page_translate(
                &tab_id,
                &raw_target,
                &raw_source,
                mode,
                &tab.url,
                &request_id,
                &ipc_id,
                TranslateError::new(
                    TranslateErrorCode::UnsupportedUrl,
                    "Wake or reload this tab before translating.",
                ),
            );
        }
        let target_lang = match normalize_lang_code(&raw_target, false) {
            Ok(l) => l,
            Err(err) => {
                return self.fail_page_translate(
                    &tab_id,
                    &raw_target,
                    &raw_source,
                    mode,
                    &tab.url,
                    &request_id,
                    &ipc_id,
                    err,
                );
            }
        };
        let source_lang = match normalize_lang_code(&raw_source, true) {
            Ok(l) => l,
            Err(err) => {
                return self.fail_page_translate(
                    &tab_id,
                    &target_lang,
                    &raw_source,
                    mode,
                    &tab.url,
                    &request_id,
                    &ipc_id,
                    err,
                );
            }
        };

        // Cancel & restore any previous translation job so DOM starts clean for the new job.
        self.cancel_page_translation(&tab_id, false, true);

        let nav_epoch = self.current_translate_nav_epoch(&tab_id);
        let revision = self.next_translate_revision(&tab_id);
        let job_id = uuid::Uuid::new_v4().to_string();
        let secret = uuid::Uuid::new_v4().simple().to_string();
        let job = TranslateJobState {
            job_id: job_id.clone(),
            request_id,
            ipc_id,
            nav_epoch,
            revision,
            tab_url: tab.url.clone(),
            source_lang,
            target_lang,
            mode,
            secret: secret.clone(),
            cancel_flag: Arc::new(AtomicBool::new(false)),
            status: TranslatePageStatus::Translating,
            total_count: 0,
            translated_count: 0,
            failed_count: 0,
            skipped_count: 0,
            detected_source_lang: None,
            provider: None,
            first_error: None,
            post_settle_scan_done: false,
            initial_resolved: false,
            is_extracting: true,
            lang_counts: HashMap::new(),
        };
        let ev_payload = job.to_event_payload(&tab_id);
        self.translate_jobs.insert(tab_id.clone(), job);
        self.emit("event:translate-state", ev_payload);

        if let Some(wv) = self.tab_state.tab_webviews.get(&tab_id) {
            webview2_hooks::extract_page_segments_async(
                wv,
                tab_id,
                job_id,
                nav_epoch,
                secret,
                mode,
                false,
                self.proxy.clone(),
            );
        }
        IpcReply::Deferred
    }

    pub fn on_page_translate_extracted(
        &mut self,
        tab_id: String,
        job_id: String,
        nav_epoch: u64,
        payload: Result<PageTranslateExtractPayload, String>,
    ) {
        let is_incremental = match self.translate_jobs.get_mut(&tab_id) {
            Some(job)
                if job.job_id == job_id
                    && job.nav_epoch == nav_epoch
                    && !job.cancel_flag.load(Ordering::Acquire) =>
            {
                job.is_extracting = false;
                job.initial_resolved
            }
            _ => return,
        };

        let extracted = match payload {
            Ok(p) => p,
            Err(msg) => {
                if is_incremental {
                    return;
                }
                let err = TranslateError::new(TranslateErrorCode::ParseError, msg);
                let rev = self.next_translate_revision(&tab_id);
                if let Some(mut j) = self.translate_jobs.remove(&tab_id) {
                    j.revision = rev;
                    j.status = TranslatePageStatus::Error;
                    j.first_error = Some(err.clone());
                    j.initial_resolved = true;
                    let ev = j.to_event_payload(&tab_id);
                    let res = build_page_error_result(&err, &j.target_lang, j.mode, None, 0, 0, 0);
                    let ipc_id = j.ipc_id.clone();
                    self.emit("event:translate-state", ev);
                    self.resolve_job_ipc(&ipc_id, res);
                }
                return;
            }
        };

        // Guard against navigation races that completed between DOM call and callback.
        let url_mismatch = self.translate_jobs.get(&tab_id).is_some_and(|j| {
            !extracted.doc_url.is_empty() && !base_url_eq(&j.tab_url, &extracted.doc_url)
        });
        if url_mismatch {
            self.cancel_page_translation(&tab_id, false, false);
            return;
        }

        if extracted.segments.is_empty() {
            if is_incremental {
                return;
            }
            let err = TranslateError::new(
                TranslateErrorCode::EmptyPage,
                "No translatable text found on this page.",
            );
            let skipped = extracted.skipped_count;
            let rev = self.next_translate_revision(&tab_id);
            if let Some(mut j) = self.translate_jobs.remove(&tab_id) {
                j.revision = rev;
                j.skipped_count = skipped;
                j.status = TranslatePageStatus::Error;
                j.first_error = Some(err.clone());
                j.initial_resolved = true;
                let ev = j.to_event_payload(&tab_id);
                let res =
                    build_page_error_result(&err, &j.target_lang, j.mode, None, 0, 0, skipped);
                let ipc_id = j.ipc_id.clone();
                self.emit("event:translate-state", ev);
                self.resolve_job_ipc(&ipc_id, res);
            }
            return;
        }

        let Some((is_private, tab_url)) = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| (t.is_private, t.url.clone()))
        else {
            // Fail closed: if the tab vanished before extraction completed, cancel instead of
            // falling back to non-private / non-forgetful egress.
            self.cancel_page_translation(&tab_id, false, false);
            return;
        };
        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();
        let is_forgetful = forgetful::is_url_forgetful(&tab_url, &forgetful_domains);

        let chunks = pack_segment_chunks(extracted.segments);
        let added_count: usize = chunks.iter().map(|c| c.segments.len()).sum();
        let rev = self.next_translate_revision(&tab_id);
        let (ev_payload, source_lang, target_lang, cancel_flag, skipped_count) = {
            let Some(j) = self.translate_jobs.get_mut(&tab_id) else {
                return;
            };
            j.revision = rev;
            j.total_count += added_count;
            j.skipped_count = j.skipped_count.max(extracted.skipped_count);
            j.status = TranslatePageStatus::Translating;
            (
                j.to_event_payload(&tab_id),
                j.source_lang.clone(),
                j.target_lang.clone(),
                Arc::clone(&j.cancel_flag),
                j.skipped_count,
            )
        };
        self.emit("event:translate-state", ev_payload);

        let proxy = self.proxy.clone();

        std::thread::spawn(move || {
            let tier0: Vec<SegmentChunk> = chunks.iter().filter(|c| c.tier == 0).cloned().collect();
            let rest: Vec<SegmentChunk> = chunks.iter().filter(|c| c.tier > 0).cloned().collect();

            let send_chunk = |chunk: &SegmentChunk| {
                if cancel_flag.load(Ordering::Acquire) {
                    return;
                }
                let texts: Vec<String> = chunk.segments.iter().map(|s| s.text.clone()).collect();
                let res = translator::translate_batch_detailed(
                    texts,
                    &source_lang,
                    &target_lang,
                    is_private,
                    is_forgetful,
                    chunk.is_html,
                    Some(&cancel_flag),
                );
                if cancel_flag.load(Ordering::Acquire) {
                    return;
                }
                match res {
                    Ok(batch) => {
                        let mut apply_items = Vec::new();
                        let mut local_langs: HashMap<String, usize> = HashMap::new();
                        for (seg, out) in chunk.segments.iter().zip(batch.items) {
                            if out.ok {
                                if let Some(ref det) = out.detected_source_lang {
                                    *local_langs.entry(det.clone()).or_insert(0) += 1;
                                }
                                if !out.translated_text.is_empty() {
                                    apply_items.push(PageTranslateApplyItem {
                                        id: seg.id,
                                        text: out.translated_text,
                                        is_html: seg.is_html,
                                    });
                                }
                            }
                        }
                        let _ = proxy.send_event(UserEvent::PageTranslateChunkReady {
                            tab_id: tab_id.clone(),
                            job_id: job_id.clone(),
                            nav_epoch,
                            items: apply_items,
                            lang_counts: local_langs,
                            provider: batch.provider,
                            translated_count: batch.translated_count,
                            failed_count: batch.failed_count,
                            first_error: batch.first_error,
                            is_incremental,
                        });
                    }
                    Err(err) => {
                        let _ = proxy.send_event(UserEvent::PageTranslateChunkReady {
                            tab_id: tab_id.clone(),
                            job_id: job_id.clone(),
                            nav_epoch,
                            items: Vec::new(),
                            lang_counts: HashMap::new(),
                            provider: "google-free".to_string(),
                            translated_count: 0,
                            failed_count: chunk.segments.len(),
                            first_error: Some(err),
                            is_incremental,
                        });
                    }
                }
            };

            // Tier 0 runs first so the visible viewport updates immediately and detects same-language pages.
            if !is_incremental && source_lang == "auto" && !tier0.is_empty() {
                let first_chunk = &tier0[0];
                let texts: Vec<String> = first_chunk
                    .segments
                    .iter()
                    .map(|s| s.text.clone())
                    .collect();
                if let Ok(batch) = translator::translate_batch_detailed(
                    texts,
                    &source_lang,
                    &target_lang,
                    is_private,
                    is_forgetful,
                    first_chunk.is_html,
                    Some(&cancel_flag),
                ) {
                    let mut local_langs: HashMap<String, usize> = HashMap::new();
                    let mut apply_items = Vec::new();
                    for (seg, out) in first_chunk.segments.iter().zip(batch.items) {
                        if out.ok {
                            if let Some(ref det) = out.detected_source_lang {
                                *local_langs.entry(det.clone()).or_insert(0) += 1;
                            }
                            if !out.translated_text.is_empty() {
                                apply_items.push(PageTranslateApplyItem {
                                    id: seg.id,
                                    text: out.translated_text,
                                    is_html: seg.is_html,
                                });
                            }
                        }
                    }
                    if let Some(same_lang) = is_same_language_majority(&local_langs, &target_lang) {
                        cancel_flag.store(true, Ordering::Release);
                        let _ = proxy.send_event(UserEvent::PageTranslateJobFinished {
                            tab_id,
                            job_id,
                            nav_epoch,
                            skipped_count,
                            is_incremental,
                            same_language_detected: Some(same_lang),
                        });
                        return;
                    }
                    if !cancel_flag.load(Ordering::Acquire) {
                        let _ = proxy.send_event(UserEvent::PageTranslateChunkReady {
                            tab_id: tab_id.clone(),
                            job_id: job_id.clone(),
                            nav_epoch,
                            items: apply_items,
                            lang_counts: local_langs,
                            provider: batch.provider,
                            translated_count: batch.translated_count,
                            failed_count: batch.failed_count,
                            first_error: batch.first_error,
                            is_incremental,
                        });
                    }
                } else {
                    send_chunk(first_chunk);
                }
                for chunk in &tier0[1..] {
                    if cancel_flag.load(Ordering::Acquire) {
                        break;
                    }
                    send_chunk(chunk);
                }
            } else {
                for chunk in &tier0 {
                    if cancel_flag.load(Ordering::Acquire) {
                        break;
                    }
                    send_chunk(chunk);
                }
            }

            // Stream remaining Tier 1 & Tier 2 chunks with bounded concurrency (max 3 workers).
            if !rest.is_empty() && !cancel_flag.load(Ordering::Acquire) {
                let next_idx = AtomicUsize::new(0);
                let workers = rest.len().clamp(1, MAX_PARALLEL_CHUNK_WORKERS);
                std::thread::scope(|scope| {
                    for _ in 0..workers {
                        scope.spawn(|| loop {
                            if cancel_flag.load(Ordering::Acquire) {
                                break;
                            }
                            let idx = next_idx.fetch_add(1, Ordering::AcqRel);
                            if idx >= rest.len() {
                                break;
                            }
                            send_chunk(&rest[idx]);
                        });
                    }
                });
            }

            if !cancel_flag.load(Ordering::Acquire) {
                let _ = proxy.send_event(UserEvent::PageTranslateJobFinished {
                    tab_id,
                    job_id,
                    nav_epoch,
                    skipped_count,
                    is_incremental,
                    same_language_detected: None,
                });
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn on_page_translate_chunk_ready(
        &mut self,
        tab_id: String,
        job_id: String,
        nav_epoch: u64,
        items: Vec<PageTranslateApplyItem>,
        lang_counts: HashMap<String, usize>,
        provider: String,
        translated_count: usize,
        failed_count: usize,
        first_error: Option<TranslateError>,
        _is_incremental: bool,
    ) {
        let rev = self.next_translate_revision(&tab_id);
        let (ev_payload, apply_info) = {
            let Some(job) = self.translate_jobs.get_mut(&tab_id) else {
                return;
            };
            if job.job_id != job_id
                || job.nav_epoch != nav_epoch
                || job.cancel_flag.load(Ordering::Acquire)
            {
                return;
            }
            let apply_info = (!items.is_empty()).then(|| (job.secret.clone(), job.mode));
            for (k, v) in lang_counts {
                *job.lang_counts.entry(k).or_insert(0) += v;
            }
            job.detected_source_lang = majority_lang(&job.lang_counts);
            job.provider = Some(provider);
            job.translated_count += translated_count;
            job.failed_count += failed_count;
            if job.first_error.is_none() {
                job.first_error = first_error;
            }
            job.revision = rev;
            job.status = TranslatePageStatus::Translating;
            (job.to_event_payload(&tab_id), apply_info)
        };
        if let Some((secret, mode)) = apply_info {
            if let Some(wv) = self.tab_state.tab_webviews.get(&tab_id) {
                webview2_hooks::apply_translated_chunk(wv, &secret, &items, mode);
            }
        }
        self.emit("event:translate-state", ev_payload);
    }

    pub fn on_page_translate_job_finished(
        &mut self,
        tab_id: String,
        job_id: String,
        nav_epoch: u64,
        skipped_count: usize,
        is_incremental: bool,
        same_language_detected: Option<String>,
    ) {
        let rev = self.next_translate_revision(&tab_id);
        if let Some(det_lang) = same_language_detected {
            let err = TranslateError::new(
                TranslateErrorCode::SameLanguage,
                "This page is already in the selected language.",
            );
            let matched = self
                .translate_jobs
                .get(&tab_id)
                .is_some_and(|j| j.job_id == job_id && j.nav_epoch == nav_epoch);
            if !matched {
                return;
            }
            if let Some(mut job) = self.translate_jobs.remove(&tab_id) {
                job.revision = rev;
                job.detected_source_lang = Some(det_lang.clone());
                job.status = TranslatePageStatus::Error;
                job.first_error = Some(err.clone());
                job.initial_resolved = true;
                let ev = job.to_event_payload(&tab_id);
                let res = build_page_error_result(
                    &err,
                    &job.target_lang,
                    job.mode,
                    Some(&det_lang),
                    0,
                    job.total_count,
                    skipped_count,
                );
                let ipc_id = job.ipc_id.clone();
                self.emit("event:translate-state", ev);
                self.resolve_job_ipc(&ipc_id, res);
            }
            return;
        }

        let (ev_payload, ipc_to_resolve, should_schedule_post_settle, cancel_flag) = {
            let Some(job) = self.translate_jobs.get_mut(&tab_id) else {
                return;
            };
            if job.job_id != job_id
                || job.nav_epoch != nav_epoch
                || job.cancel_flag.load(Ordering::Acquire)
            {
                return;
            }
            job.revision = rev;
            job.skipped_count = job.skipped_count.max(skipped_count);
            if job.translated_count == 0 && job.failed_count > 0 {
                job.status = TranslatePageStatus::Error;
            } else if job.failed_count > 0 {
                job.status = TranslatePageStatus::Partial;
            } else {
                job.status = TranslatePageStatus::Translated;
            }
            let ev_payload = job.to_event_payload(&tab_id);

            let ipc_payload = if !job.initial_resolved {
                job.initial_resolved = true;
                let ok = job.status != TranslatePageStatus::Error;
                let mut res = json!({
                    "ok": ok,
                    "status": job.status.as_str(),
                    "count": job.translated_count,
                    "totalCount": job.total_count,
                    "skippedCount": job.skipped_count,
                    "targetLang": job.target_lang,
                    "mode": job.mode.as_str(),
                });
                if let Some(map) = res.as_object_mut() {
                    if let Some(ref det) = job.detected_source_lang {
                        map.insert("detectedSourceLang".to_string(), json!(det));
                    }
                    if let Some(ref prov) = job.provider {
                        map.insert("provider".to_string(), json!(prov));
                    }
                    if let Some(ref err) = job.first_error {
                        map.insert("errorCode".to_string(), json!(err.code.as_str()));
                        map.insert("error".to_string(), json!(err.message));
                    }
                }
                Some((job.ipc_id.clone(), res))
            } else {
                None
            };
            let post_settle = !is_incremental
                && !job.post_settle_scan_done
                && job.status != TranslatePageStatus::Error;
            if post_settle {
                job.post_settle_scan_done = true;
            }
            (
                ev_payload,
                ipc_payload,
                post_settle,
                Arc::clone(&job.cancel_flag),
            )
        };
        self.emit("event:translate-state", ev_payload);

        if let Some((ipc_id, payload)) = ipc_to_resolve {
            self.resolve_job_ipc(&ipc_id, payload);
        }

        // One-shot post-settle scan catches late-hydrating SPA content without idle polling.
        if should_schedule_post_settle {
            let proxy = self.proxy.clone();
            std::thread::spawn(move || {
                let step = Duration::from_millis(50);
                let mut elapsed = Duration::ZERO;
                while elapsed < POST_SETTLE_DELAY {
                    if cancel_flag.load(Ordering::Acquire) {
                        return;
                    }
                    std::thread::sleep(step);
                    elapsed += step;
                }
                if !cancel_flag.load(Ordering::Acquire) {
                    let _ = proxy.send_event(UserEvent::PageTranslatePostSettleScan {
                        tab_id,
                        job_id,
                        nav_epoch,
                    });
                }
            });
        }
    }

    pub fn on_page_translate_post_settle_scan(
        &mut self,
        tab_id: String,
        job_id: String,
        nav_epoch: u64,
    ) {
        self.trigger_incremental_rescan(&tab_id, Some((&job_id, nav_epoch)));
    }

    /// Triggers a debounced incremental DOM scan when the user scrolls a translated tab (infinite scroll).
    pub(in crate::browser) fn maybe_rescan_translated_tab_on_scroll(&mut self, tab_id: &str) {
        let now = Instant::now();
        if let Some(last) = self.translate_scroll_timers.get(tab_id) {
            if now.duration_since(*last) < SCROLL_RESCAN_DEBOUNCE {
                return;
            }
        }
        if !self.translate_jobs.contains_key(tab_id) {
            return;
        }
        self.translate_scroll_timers.insert(tab_id.to_string(), now);
        self.trigger_incremental_rescan(tab_id, None);
    }

    fn trigger_incremental_rescan(&mut self, tab_id: &str, expect: Option<(&str, u64)>) {
        let Some(job) = self.translate_jobs.get_mut(tab_id) else {
            return;
        };
        if let Some((jid, epoch)) = expect {
            if job.job_id != jid || job.nav_epoch != epoch {
                return;
            }
        }
        if job.cancel_flag.load(Ordering::Acquire)
            || job.is_extracting
            || !matches!(
                job.status,
                TranslatePageStatus::Translated | TranslatePageStatus::Partial
            )
        {
            return;
        }
        job.is_extracting = true;
        let job_id = job.job_id.clone();
        let nav_epoch = job.nav_epoch;
        let secret = job.secret.clone();
        let mode = job.mode;
        if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
            webview2_hooks::extract_page_segments_async(
                wv,
                tab_id.to_string(),
                job_id,
                nav_epoch,
                secret,
                mode,
                true,
                self.proxy.clone(),
            );
        } else {
            job.is_extracting = false;
        }
    }

    pub(super) fn handle_tab_translate_cancel(&mut self, msg: &IpcMessage) -> IpcReply {
        let tab_id = if let Some(obj) = msg.args.first().and_then(Value::as_object) {
            obj.get("tabId")
                .and_then(Value::as_str)
                .map(String::from)
                .or_else(|| self.tab_state.active_tab_id.clone())
                .unwrap_or_default()
        } else {
            msg.args
                .first()
                .and_then(Value::as_str)
                .map(String::from)
                .or_else(|| self.tab_state.active_tab_id.clone())
                .unwrap_or_default()
        };
        self.cancel_page_translation(&tab_id, true, false);
        IpcReply::Immediate(msg.id.clone(), true, json!({ "ok": true }))
    }

    pub(super) fn handle_tab_translate_set_mode(&mut self, msg: &IpcMessage) -> IpcReply {
        let (tab_id, mode_raw) = if let Some(obj) = msg.args.first().and_then(Value::as_object) {
            (
                obj.get("tabId")
                    .and_then(Value::as_str)
                    .map(String::from)
                    .or_else(|| self.tab_state.active_tab_id.clone())
                    .unwrap_or_default(),
                obj.get("mode")
                    .and_then(Value::as_str)
                    .unwrap_or("replace")
                    .to_string(),
            )
        } else {
            (
                msg.args
                    .first()
                    .and_then(Value::as_str)
                    .map(String::from)
                    .or_else(|| self.tab_state.active_tab_id.clone())
                    .unwrap_or_default(),
                msg.args
                    .get(1)
                    .and_then(Value::as_str)
                    .unwrap_or("replace")
                    .to_string(),
            )
        };
        let mode = TranslateRenderMode::parse(&mode_raw);
        let rev = self.next_translate_revision(&tab_id);
        let (secret, ev_payload) = {
            let Some(job) = self.translate_jobs.get_mut(&tab_id) else {
                return IpcReply::Immediate(
                    msg.id.clone(),
                    true,
                    json!({
                        "ok": false,
                        "errorCode": TranslateErrorCode::EmptyPage.as_str(),
                        "error": "No active translation on this tab.",
                    }),
                );
            };
            job.mode = mode;
            job.revision = rev;
            (job.secret.clone(), job.to_event_payload(&tab_id))
        };
        if let Some(wv) = self.tab_state.tab_webviews.get(&tab_id) {
            webview2_hooks::set_page_translate_mode(wv, &secret, mode);
        }
        self.emit("event:translate-state", ev_payload);
        IpcReply::Immediate(
            msg.id.clone(),
            true,
            json!({ "ok": true, "mode": mode.as_str() }),
        )
    }
}
