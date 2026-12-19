//! Deterministic LWW + tombstone CRDT merge, tombstone pruning, and settings extraction.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::models::{BrowserSettings, HistoryEntry, SavedTab};

use super::sanitize::sanitize_settings_value_for_key;
use super::types::{SyncCollectionsConfig, SyncRecord, SyncSnapshot};
use super::{SYNCED_SETTINGS_KEYS, TOMBSTONE_TTL_MS};

fn canonicalize_json_value(val: &serde_json::Value) -> serde_json::Value {
    match val {
        serde_json::Value::Object(map) => {
            let mut sorted = BTreeMap::new();
            for (k, v) in map {
                sorted.insert(k.clone(), canonicalize_json_value(v));
            }
            let mut out = serde_json::Map::new();
            for (k, v) in sorted {
                out.insert(k, v);
            }
            serde_json::Value::Object(out)
        }
        serde_json::Value::Array(arr) => {
            serde_json::Value::Array(arr.iter().map(canonicalize_json_value).collect())
        }
        other => other.clone(),
    }
}

fn canonical_payload_sha256<T: Serialize>(rec: &SyncRecord<T>) -> [u8; 32] {
    let val = match serde_json::to_value(&rec.payload) {
        Ok(v) => canonicalize_json_value(&v),
        Err(_) => serde_json::Value::Null,
    };
    let bytes = serde_json::to_vec(&val).unwrap_or_default();
    let digest = Sha256::digest(&bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Effective timestamp `max(updated_at, deleted_at.unwrap_or(0))`.
pub fn effective_record_ts<T>(rec: &SyncRecord<T>) -> u64 {
    rec.updated_at.max(rec.deleted_at.unwrap_or(0))
}

/// Deterministic total-order LWW + tombstone CRDT merge.
///
/// Guarantees commutativity (`merge(A, B) == merge(B, A)`), associativity, and idempotency.
pub fn merge_record<T: Clone + Serialize>(
    local: &SyncRecord<T>,
    remote: &SyncRecord<T>,
) -> SyncRecord<T> {
    let l_ts = effective_record_ts(local);
    let r_ts = effective_record_ts(remote);
    if l_ts != r_ts {
        return if l_ts > r_ts {
            local.clone()
        } else {
            remote.clone()
        };
    }

    let l_tie = (
        local.deleted,
        local.device_id.as_str(),
        canonical_payload_sha256(local),
    );
    let r_tie = (
        remote.deleted,
        remote.device_id.as_str(),
        canonical_payload_sha256(remote),
    );
    if l_tie >= r_tie {
        local.clone()
    } else {
        remote.clone()
    }
}

fn merge_record_map<T: Clone + Serialize>(
    local: &BTreeMap<String, SyncRecord<T>>,
    remote: &BTreeMap<String, SyncRecord<T>>,
) -> BTreeMap<String, SyncRecord<T>> {
    let mut merged = local.clone();
    for (id, r_rec) in remote {
        match merged.get(id) {
            Some(l_rec) => {
                let winner = merge_record(l_rec, r_rec);
                merged.insert(id.clone(), winner);
            }
            None => {
                merged.insert(id.clone(), r_rec.clone());
            }
        }
    }
    merged
}

fn merge_history_lists(
    local: &Option<Vec<HistoryEntry>>,
    remote: &Option<Vec<HistoryEntry>>,
) -> Option<Vec<HistoryEntry>> {
    match (local, remote) {
        (None, None) => None,
        (Some(l), None) => Some(l.clone()),
        (None, Some(r)) => Some(r.clone()),
        (Some(l), Some(r)) => {
            let mut by_key: HashMap<(String, String), HistoryEntry> =
                HashMap::with_capacity(l.len() + r.len());
            for item in l.iter().chain(r.iter()) {
                let ws = item
                    .workspace_id
                    .as_deref()
                    .unwrap_or("ws-default")
                    .to_string();
                let key = (ws, item.url.clone());
                match by_key.get_mut(&key) {
                    Some(existing) => {
                        existing.visit_count = existing.visit_count.max(item.visit_count);
                        if item.last_visited_at > existing.last_visited_at {
                            existing.last_visited_at = item.last_visited_at;
                            if !item.title.is_empty() {
                                existing.title = item.title.clone();
                            }
                            if item.favicon.is_some() {
                                existing.favicon = item.favicon.clone();
                            }
                        }
                    }
                    None => {
                        by_key.insert(key, item.clone());
                    }
                }
            }
            let mut merged: Vec<HistoryEntry> = by_key.into_values().collect();
            merged.sort_by(|a, b| {
                b.last_visited_at
                    .cmp(&a.last_visited_at)
                    .then_with(|| a.id.cmp(&b.id))
            });
            merged.truncate(5000);
            Some(merged)
        }
    }
}

fn merge_open_tabs(
    local: &Option<Vec<SavedTab>>,
    remote: &Option<Vec<SavedTab>>,
) -> Option<Vec<SavedTab>> {
    match (local, remote) {
        (None, None) => None,
        (Some(l), None) => Some(l.clone()),
        (None, Some(r)) => Some(r.clone()),
        (Some(l), Some(r)) => {
            let mut out = r.clone();
            for tab in l {
                if !out.iter().any(|t| t.id == tab.id) {
                    out.push(tab.clone());
                }
            }
            out.truncate(500);
            Some(out)
        }
    }
}

pub(super) fn vault_envelope_updated_at(raw: &str) -> u64 {
    serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .and_then(|v| v.get("updatedAt").and_then(|u| u.as_u64()))
        .unwrap_or(0)
}

fn merge_vault_envelopes(local: &Option<String>, remote: &Option<String>) -> Option<String> {
    match (local, remote) {
        (None, None) => None,
        (Some(l), None) => Some(l.clone()),
        (None, Some(r)) => Some(r.clone()),
        (Some(l), Some(r)) => {
            if vault_envelope_updated_at(r) >= vault_envelope_updated_at(l) {
                Some(r.clone())
            } else {
                Some(l.clone())
            }
        }
    }
}

/// Deterministically merges two `SyncSnapshot`s across all collections.
pub fn merge_snapshots(local: &SyncSnapshot, remote: &SyncSnapshot) -> SyncSnapshot {
    SyncSnapshot {
        bookmarks: merge_record_map(&local.bookmarks, &remote.bookmarks),
        settings: merge_record_map(&local.settings, &remote.settings),
        workspaces: merge_record_map(&local.workspaces, &remote.workspaces),
        reading_list: merge_record_map(&local.reading_list, &remote.reading_list),
        history: merge_history_lists(&local.history, &remote.history),
        open_tabs: merge_open_tabs(&local.open_tabs, &remote.open_tabs),
        vault_envelope_json: merge_vault_envelopes(
            &local.vault_envelope_json,
            &remote.vault_envelope_json,
        ),
    }
}

/// Garbage-collects tombstones older than `TOMBSTONE_TTL_MS` (30 days).
pub fn prune_expired_tombstones(snapshot: &mut SyncSnapshot, now_ms: u64) {
    let keep = |deleted: bool, deleted_at: Option<u64>, updated_at: u64| -> bool {
        if !deleted {
            return true;
        }
        let ts = deleted_at.unwrap_or(updated_at).max(updated_at);
        now_ms.saturating_sub(ts) <= TOMBSTONE_TTL_MS
    };
    snapshot
        .bookmarks
        .retain(|_, r| keep(r.deleted, r.deleted_at, r.updated_at));
    snapshot
        .settings
        .retain(|_, r| keep(r.deleted, r.deleted_at, r.updated_at));
    snapshot
        .workspaces
        .retain(|_, r| keep(r.deleted, r.deleted_at, r.updated_at));
    snapshot
        .reading_list
        .retain(|_, r| keep(r.deleted, r.deleted_at, r.updated_at));
}

/// Filters a `SyncSnapshot` down to only the user-enabled collections before export/upload.
pub fn filter_snapshot_by_collections(
    snapshot: &SyncSnapshot,
    collections: &SyncCollectionsConfig,
) -> SyncSnapshot {
    SyncSnapshot {
        bookmarks: if collections.bookmarks {
            snapshot.bookmarks.clone()
        } else {
            BTreeMap::new()
        },
        settings: if collections.settings {
            snapshot.settings.clone()
        } else {
            BTreeMap::new()
        },
        workspaces: if collections.workspaces {
            snapshot.workspaces.clone()
        } else {
            BTreeMap::new()
        },
        reading_list: if collections.reading_list {
            snapshot.reading_list.clone()
        } else {
            BTreeMap::new()
        },
        history: if collections.history {
            snapshot.history.clone()
        } else {
            None
        },
        open_tabs: if collections.open_tabs {
            snapshot.open_tabs.clone()
        } else {
            None
        },
        vault_envelope_json: if collections.vault {
            snapshot.vault_envelope_json.clone()
        } else {
            None
        },
    }
}

pub(super) fn json_values_equal(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    canonicalize_json_value(a) == canonicalize_json_value(b)
}

pub(super) fn extract_synced_settings_map(
    settings: &BrowserSettings,
) -> BTreeMap<String, serde_json::Value> {
    let mut out = BTreeMap::new();
    let Ok(serde_json::Value::Object(map)) = serde_json::to_value(settings) else {
        return out;
    };
    for &key in SYNCED_SETTINGS_KEYS {
        if let Some(raw_val) = map.get(key) {
            if let Some(clean_val) = sanitize_settings_value_for_key(key, raw_val) {
                out.insert(key.to_string(), clean_val);
            }
        }
    }
    out
}
