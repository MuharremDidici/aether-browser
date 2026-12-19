//! URL, favicon, settings, snapshot, and encrypted vault-envelope sanitization.

use super::types::{SyncRecord, SyncSnapshot};
use super::SYNCED_SETTINGS_KEYS;

/// Validates safe URLs for synced bookmarks/reading-list items (never `javascript:`, `file:`,
/// `vbscript:`, `data:text/html`, etc.).
pub fn is_safe_synced_url(raw_url: &str, allow_aether_scheme: bool) -> bool {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    match parsed.scheme().to_ascii_lowercase().as_str() {
        "http" | "https" => parsed.host_str().is_some_and(|h| !h.is_empty()),
        "aether" if allow_aether_scheme => {
            parsed.host_str().is_some_and(|h| !h.is_empty())
                || !parsed.path().trim_matches('/').is_empty()
        }
        _ => false,
    }
}

pub(super) fn sanitize_synced_favicon(raw: &Option<String>) -> Option<String> {
    let fav = raw.as_deref()?.trim();
    if fav.is_empty() || fav.chars().any(char::is_control) {
        return None;
    }
    let lower = fav.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("data:image/png;")
        || lower.starts_with("data:image/jpeg;")
        || lower.starts_with("data:image/gif;")
        || lower.starts_with("data:image/webp;")
    {
        Some(fav.to_string())
    } else {
        None
    }
}

pub(super) fn sanitize_settings_value_for_key(
    key: &str,
    val: &serde_json::Value,
) -> Option<serde_json::Value> {
    if !SYNCED_SETTINGS_KEYS.contains(&key) {
        return None;
    }
    match key {
        "tunnel" => {
            let mut obj = val.as_object()?.clone();
            // Never sync local proxy credentials / DPAPI blobs across devices.
            obj.insert("customProxyUrl".to_string(), serde_json::json!(""));
            Some(serde_json::Value::Object(obj))
        }
        "ntpWidgets" => {
            let mut obj = val.as_object()?.clone();
            if let Some(wp) = obj.get("customWallpaperUrl").and_then(|v| v.as_str()) {
                if !wp.trim().is_empty() && !is_safe_synced_url(wp, false) {
                    obj.insert("customWallpaperUrl".to_string(), serde_json::json!(""));
                }
            }
            Some(serde_json::Value::Object(obj))
        }
        _ => Some(val.clone()),
    }
}

pub(super) fn sanitize_snapshot_for_export(snapshot: &SyncSnapshot) -> SyncSnapshot {
    sanitize_snapshot_inner(snapshot)
}

pub(super) fn sanitize_snapshot_on_import(snapshot: &SyncSnapshot) -> SyncSnapshot {
    sanitize_snapshot_inner(snapshot)
}

fn sanitize_snapshot_inner(snapshot: &SyncSnapshot) -> SyncSnapshot {
    let mut out = SyncSnapshot::default();
    for (id, rec) in &snapshot.bookmarks {
        if rec.deleted {
            out.bookmarks.insert(
                id.clone(),
                SyncRecord {
                    id: rec.id.clone(),
                    updated_at: rec.updated_at,
                    deleted: true,
                    deleted_at: rec.deleted_at,
                    device_id: rec.device_id.clone(),
                    payload: None,
                },
            );
            continue;
        }
        if let Some(ref bm) = rec.payload {
            if is_safe_synced_url(&bm.url, true) {
                let mut clean_bm = bm.clone();
                clean_bm.favicon = sanitize_synced_favicon(&bm.favicon);
                out.bookmarks.insert(
                    id.clone(),
                    SyncRecord {
                        id: rec.id.clone(),
                        updated_at: rec.updated_at,
                        deleted: false,
                        deleted_at: rec.deleted_at,
                        device_id: rec.device_id.clone(),
                        payload: Some(clean_bm),
                    },
                );
            }
        }
    }

    for (key, rec) in &snapshot.settings {
        if !SYNCED_SETTINGS_KEYS.contains(&key.as_str()) {
            continue;
        }
        if rec.deleted {
            out.settings.insert(
                key.clone(),
                SyncRecord {
                    id: rec.id.clone(),
                    updated_at: rec.updated_at,
                    deleted: true,
                    deleted_at: rec.deleted_at,
                    device_id: rec.device_id.clone(),
                    payload: None,
                },
            );
            continue;
        }
        if let Some(ref val) = rec.payload {
            if let Some(clean_val) = sanitize_settings_value_for_key(key, val) {
                out.settings.insert(
                    key.clone(),
                    SyncRecord {
                        id: rec.id.clone(),
                        updated_at: rec.updated_at,
                        deleted: false,
                        deleted_at: rec.deleted_at,
                        device_id: rec.device_id.clone(),
                        payload: Some(clean_val),
                    },
                );
            }
        }
    }

    for (id, rec) in &snapshot.workspaces {
        if rec.deleted {
            out.workspaces.insert(
                id.clone(),
                SyncRecord {
                    id: rec.id.clone(),
                    updated_at: rec.updated_at,
                    deleted: true,
                    deleted_at: rec.deleted_at,
                    device_id: rec.device_id.clone(),
                    payload: None,
                },
            );
            continue;
        }
        if let Some(ref ws) = rec.payload {
            if !ws.partition.trim().starts_with("private:") {
                out.workspaces.insert(
                    id.clone(),
                    SyncRecord {
                        id: rec.id.clone(),
                        updated_at: rec.updated_at,
                        deleted: false,
                        deleted_at: rec.deleted_at,
                        device_id: rec.device_id.clone(),
                        payload: Some(ws.clone()),
                    },
                );
            }
        }
    }

    for (id, rec) in &snapshot.reading_list {
        if rec.deleted {
            out.reading_list.insert(
                id.clone(),
                SyncRecord {
                    id: rec.id.clone(),
                    updated_at: rec.updated_at,
                    deleted: true,
                    deleted_at: rec.deleted_at,
                    device_id: rec.device_id.clone(),
                    payload: None,
                },
            );
            continue;
        }
        if let Some(ref item) = rec.payload {
            if is_safe_synced_url(&item.url, false) {
                let mut clean_item = item.clone();
                clean_item.favicon = sanitize_synced_favicon(&item.favicon);
                out.reading_list.insert(
                    id.clone(),
                    SyncRecord {
                        id: rec.id.clone(),
                        updated_at: rec.updated_at,
                        deleted: false,
                        deleted_at: rec.deleted_at,
                        device_id: rec.device_id.clone(),
                        payload: Some(clean_item),
                    },
                );
            }
        }
    }

    out.history = snapshot.history.as_ref().map(|items| {
        items
            .iter()
            .filter(|h| !h.id.is_empty() && is_safe_synced_url(&h.url, false))
            .map(|h| {
                let mut clean = h.clone();
                clean.favicon = sanitize_synced_favicon(&h.favicon);
                clean
            })
            .take(5000)
            .collect()
    });

    out.open_tabs = snapshot.open_tabs.as_ref().map(|tabs| {
        tabs.iter()
            .filter(|t| {
                !t.id.is_empty()
                    && !t.workspace_id.trim().starts_with("private:")
                    && is_safe_synced_url(&t.url, true)
            })
            .take(500)
            .cloned()
            .collect()
    });

    out.vault_envelope_json = snapshot
        .vault_envelope_json
        .as_deref()
        .filter(|raw| is_valid_encrypted_vault_envelope_json(raw))
        .map(str::to_string);

    out
}

pub(super) fn is_valid_encrypted_vault_envelope_json(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 16 * 1024 * 1024 {
        return false;
    }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
        return false;
    };
    let Some(obj) = val.as_object() else {
        return false;
    };
    let has_version = obj
        .get("version")
        .and_then(|v| v.as_u64())
        .is_some_and(|v| v >= 1);
    let has_kdf = obj
        .get("kdf")
        .and_then(|v| v.as_object())
        .is_some_and(|k| k.get("salt").and_then(|s| s.as_str()).is_some());
    let has_verifier = obj
        .get("verifier")
        .and_then(|v| v.as_object())
        .is_some_and(|ver| {
            ver.get("iv").and_then(|s| s.as_str()).is_some()
                && ver.get("ciphertext").and_then(|s| s.as_str()).is_some()
        });
    let Some(entries) = obj.get("entries").and_then(|v| v.as_array()) else {
        return false;
    };
    let entries_ok = entries.iter().all(|entry| {
        let Some(eobj) = entry.as_object() else {
            return false;
        };
        if eobj.contains_key("password")
            || eobj.contains_key("totpSecret")
            || eobj.contains_key("notes")
        {
            return false;
        }
        eobj.get("id").and_then(|v| v.as_str()).is_some()
            && eobj
                .get("encrypted")
                .and_then(|v| v.as_object())
                .is_some_and(|enc| {
                    enc.get("iv").and_then(|s| s.as_str()).is_some()
                        && enc.get("ciphertext").and_then(|s| s.as_str()).is_some()
                })
    });
    has_version && has_kdf && has_verifier && entries_ok
}
