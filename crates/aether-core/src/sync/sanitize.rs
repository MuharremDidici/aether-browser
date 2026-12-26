//! URL, favicon, settings, snapshot, and encrypted vault-envelope sanitization.

use super::delta_v2::{SyncedExtensionManifest, SyncedNote, SyncedTask};
use super::types::{SyncRecord, SyncSnapshot};
use super::SYNCED_SETTINGS_KEYS;

const MAX_SYNCED_LIST_ITEMS: usize = 64;
const MAX_SYNCED_MOD_TOKENS: usize = 128;
const MAX_SYNCED_CSS_VALUE_LEN: usize = 256;
const MAX_SYNCED_NOTE_LEN: usize = 256 * 1024;
const MAX_SYNCED_TITLE_LEN: usize = 1024;

/// Returns `true` when `raw` names a private partition or the built-in/private workspace ID (case-insensitive).
pub fn is_private_partition_or_workspace(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    lower == "ws-private" || lower.starts_with("private:")
}

pub(crate) fn collect_private_workspace_ids(
    snapshot: &SyncSnapshot,
) -> std::collections::HashSet<String> {
    let mut ids = std::collections::HashSet::new();
    ids.insert("ws-private".to_string());
    for (id, rec) in &snapshot.workspaces {
        if is_private_partition_or_workspace(id) {
            ids.insert(id.trim().to_ascii_lowercase());
        }
        if let Some(ref ws) = rec.payload {
            if is_private_partition_or_workspace(&ws.id)
                || is_private_partition_or_workspace(&ws.partition)
            {
                ids.insert(ws.id.trim().to_ascii_lowercase());
                ids.insert(id.trim().to_ascii_lowercase());
            }
        }
    }
    ids
}

fn is_excluded_workspace_id(ws_id: &str, private_ids: &std::collections::HashSet<String>) -> bool {
    let lower = ws_id.trim().to_ascii_lowercase();
    is_private_partition_or_workspace(&lower) || private_ids.contains(&lower)
}

/// Validates AI endpoint URLs if ever supplied: allows empty string, `https://` with non-empty
/// host and no credentials, or `http://` strictly for loopback hosts.
pub fn is_safe_ai_endpoint_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str().filter(|h| !h.is_empty()) else {
        return false;
    };
    match parsed.scheme().to_ascii_lowercase().as_str() {
        "https" => true,
        "http" => {
            let clean = host.trim_matches(['[', ']']).to_ascii_lowercase();
            clean == "localhost"
                || clean
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        }
        _ => false,
    }
}

/// Validates a synced task URL (allows `http://` and `https://` only).
pub fn sanitize_sync_task_url(raw: Option<String>) -> Option<String> {
    let trimmed = raw?;
    let t = trimmed.trim();
    if t.is_empty() || !is_safe_synced_url(t, false) {
        None
    } else {
        Some(t.to_string())
    }
}

/// Validates a synced extension `update_url` (`https://` only, no credentials/controls).
pub fn sanitize_sync_extension_update_url(raw: Option<String>) -> Option<String> {
    let trimmed = raw?;
    let t = trimmed.trim();
    if t.is_empty() || t.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let parsed = url::Url::parse(t).ok()?;
    if parsed.scheme().eq_ignore_ascii_case("https")
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.host_str().is_some_and(|h| !h.is_empty())
    {
        Some(t.to_string())
    } else {
        None
    }
}

/// Strips unsafe control characters (preserving `\n`, `\r`, `\t`) and clamps length for synced notes.
pub fn sanitize_sync_note_text(raw: &str, max_len: usize) -> String {
    raw.chars()
        .filter(|c| !c.is_control() || matches!(*c, '\n' | '\r' | '\t'))
        .take(max_len)
        .collect()
}

/// Sanitizes non-bookmark Sync v2 fields (`tasks.url`, `extensions.update_url`, `notes`,
/// and `private:` / built-in private workspace references) on both export and import.
pub fn sanitize_delta_v2_fields(
    notes: &mut Vec<SyncedNote>,
    tasks: &mut Vec<SyncedTask>,
    extensions: &mut Vec<SyncedExtensionManifest>,
) {
    let private_ws_ids = std::collections::HashSet::new();
    sanitize_delta_v2_fields_with_private_workspaces(notes, tasks, extensions, &private_ws_ids);
}

/// Sanitizes non-bookmark Sync v2 fields, also excluding notes/tasks scoped to custom private
/// workspace IDs collected from an accompanying snapshot/checkpoint `workspaces` map.
pub fn sanitize_delta_v2_fields_with_private_workspaces(
    notes: &mut Vec<SyncedNote>,
    tasks: &mut Vec<SyncedTask>,
    extensions: &mut Vec<SyncedExtensionManifest>,
    private_workspace_ids: &std::collections::HashSet<String>,
) {
    notes.retain(|n| {
        !n.id.trim().is_empty()
            && n.workspace_id
                .as_deref()
                .is_none_or(|ws| !is_excluded_workspace_id(ws, private_workspace_ids))
    });
    for note in notes.iter_mut() {
        note.title = sanitize_sync_note_text(&note.title, MAX_SYNCED_TITLE_LEN);
        note.body_markdown = sanitize_sync_note_text(&note.body_markdown, MAX_SYNCED_NOTE_LEN);
    }

    tasks.retain(|t| {
        !t.id.trim().is_empty()
            && t.workspace_id
                .as_deref()
                .is_none_or(|ws| !is_excluded_workspace_id(ws, private_workspace_ids))
    });
    for task in tasks.iter_mut() {
        task.title = sanitize_sync_note_text(&task.title, MAX_SYNCED_TITLE_LEN);
        task.url = sanitize_sync_task_url(task.url.take());
    }

    extensions.retain(|e| !e.id.trim().is_empty());
    for ext in extensions.iter_mut() {
        ext.update_url = sanitize_sync_extension_update_url(ext.update_url.take());
    }
}

fn is_safe_css_token_key(key: &str) -> bool {
    let trimmed = key.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 64
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_safe_css_token_value(val: &str) -> bool {
    let trimmed = val.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_SYNCED_CSS_VALUE_LEN
        || trimmed.chars().any(char::is_control)
    {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    !(lower.contains(';')
        || lower.contains('{')
        || lower.contains('}')
        || lower.contains('<')
        || lower.contains('>')
        || lower.contains('\\')
        || lower.contains("/*")
        || lower.contains("*/")
        || lower.contains("url(")
        || lower.contains("image-set(")
        || lower.contains("cross-fade(")
        || lower.contains("paint(")
        || lower.contains("expression(")
        || lower.contains("@import")
        || lower.contains("javascript:")
        || lower.contains("data:"))
}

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

pub fn sanitize_synced_favicon(raw: &Option<String>) -> Option<String> {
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
        "homepageUrl" => {
            let s = val.as_str()?.trim();
            if s.is_empty() || is_safe_synced_url(s, true) {
                Some(serde_json::json!(s))
            } else {
                None
            }
        }
        "customSearchEngines" => {
            let arr = val.as_array()?;
            let clean: Vec<serde_json::Value> = arr
                .iter()
                .filter_map(|item| {
                    let obj = item.as_object()?;
                    let search_url = obj.get("searchUrl")?.as_str()?.trim();
                    let probe = search_url.replace("{searchTerms}", "q").replace("%s", "q");
                    if !is_safe_synced_url(&probe, false) {
                        return None;
                    }
                    let id = obj.get("id")?.as_str()?.trim();
                    let name = obj.get("name")?.as_str()?.trim();
                    let kw = obj.get("keyword")?.as_str()?.trim();
                    if id.is_empty() || name.is_empty() || kw.is_empty() {
                        return None;
                    }
                    Some(item.clone())
                })
                .take(MAX_SYNCED_LIST_ITEMS)
                .collect();
            Some(serde_json::Value::Array(clean))
        }
        "sidebarApps" => {
            let arr = val.as_array()?;
            let clean: Vec<serde_json::Value> = arr
                .iter()
                .filter_map(|item| {
                    let obj = item.as_object()?;
                    let url = obj.get("url")?.as_str()?.trim();
                    if !is_safe_synced_url(url, false) {
                        return None;
                    }
                    Some(item.clone())
                })
                .take(MAX_SYNCED_LIST_ITEMS)
                .collect();
            Some(serde_json::Value::Array(clean))
        }
        "aetherMods" => {
            let arr = val.as_array()?;
            let clean: Vec<serde_json::Value> = arr
                .iter()
                .filter_map(|item| {
                    let mut obj = item.as_object()?.clone();
                    if let Some(tokens_val) = obj.get_mut("tokens") {
                        let t_obj = tokens_val.as_object()?;
                        let mut clean_tokens = serde_json::Map::new();
                        for (tk, tv) in t_obj.iter().take(MAX_SYNCED_MOD_TOKENS) {
                            if let Some(tv_str) = tv.as_str() {
                                if is_safe_css_token_key(tk) && is_safe_css_token_value(tv_str) {
                                    clean_tokens.insert(
                                        tk.trim().to_string(),
                                        serde_json::json!(tv_str.trim()),
                                    );
                                }
                            }
                        }
                        *tokens_val = serde_json::Value::Object(clean_tokens);
                    }
                    Some(serde_json::Value::Object(obj))
                })
                .take(MAX_SYNCED_LIST_ITEMS)
                .collect();
            Some(serde_json::Value::Array(clean))
        }
        "shield" => {
            let mut obj = val.as_object()?.clone();
            // Do not allow a synced peer to silently disable Shield protections, hijack DoH,
            // or inject whitelist / per-site downgrade overrides.
            for protected_flag in [
                "enabled",
                "safeBrowsing",
                "smartscreenEnabled",
                "dohEnabled",
                "httpsOnly",
                "blockMalware",
                "antiFingerprint",
                "blockAds",
                "blockTrackers",
                "blockCryptominers",
                "blockPopups",
                "blockThirdPartyCookies",
                "stripTrackingParams",
                "strictOriginIsolation",
                "strictTrackingPrevention",
            ] {
                if obj.get(protected_flag).and_then(|v| v.as_bool()) == Some(false) {
                    obj.insert(protected_flag.to_string(), serde_json::json!(true));
                }
            }
            obj.remove("customWhitelist");
            obj.remove("siteOverrides");
            obj.remove("forgetfulDomains");
            if let Some(provider) = obj.get("dohProvider").and_then(|v| v.as_str()) {
                let norm = provider.trim().to_ascii_lowercase();
                if !matches!(
                    norm.as_str(),
                    "cloudflare"
                        | "quad9"
                        | "google"
                        | "mullvad"
                        | "adguard"
                        | "nextdns"
                        | "custom"
                ) {
                    obj.remove("dohProvider");
                }
            }
            if let Some(doh_url) = obj.get("dohCustomUrl").and_then(|v| v.as_str()) {
                let trimmed = doh_url.trim();
                if !trimmed.is_empty()
                    && sanitize_sync_extension_update_url(Some(trimmed.to_string())).is_none()
                {
                    obj.insert("dohCustomUrl".to_string(), serde_json::json!(""));
                }
            }
            if let Some(urls) = obj.get("customFilterUrls").and_then(|v| v.as_array()) {
                let safe_urls: Vec<serde_json::Value> = urls
                    .iter()
                    .filter_map(|u| {
                        let s = u.as_str()?;
                        sanitize_sync_extension_update_url(Some(s.to_string()))
                            .map(|clean| serde_json::json!(clean))
                    })
                    .take(MAX_SYNCED_LIST_ITEMS)
                    .collect();
                obj.insert(
                    "customFilterUrls".to_string(),
                    serde_json::Value::Array(safe_urls),
                );
            }
            Some(serde_json::Value::Object(obj))
        }
        "vaultAutoLockMinutes" => {
            let n = val.as_u64()?;
            if n == 0 {
                None
            } else {
                Some(serde_json::json!(n.clamp(1, 240)))
            }
        }
        "autoCheckUpdates" => {
            if val.as_bool()? {
                Some(serde_json::json!(true))
            } else {
                None
            }
        }
        "extensionsEnabled" => {
            // Local security policy: never allow a peer to silently enable extensions.
            if val.as_bool()? {
                None
            } else {
                Some(serde_json::json!(false))
            }
        }
        "tunnel" => {
            let mut obj = val.as_object()?.clone();
            // Never sync local proxy credentials / DPAPI blobs or security-downgrading tunnel policy.
            obj.insert("customProxyUrl".to_string(), serde_json::json!(""));
            for local_only in [
                "mode",
                "torEphemeralPrivate",
                "blockLanInTor",
                "torExitCountry",
                "torBridges",
                "dpiSplitSni",
            ] {
                obj.remove(local_only);
            }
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

pub fn sanitize_snapshot_on_import(snapshot: &SyncSnapshot) -> SyncSnapshot {
    sanitize_snapshot_inner(snapshot)
}

fn sanitize_snapshot_inner(snapshot: &SyncSnapshot) -> SyncSnapshot {
    let private_ws_ids = collect_private_workspace_ids(snapshot);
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
        if is_excluded_workspace_id(id, &private_ws_ids) {
            continue;
        }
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
            if !is_excluded_workspace_id(&ws.id, &private_ws_ids)
                && !is_private_partition_or_workspace(&ws.partition)
            {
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
            .filter(|h| {
                !h.id.is_empty()
                    && !h
                        .workspace_id
                        .as_deref()
                        .is_some_and(|ws| is_excluded_workspace_id(ws, &private_ws_ids))
                    && is_safe_synced_url(&h.url, false)
            })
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
                    && !is_excluded_workspace_id(&t.workspace_id, &private_ws_ids)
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

const VALID_VAULT_VERSIONS: &[u64] = &[2, 4];
const MIN_VAULT_SALT_BYTES: usize = 16;
const VAULT_GCM_NONCE_BYTES: usize = 12;
const MIN_VAULT_CIPHERTEXT_BYTES: usize = 16;

fn is_valid_b64_bytes(raw: &str, min_len: usize, exact_len: Option<usize>) -> bool {
    use base64::engine::general_purpose::STANDARD as B64;
    use base64::Engine as _;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let Ok(decoded) = B64.decode(trimmed) else {
        return false;
    };
    if let Some(exact) = exact_len {
        decoded.len() == exact
    } else {
        decoded.len() >= min_len
    }
}

fn is_valid_encrypted_blob(val: &serde_json::Value) -> bool {
    val.as_object().is_some_and(|enc| {
        enc.get("iv").and_then(|s| s.as_str()).is_some_and(|s| {
            is_valid_b64_bytes(s, VAULT_GCM_NONCE_BYTES, Some(VAULT_GCM_NONCE_BYTES))
        }) && enc
            .get("ciphertext")
            .and_then(|s| s.as_str())
            .is_some_and(|s| is_valid_b64_bytes(s, MIN_VAULT_CIPHERTEXT_BYTES, None))
    })
}

fn is_valid_encrypted_collection(
    obj: &serde_json::Map<String, serde_json::Value>,
    field: &str,
    required: bool,
    forbidden_keys: &[&str],
) -> bool {
    let Some(val) = obj.get(field) else {
        return !required;
    };
    let Some(items) = val.as_array() else {
        return false;
    };
    items.iter().all(|item| {
        let Some(eobj) = item.as_object() else {
            return false;
        };
        if forbidden_keys.iter().any(|k| eobj.contains_key(*k)) {
            return false;
        }
        eobj.get("id")
            .and_then(|v| v.as_str())
            .is_some_and(|id| !id.trim().is_empty())
            && eobj.get("encrypted").is_some_and(is_valid_encrypted_blob)
    })
}

fn parse_vault_version_and_kdf(
    obj: &serde_json::Map<String, serde_json::Value>,
) -> Option<(u64, u64, u64, u64, u128)> {
    let version = obj.get("version").and_then(|v| v.as_u64())?;
    let kdf = obj.get("kdf")?.as_object()?;
    let log_n = kdf.get("logN").and_then(|v| v.as_u64())?;
    let r = kdf.get("r").and_then(|v| v.as_u64())?;
    let p = kdf.get("p").and_then(|v| v.as_u64())?;
    if !(12..=18).contains(&log_n) || !(1..=8).contains(&r) || !(1..=4).contains(&p) {
        return None;
    }
    let mem_bytes = 128u128
        .saturating_mul(r as u128)
        .saturating_mul(1u128 << log_n)
        .saturating_mul(p as u128);
    if mem_bytes > 256 * 1024 * 1024 {
        return None;
    }
    Some((version, log_n, r, p, mem_bytes))
}

/// Returns `true` when `incoming` would downgrade the vault schema version or scrypt KDF cost
/// relative to a valid local `existing` vault envelope.
pub(super) fn is_vault_envelope_downgrade(existing_raw: &str, incoming_raw: &str) -> bool {
    let Ok(existing_val) = serde_json::from_str::<serde_json::Value>(existing_raw.trim()) else {
        return false;
    };
    let Some(existing_obj) = existing_val.as_object() else {
        return false;
    };
    let Some((ex_ver, ex_ln, ex_r, ex_p, ex_mem)) = parse_vault_version_and_kdf(existing_obj)
    else {
        return false;
    };
    let Ok(incoming_val) = serde_json::from_str::<serde_json::Value>(incoming_raw.trim()) else {
        return true;
    };
    let Some(incoming_obj) = incoming_val.as_object() else {
        return true;
    };
    let Some((in_ver, in_ln, in_r, in_p, in_mem)) = parse_vault_version_and_kdf(incoming_obj)
    else {
        return true;
    };
    in_ver < ex_ver || in_ln < ex_ln || in_r < ex_r || in_p < ex_p || in_mem < ex_mem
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
    let version_ok = obj
        .get("version")
        .and_then(|v| v.as_u64())
        .is_some_and(|v| VALID_VAULT_VERSIONS.contains(&v));
    let kdf_ok = obj.get("kdf").and_then(|v| v.as_object()).is_some_and(|k| {
        let alg_ok = k
            .get("algorithm")
            .and_then(|v| v.as_str())
            .is_none_or(|a| a == "scrypt");
        let salt_ok = k
            .get("salt")
            .and_then(|s| s.as_str())
            .is_some_and(|s| is_valid_b64_bytes(s, MIN_VAULT_SALT_BYTES, None));
        let key_len_ok = k.get("keyLen").and_then(|v| v.as_u64()) == Some(32);
        alg_ok && salt_ok && key_len_ok && parse_vault_version_and_kdf(obj).is_some()
    });
    let verifier_ok = obj.get("verifier").is_some_and(is_valid_encrypted_blob);
    let entries_ok =
        is_valid_encrypted_collection(obj, "entries", true, &["password", "totpSecret", "notes"]);
    let cards_ok = is_valid_encrypted_collection(
        obj,
        "cards",
        false,
        &["cardNumber", "cvc", "cardholderName", "pan"],
    );
    let addresses_ok = is_valid_encrypted_collection(
        obj,
        "addresses",
        false,
        &["fullName", "email", "phone", "line1", "line2", "postalCode"],
    );
    let passkeys_ok = is_valid_encrypted_collection(
        obj,
        "passkeys",
        false,
        &[
            "privateKey",
            "privateKeyB64",
            "privateKeyPkcs8",
            "seed",
            "secret",
        ],
    );
    let ssh_keys_ok = is_valid_encrypted_collection(
        obj,
        "sshKeys",
        false,
        &[
            "privateKey",
            "privateKeyPem",
            "privateKeyOpenssh",
            "seed",
            "secret",
        ],
    );
    let api_secrets_ok = is_valid_encrypted_collection(
        obj,
        "apiSecrets",
        false,
        &["value", "secretValue", "token", "notes"],
    );
    version_ok
        && kdf_ok
        && verifier_ok
        && entries_ok
        && cards_ok
        && addresses_ok
        && passkeys_ok
        && ssh_keys_ok
        && api_secrets_ok
}
