//! Bounded multi-tab AI DOM extraction collector registry and URL classification helpers.

use super::super::DraftAiConfig;
use super::ai_core::clear_ai_attachments;
use aether_pilot::TabPrivacyContext;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

pub(super) const MT_REQ_PREFIX: &str = "__aether_mt__:";
pub(super) const MT_COLLECTOR_TTL: Duration = Duration::from_secs(120);
const MAX_MULTI_TAB_COLLECTORS: usize = 32;

pub(super) struct MultiTabSlot {
    pub(super) page_title: String,
    pub(super) page_url: String,
    pub(super) page_text: String,
    pub(super) privacy: TabPrivacyContext,
    pub(super) received: bool,
}

pub(super) struct MultiTabCollector {
    pub(super) request_id: String,
    pub(super) is_stream: bool,
    pub(super) summarize_lang: Option<String>,
    pub(super) memory_block: Option<String>,
    pub(super) messages: Vec<(String, String)>,
    pub(super) draft_config: Option<DraftAiConfig>,
    pub(super) tabs: Vec<MultiTabSlot>,
    pub(super) received_count: usize,
    pub(super) created_at: Instant,
}

pub(super) struct ResolvedTabContext {
    pub(super) tab_id: String,
    pub(super) page_title: String,
    pub(super) page_url: String,
    pub(super) is_private: bool,
    pub(super) strict_isolation: bool,
}

pub(super) static MULTI_TAB_COLLECTORS: LazyLock<Mutex<HashMap<String, MultiTabCollector>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) fn insert_multi_tab_collector(ipc_id: String, collector: MultiTabCollector) {
    let mut evicted_ids = Vec::new();
    if let Ok(mut map) = MULTI_TAB_COLLECTORS.lock() {
        let now = Instant::now();
        map.retain(|id, c| {
            let keep = now.duration_since(c.created_at) < MT_COLLECTOR_TTL;
            if !keep {
                evicted_ids.push(id.clone());
            }
            keep
        });
        while map.len() >= MAX_MULTI_TAB_COLLECTORS && !map.contains_key(&ipc_id) {
            let Some(oldest_id) = map
                .iter()
                .min_by_key(|(_, c)| c.created_at)
                .map(|(id, _)| id.clone())
            else {
                break;
            };
            map.remove(&oldest_id);
            evicted_ids.push(oldest_id);
        }
        map.insert(ipc_id, collector);
    }
    for evicted in evicted_ids {
        clear_ai_attachments(&evicted);
    }
}

pub(super) fn remove_multi_tab_collector(ipc_id: &str) -> Option<MultiTabCollector> {
    MULTI_TAB_COLLECTORS
        .lock()
        .ok()
        .and_then(|mut map| map.remove(ipc_id))
}

pub(in crate::browser) fn discard_multi_tab_collector(ipc_id: &str) -> bool {
    remove_multi_tab_collector(ipc_id).is_some()
}

pub(super) fn encode_multi_tab_request_id(idx: usize, request_id: &str) -> String {
    format!("{MT_REQ_PREFIX}{idx}::{request_id}")
}

pub(super) fn parse_multi_tab_slot(encoded_request_id: &str) -> Option<usize> {
    let rest = encoded_request_id.strip_prefix(MT_REQ_PREFIX)?;
    let (idx_str, _) = rest.split_once("::")?;
    idx_str.parse::<usize>().ok()
}

pub(super) fn parse_context_tab_ids(obj: &Value) -> Vec<String> {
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

pub(super) fn is_skippable_context_url(url: &str) -> bool {
    let trimmed = url.trim().to_ascii_lowercase();
    trimmed.is_empty()
        || trimmed.starts_with("aether://")
        || trimmed.starts_with("about:")
        || trimmed.starts_with("chrome://")
        || trimmed.starts_with("edge://")
}

pub(super) fn is_internal_screenshot_url(url: &str) -> bool {
    let trimmed = url.trim().to_ascii_lowercase();
    trimmed.is_empty()
        || trimmed.starts_with("aether://")
        || trimmed.starts_with("about:")
        || trimmed.starts_with("chrome:")
        || trimmed.starts_with("edge:")
}


#[cfg(test)]
mod collector_tests {
    use super::*;
    use super::super::ai_core::{store_ai_attachments, take_ai_attachments};
    use crate::translator::AiImageAttachment;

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

    #[test]
    fn multi_tab_collectors_enforce_hard_cap_and_evict_oldest() {
        let base = Instant::now();
        let prefix = format!("cap-{}", uuid::Uuid::new_v4());
        let first_id = format!("{prefix}-0");
        store_ai_attachments(&first_id, vec![sample_attachment()]);
        for i in 0..(MAX_MULTI_TAB_COLLECTORS + 5) {
            let id = format!("{prefix}-{i}");
            insert_multi_tab_collector(
                id,
                make_collector(&format!("req-{i}"), base + Duration::from_millis(i as u64)),
            );
        }
        assert!(remove_multi_tab_collector(&first_id).is_none());
        assert!(take_ai_attachments(&first_id).is_empty());
        let len = MULTI_TAB_COLLECTORS.lock().unwrap().len();
        assert!(len <= MAX_MULTI_TAB_COLLECTORS);
    }
}
