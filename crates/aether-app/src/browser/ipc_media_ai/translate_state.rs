//! Progressive full-page translation job registry, viewport-first streaming, cancellation,
//! bilingual mode toggle, restore, and debounced SPA re-scan orchestration.

use crate::translator::{
    langs_match, TranslateError, TranslatePageStatus, TranslateRenderMode,
};
use crate::webview2_hooks::PageTranslateSegment;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

pub(super) const CHUNK_MAX_ITEMS: usize = 40;
pub(super) const CHUNK_MAX_CHARS: usize = 2400;
pub(super) const MAX_PARALLEL_CHUNK_WORKERS: usize = 3;
pub(super) const SCROLL_RESCAN_DEBOUNCE: Duration = Duration::from_millis(400);
pub(super) const POST_SETTLE_DELAY: Duration = Duration::from_millis(1200);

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
    pub(super) fn to_event_payload(&self, tab_id: &str) -> Value {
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

