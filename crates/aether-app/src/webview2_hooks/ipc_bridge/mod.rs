#[cfg(target_os = "windows")]
mod bridge;
#[cfg(target_os = "windows")]
mod clipboard;
#[cfg(target_os = "windows")]
mod scripts;
#[cfg(not(target_os = "windows"))]
mod stub;
#[cfg(all(test, target_os = "windows"))]
mod tests;
#[cfg(target_os = "windows")]
mod zapper;

use super::AsWebViewRef;
use serde_json::{json, Value};

/// Unified selection bridge bounds (UTF-8 bytes accommodate multi-byte TR/AR/FA/HE/CJK scripts
/// up to `MAX_SELECTION_CHARS` Unicode scalar values without silent drops).
pub(crate) const MAX_SELECTION_CHARS: usize = 5000;
pub(crate) const MAX_SELECTION_BYTES: usize = 32_768;

/// Validated action parsed from an authenticated `__aetherSelection` WebMessage payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SelectionBridgeAction {
    Simple {
        action: String,
        text: String,
    },
    Translate {
        request_id: String,
        text: String,
        source_lang: String,
        target_lang: Option<String>,
        truncated: bool,
    },
    TranslatePage,
    SetTargetLang {
        target_lang: String,
    },
}

/// Validates a selection translation request ID (`1..=64` ASCII `[A-Za-z0-9_-]`).
pub(crate) fn validate_selection_request_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return None;
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    Some(trimmed.to_string())
}

/// Validates and parses an authenticated `__aetherSelection` payload, enforcing unified
/// char & UTF-8 byte caps, allowlisted actions, bounded `requestId`, and BCP-47 language codes.
pub(crate) fn parse_selection_bridge_message(val: &Value) -> Option<SelectionBridgeAction> {
    let action = val.get("__aetherSelection").and_then(Value::as_str)?;
    match action {
        "copy" | "search" | "open" => {
            let raw = val.get("text").and_then(Value::as_str)?.trim();
            if raw.is_empty() || raw.len() > MAX_SELECTION_BYTES {
                return None;
            }
            if raw.chars().count() > MAX_SELECTION_CHARS {
                return None;
            }
            Some(SelectionBridgeAction::Simple {
                action: action.to_string(),
                text: raw.to_string(),
            })
        }
        "translate" => {
            let raw = val.get("text").and_then(Value::as_str)?.trim();
            if raw.is_empty() || raw.len() > MAX_SELECTION_BYTES {
                return None;
            }
            let char_count = raw.chars().count();
            let (text, truncated) = if char_count > MAX_SELECTION_CHARS {
                (
                    raw.chars().take(MAX_SELECTION_CHARS).collect::<String>(),
                    true,
                )
            } else {
                (raw.to_string(), false)
            };
            let request_id = val
                .get("requestId")
                .and_then(Value::as_str)
                .and_then(validate_selection_request_id)
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            let source_lang = match val.get("sourceLang").and_then(Value::as_str) {
                Some(raw_sl) if !raw_sl.trim().is_empty() => {
                    crate::translator::normalize_lang_code(raw_sl, true).ok()?
                }
                _ => "auto".to_string(),
            };
            let target_lang = match val.get("targetLang").and_then(Value::as_str) {
                Some(raw_tl) if !raw_tl.trim().is_empty() => {
                    Some(crate::translator::normalize_lang_code(raw_tl, false).ok()?)
                }
                _ => None,
            };
            Some(SelectionBridgeAction::Translate {
                request_id,
                text,
                source_lang,
                target_lang,
                truncated,
            })
        }
        "translate-page" => Some(SelectionBridgeAction::TranslatePage),
        "set-target-lang" => {
            let raw_tl = val.get("targetLang").and_then(Value::as_str)?;
            let target_lang = crate::translator::normalize_lang_code(raw_tl, false).ok()?;
            Some(SelectionBridgeAction::SetTargetLang { target_lang })
        }
        _ => None,
    }
}

/// Validates that a WebMessage's authoritative `args.Source()` URL is an `http://` or `https://`
/// document whose canonical origin exactly matches the payload's claimed `origin`, returning the
/// authoritative canonical origin (never blindly trusting JSON `origin`).
pub(crate) fn verify_webmessage_origin(source_url: &str, claimed_origin: &str) -> Option<String> {
    let source_parsed = url::Url::parse(source_url.trim()).ok()?;
    if !matches!(source_parsed.scheme(), "http" | "https")
        || source_parsed.host_str().is_none_or(str::is_empty)
    {
        return None;
    }
    let source_origin = source_parsed.origin().ascii_serialization();
    if source_origin.is_empty() || source_origin == "null" {
        return None;
    }
    let claimed_parsed = url::Url::parse(claimed_origin.trim()).ok()?;
    if !matches!(claimed_parsed.scheme(), "http" | "https")
        || claimed_parsed.host_str().is_none_or(str::is_empty)
    {
        return None;
    }
    let claimed_canon = claimed_parsed.origin().ascii_serialization();
    if source_origin != claimed_canon {
        return None;
    }
    Some(source_origin)
}

/// Constant-time comparison for the per-tab CSPRNG WebMessage authentication token.
pub(crate) fn verify_webmessage_token(actual: &str, expected: &str) -> bool {
    !expected.is_empty()
        && aether_core::sync::constant_time_eq(actual.as_bytes(), expected.as_bytes())
}

/// Field bounding rectangle (CSS pixels) anchoring the Chrome-layer inline autofill popover.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct InlineAutofillAnchorRect {
    pub x: f64,
    pub top: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

const MAX_ANCHOR_POS_ABS: f64 = 50_000.0;
const MIN_ANCHOR_POS: f64 = -10_000.0;

fn parse_inline_autofill_rect(raw: Option<&Value>) -> Option<InlineAutofillAnchorRect> {
    let obj = raw?.as_object()?;
    let finite_pos = |key: &str| {
        obj.get(key)
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && (MIN_ANCHOR_POS..=MAX_ANCHOR_POS_ABS).contains(v))
    };
    let finite_size = |key: &str| {
        obj.get(key)
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && (0.0..=MAX_ANCHOR_POS_ABS).contains(v))
    };
    let x = finite_pos("x")?;
    let y = finite_pos("y")?;
    let width = finite_size("width")?;
    let height = finite_size("height")?;
    let top = match obj.get("top") {
        Some(_) => finite_pos("top")?,
        None => (y - height).max(0.0),
    };
    Some(InlineAutofillAnchorRect {
        x,
        top,
        y,
        width,
        height,
    })
}

/// Structured inline autofill trigger request posted by the closed Shadow-DOM autofill pill.
#[derive(Debug, Clone, PartialEq)]
pub struct InlineAutofillRequest {
    pub origin: String,
    pub kind: String,
    pub rect: Option<InlineAutofillAnchorRect>,
}

/// Validates and parses an `inline_autofill_request` WebMessage payload.
pub fn parse_inline_autofill_request(val: &Value) -> Option<InlineAutofillRequest> {
    if val.get("type").and_then(|v| v.as_str()) != Some("inline_autofill_request") {
        return None;
    }
    let origin = val
        .get("origin")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"))?
        .to_string();
    let kind = val.get("kind").and_then(|v| v.as_str())?;
    if !matches!(kind, "password" | "card" | "address") {
        return None;
    }
    let rect = parse_inline_autofill_rect(val.get("rect"));
    Some(InlineAutofillRequest {
        origin,
        kind: kind.to_string(),
        rect,
    })
}

/// Formats a zero-parse WebView2 response envelope `{"t":"res","id":id,"ok":ok,"p":payload}`.
pub fn format_ipc_response_json(id: &str, ok: bool, payload: &Value) -> String {
    json!({
        "t": "res",
        "id": id,
        "ok": ok,
        "p": payload,
    })
    .to_string()
}

/// Formats a zero-parse WebView2 push event envelope `{"t":"ev","ch":channel,"p":payload}`.
pub fn format_ipc_event_json(channel: &str, payload: &Value) -> String {
    json!({
        "t": "ev",
        "ch": channel,
        "p": payload,
    })
    .to_string()
}

/// Posts a structured event envelope (`{"t":"ev","ch":channel,"p":payload}`) via
/// `ICoreWebView2::PostWebMessageAsJson`. Returns `false` on non-Windows or error.
pub fn post_chrome_event<W: AsWebViewRef + ?Sized>(
    webview: &W,
    channel: &str,
    payload: &Value,
) -> bool {
    let json_str = format_ipc_event_json(channel, payload);
    post_chrome_json(webview, &json_str)
}

#[cfg(target_os = "windows")]
pub(super) use bridge::attach_page_webmessage_bridge;
#[cfg(target_os = "windows")]
pub use bridge::{cleanup_tab_bridge_token, post_chrome_json};
#[cfg(target_os = "windows")]
pub use clipboard::{clear_clipboard_if_matches, paste_text_in_tab, write_text_to_clipboard};
#[cfg(target_os = "windows")]
pub use scripts::{
    fill_credentials_in_tab, fill_credentials_in_tab_for_origin, fill_generated_password_in_tab,
    fill_generated_password_in_tab_for_origin, send_selection_translation_result,
    send_selection_translation_start, update_selection_toolbar_locale,
    update_selection_toolbar_theme,
};
#[cfg(target_os = "windows")]
pub(in crate::webview2_hooks) use scripts::build_webrtc_guard_js;
#[cfg(not(target_os = "windows"))]
pub use stub::{
    cleanup_tab_bridge_token, clear_clipboard_if_matches, fill_credentials_in_tab,
    fill_credentials_in_tab_for_origin, fill_generated_password_in_tab,
    fill_generated_password_in_tab_for_origin, paste_text_in_tab, post_chrome_json,
    send_selection_translation_result, send_selection_translation_start, start_element_zapper,
    stop_element_zapper, update_selection_toolbar_locale, update_selection_toolbar_theme,
    write_text_to_clipboard,
};
#[cfg(target_os = "windows")]
pub use zapper::{start_element_zapper, stop_element_zapper};
