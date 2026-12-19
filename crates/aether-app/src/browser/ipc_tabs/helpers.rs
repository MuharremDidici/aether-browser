//! Pending history state, screenshot payload builders, pin/reorder helpers, and IPC argument parsers.

use super::super::{arg_str, extract_origin_strict};
use crate::webview2_hooks;
use aether_core::models::{now_millis, ScreenshotClip, INTERNAL_PROTOCOL};
use base64::Engine as _;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

thread_local! {
    /// Tabs awaiting a title update after navigation so history records the new page title/favicon.
    pub(super) static PENDING_HISTORY_TABS: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

pub(in crate::browser) fn clear_pending_history_tab(tab_id: &str) {
    PENDING_HISTORY_TABS.with(|cell| {
        cell.borrow_mut().remove(tab_id);
    });
}

/// Parses `(tab_id, mode, clip)` for `tab:capture-screenshot` and `screenshot:capture` across all IPC arg shapes.
pub(crate) fn parse_screenshot_request(
    args: &[Value],
    active_tab_id: Option<&str>,
) -> (String, String, Option<ScreenshotClip>) {
    let default_id = || active_tab_id.unwrap_or_default().to_string();
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        let id = obj
            .get("tabId")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(default_id);
        let mode = obj
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or("visible")
            .to_string();
        let clip = obj
            .get("clip")
            .and_then(|v| serde_json::from_value::<ScreenshotClip>(v.clone()).ok());
        return (id, mode, clip);
    }

    let first_str = args.first().and_then(|v| v.as_str()).unwrap_or("");
    if matches!(first_str, "visible" | "full" | "region") {
        let clip = args
            .get(1)
            .and_then(|v| serde_json::from_value::<ScreenshotClip>(v.clone()).ok());
        return (default_id(), first_str.to_string(), clip);
    }

    let id = if first_str.is_empty() {
        default_id()
    } else {
        first_str.to_string()
    };
    let mode = args
        .get(1)
        .and_then(|v| v.as_str())
        .unwrap_or("visible")
        .to_string();
    let clip = args
        .get(2)
        .and_then(|v| serde_json::from_value::<ScreenshotClip>(v.clone()).ok());
    (id, mode, clip)
}

pub(crate) fn build_cdp_screenshot_payload_from_raw(
    mode: &str,
    file_prefix: &str,
    raw_opt: Option<String>,
    save_to_disk: bool,
) -> Value {
    let Some(raw) = raw_opt else {
        return Value::Null;
    };
    let Ok(parsed) = serde_json::from_str::<Value>(&raw) else {
        return Value::Null;
    };
    let Some(b64) = parsed
        .get("data")
        .and_then(|d| d.as_str())
        .filter(|s| !s.is_empty())
    else {
        return Value::Null;
    };

    let (width, height, saved_path) = if save_to_disk {
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) else {
            return Value::Null;
        };
        if bytes.is_empty() {
            return Value::Null;
        }
        let (w, h) = webview2_hooks::parse_png_dimensions(&bytes).unwrap_or((0, 0));
        let dir = dirs::picture_dir()
            .or_else(dirs::download_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("AetherBrowser");
        let _ = std::fs::create_dir_all(&dir);
        let file_path = dir.join(format!("{file_prefix}-{}.png", now_millis()));
        let saved = match std::fs::write(&file_path, &bytes) {
            Ok(()) => file_path.to_string_lossy().to_string(),
            Err(err) => {
                eprintln!("[aether-screenshot] Failed writing screenshot: {err}");
                String::new()
            }
        };
        (w, h, saved)
    } else {
        // Parse PNG IHDR dimensions from the first 32 base64 chars (24 bytes) without decoding the full image.
        let prefix = b64.get(..32).unwrap_or(b64);
        let dims = base64::engine::general_purpose::STANDARD
            .decode(prefix)
            .ok()
            .and_then(|hdr| webview2_hooks::parse_png_dimensions(&hdr))
            .unwrap_or((0, 0));
        (dims.0, dims.1, String::new())
    };

    json!({
        "ok": true,
        "savedPath": saved_path,
        "path": saved_path,
        "savedToDisk": save_to_disk,
        "dataUrl": format!("data:image/png;base64,{b64}"),
        "mode": mode,
        "width": width,
        "height": height,
    })
}

#[cfg(test)]
pub(crate) fn build_cdp_screenshot_payload(
    mode: &str,
    file_prefix: &str,
    bytes_opt: Option<Vec<u8>>,
    save_to_disk: bool,
) -> Value {
    match bytes_opt {
        Some(bytes) if !bytes.is_empty() => {
            let (width, height) = webview2_hooks::parse_png_dimensions(&bytes).unwrap_or((0, 0));
            let saved_path = if save_to_disk {
                let dir = dirs::picture_dir()
                    .or_else(dirs::download_dir)
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join("AetherBrowser");
                let _ = std::fs::create_dir_all(&dir);
                let file_path = dir.join(format!("{file_prefix}-{}.png", now_millis()));
                let _ = std::fs::write(&file_path, &bytes);
                file_path.to_string_lossy().to_string()
            } else {
                String::new()
            };
            let data_url = format!(
                "data:image/png;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(&bytes)
            );
            json!({
                "ok": true,
                "savedPath": saved_path,
                "path": saved_path,
                "savedToDisk": save_to_disk,
                "dataUrl": data_url,
                "mode": mode,
                "width": width,
                "height": height,
            })
        }
        _ => Value::Null,
    }
}

pub fn toggle_pin_and_reposition(
    tabs: &mut Vec<aether_core::models::Tab>,
    tab_id: &str,
) -> Option<aether_core::models::Tab> {
    let idx = tabs.iter().position(|t| t.id == tab_id)?;
    let mut tab = tabs.remove(idx);
    tab.is_pinned = !tab.is_pinned;
    let ws = tab.workspace_id.clone();

    let mut last_ws_pinned = None;
    let mut first_ws_unpinned = None;
    for (i, t) in tabs.iter().enumerate() {
        if t.workspace_id == ws {
            if t.is_pinned {
                last_ws_pinned = Some(i);
            } else if first_ws_unpinned.is_none() {
                first_ws_unpinned = Some(i);
            }
        }
    }
    let insert_idx = last_ws_pinned
        .map(|i| i + 1)
        .or(first_ws_unpinned)
        .unwrap_or(tabs.len());
    tabs.insert(insert_idx, tab.clone());
    Some(tab)
}

pub fn reorder_tab_in_list(
    tabs: &mut Vec<aether_core::models::Tab>,
    from_id: &str,
    to_id_or_idx: Result<&str, usize>,
    place_after: bool,
) -> bool {
    let Some(from_idx) = tabs.iter().position(|t| t.id == from_id) else {
        return false;
    };
    let from_pinned = tabs[from_idx].is_pinned;
    let from_ws = tabs[from_idx].workspace_id.clone();
    match to_id_or_idx {
        Ok(to_id) => {
            if to_id == from_id {
                return false;
            }
            let Some(raw_to_idx) = tabs.iter().position(|t| t.id == to_id) else {
                return false;
            };
            if tabs[raw_to_idx].is_pinned != from_pinned || tabs[raw_to_idx].workspace_id != from_ws
            {
                return false;
            }
            let item = tabs.remove(from_idx);
            let adj_to_idx = if from_idx < raw_to_idx {
                raw_to_idx - 1
            } else {
                raw_to_idx
            };
            let insert_at = if place_after {
                adj_to_idx + 1
            } else {
                adj_to_idx
            };
            tabs.insert(insert_at.min(tabs.len()), item);
            true
        }
        Err(idx) => {
            let item = tabs.remove(from_idx);
            let matching_positions: Vec<usize> = tabs
                .iter()
                .enumerate()
                .filter(|(_, t)| t.workspace_id == from_ws && t.is_pinned == from_pinned)
                .map(|(i, _)| i)
                .collect();
            let Some(&first_sib) = matching_positions.first() else {
                tabs.insert(from_idx, item);
                return false;
            };
            let last_sib = matching_positions.last().copied().unwrap_or(first_sib);
            let clamped = idx.clamp(first_sib, last_sib + 1).min(tabs.len());
            if clamped == from_idx {
                tabs.insert(from_idx, item);
                return false;
            }
            tabs.insert(clamped, item);
            true
        }
    }
}

pub(crate) fn build_view_source_url(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.is_empty()
        || lower.starts_with(INTERNAL_PROTOCOL)
        || lower.starts_with("view-source:")
    {
        return None;
    }
    let candidate = format!("view-source:{trimmed}");
    aether_shield::is_valid_view_source_url(&candidate).then_some(candidate)
}

pub(super) fn parse_tab_ids_arg(args: &[Value]) -> Vec<String> {
    let arr_opt = args.first().and_then(|v| {
        v.as_array()
            .or_else(|| v.get("tabIds").and_then(|ids| ids.as_array()))
    });
    match arr_opt {
        Some(arr) => arr
            .iter()
            .filter_map(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect(),
        None => Vec::new(),
    }
}

pub(super) fn normalize_zoom_origin(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Missing origin".into());
    }
    Ok(extract_origin_strict(trimmed).unwrap_or_else(|| trimmed.to_ascii_lowercase()))
}

pub(super) fn parse_zoom_set_args(args: &[Value]) -> Result<(String, f64), String> {
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        let origin = obj
            .get("origin")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let factor = obj.get("factor").and_then(|v| v.as_f64()).unwrap_or(1.0);
        return Ok((origin, factor.clamp(0.25, 3.0)));
    }
    let origin = arg_str(args, 0);
    let factor = args.get(1).and_then(|v| v.as_f64()).unwrap_or(1.0);
    Ok((origin, factor.clamp(0.25, 3.0)))
}

pub(super) fn parse_zoom_get_args(args: &[Value]) -> String {
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        return obj
            .get("origin")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
    }
    arg_str(args, 0)
}

pub(crate) fn parse_toggle_devtools_tab_id(args: &[Value], active_tab_id: Option<&str>) -> String {
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        if let Some(id) = obj
            .get("tabId")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return id.to_string();
        }
    }
    let positional = arg_str(args, 0);
    let trimmed = positional.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    active_tab_id.unwrap_or_default().to_string()
}

pub(crate) fn select_next_active_tab_after_batch_close(
    surviving: &[aether_core::models::Tab],
    active_ws: &str,
    prev_active_idx: Option<usize>,
) -> Option<String> {
    let ws_tabs: Vec<(usize, &aether_core::models::Tab)> = surviving
        .iter()
        .enumerate()
        .filter(|(_, t)| t.workspace_id == active_ws)
        .collect();
    if ws_tabs.is_empty() {
        return None;
    }
    let target_pos = prev_active_idx.unwrap_or(0);
    // Prefer an awake tab closest to the closed active tab so closing a batch never wakes hibernated neighbors.
    if let Some((_, best_awake)) = ws_tabs
        .iter()
        .filter(|(_, t)| !t.is_suspended && !t.is_hibernated)
        .min_by_key(|(idx, _)| idx.abs_diff(target_pos))
    {
        return Some(best_awake.id.clone());
    }
    ws_tabs
        .iter()
        .min_by_key(|(idx, _)| idx.abs_diff(target_pos))
        .map(|(_, t)| t.id.clone())
}

pub(crate) fn extract_error_page_retry_url(error_url: &str) -> Option<String> {
    let query = error_url
        .strip_prefix("aether://error")?
        .split('?')
        .nth(1)?;
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        if k == "url" {
            let trimmed = v.trim();
            if !trimmed.is_empty() && !trimmed.starts_with("aether://error") {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}
