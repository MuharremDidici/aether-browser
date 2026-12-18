use super::{
    arg_str, merge_json_object_patch, BrowserEngine, IpcMessage, IpcReply, WebViewVisualState,
};
use crate::events::UserEvent;
use crate::installer;
use crate::limiter;
use crate::updater;
use crate::webview2_hooks;
use aether_core::importer::{self, ImportedBrowserData};
use aether_core::models::{
    now_millis, BrowserSettings, ClosedTabEntry, DownloadItem, EcoMode, EcoPolicy, HistoryEntry,
    ImportOptions, ImportResult, ProcessMetric, ResourceLimiterConfig, SavedTab, SessionData,
    SiteBoostConfig, SplitViewState, Tab, TabGroup, VaultEntry, Workspace, APP_VERSION,
    INTERNAL_PROTOCOL,
};
use aether_core::omnibox::{build_omnibox_suggestions_with_workspace, OmniboxWorkspaceContext};
use aether_core::telemetry::ProcessRole;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Instant;
use tao::window::Window;
use uuid::Uuid;

/// Triggers CDP `HeapProfiler.collectGarbage` on a live WebView2 tab (best-effort).
#[cfg(target_os = "windows")]
fn collect_garbage_cdp<W: webview2_hooks::AsWebViewRef + ?Sized>(webview: &W) {
    use windows::core::w;

    unsafe {
        if let Some(core) = webview.wv_core() {
            let _ =
                core.CallDevToolsProtocolMethod(w!("HeapProfiler.collectGarbage"), w!("{}"), None);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn collect_garbage_cdp<W: webview2_hooks::AsWebViewRef + ?Sized>(_webview: &W) {}

/// Selects ONLY background/suspended tab renderer PIDs for safe memory trimming,
/// strictly excluding the host process (`host_pid`), Chrome UI processes, GPU/Browser/
/// Utility/Plugin processes, and any renderer serving an active or visible split-view tab.
pub(crate) fn select_safe_trim_pids(
    roles: &HashMap<u32, ProcessRole>,
    tab_map: &HashMap<u32, (String, String)>,
    metrics_processes: &[ProcessMetric],
    visible_tab_ids: &[String],
    active_tab_id: Option<&str>,
    chrome_process_pids: &[(u32, String)],
    host_pid: u32,
) -> Vec<u32> {
    let is_visible_tab = |tid: &str| -> bool {
        active_tab_id == Some(tid) || visible_tab_ids.iter().any(|v| v == tid)
    };

    let mut excluded: HashSet<u32> = HashSet::new();
    excluded.insert(0);
    excluded.insert(host_pid);
    for &(pid, _) in chrome_process_pids {
        if pid > 0 {
            excluded.insert(pid);
        }
    }
    for (&pid, &role) in roles {
        if role != ProcessRole::Renderer {
            excluded.insert(pid);
        }
    }
    for (&pid, (tid, _)) in tab_map {
        if is_visible_tab(tid) {
            excluded.insert(pid);
        }
    }
    for proc_m in metrics_processes {
        if proc_m.proc_type != "Renderer" {
            excluded.insert(proc_m.pid);
        }
        if proc_m.tab_id.as_deref().is_some_and(is_visible_tab) {
            excluded.insert(proc_m.pid);
        }
    }

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (&pid, (tid, _)) in tab_map {
        if !tid.is_empty()
            && roles.get(&pid) == Some(&ProcessRole::Renderer)
            && !excluded.contains(&pid)
            && seen.insert(pid)
        {
            out.push(pid);
        }
    }
    for proc_m in metrics_processes {
        if proc_m.proc_type == "Renderer"
            && proc_m.tab_id.as_deref().is_some_and(|tid| !tid.is_empty())
            && !excluded.contains(&proc_m.pid)
            && seen.insert(proc_m.pid)
        {
            out.push(proc_m.pid);
        }
    }
    out
}

thread_local! {
    static DELETED_DOWNLOAD_IDS: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

pub(super) fn mark_downloads_deleted(ids: impl IntoIterator<Item = String>) {
    DELETED_DOWNLOAD_IDS.with(|cell| {
        let mut set = cell.borrow_mut();
        if set.len() > 2048 {
            set.clear();
        }
        set.extend(ids);
    });
}

fn is_download_deleted(id: &str) -> bool {
    DELETED_DOWNLOAD_IDS.with(|cell| cell.borrow().contains(id))
}

/// Validates bookmark URLs strictly (`http://`, `https://`, `aether://` only; rejects `javascript:`, `data:`, `file:`, etc.).
pub(crate) fn validate_bookmark_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Bookmark URL cannot be empty".to_string());
    }
    let parsed = url::Url::parse(trimmed).map_err(|e| format!("Invalid bookmark URL: {e}"))?;
    match parsed.scheme() {
        "http" | "https" => {
            if parsed.host_str().map(|h| h.is_empty()).unwrap_or(true) {
                return Err("Bookmark URL must include a host".to_string());
            }
            Ok(trimmed.to_string())
        }
        "aether" => {
            let has_target = parsed.host_str().map(|h| !h.is_empty()).unwrap_or(false)
                || !parsed.path().trim_matches('/').is_empty();
            if !has_target {
                return Err("Invalid internal bookmark URL".to_string());
            }
            Ok(trimmed.to_string())
        }
        other => Err(format!("Unsupported bookmark URL scheme: {other}")),
    }
}

/// Validates reading-list URLs strictly (`http://` and `https://` only).
pub(crate) fn validate_http_https_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("URL cannot be empty".to_string());
    }
    let parsed = url::Url::parse(trimmed).map_err(|e| format!("Invalid URL: {e}"))?;
    match parsed.scheme() {
        "http" | "https" if parsed.host_str().map(|h| !h.is_empty()).unwrap_or(false) => {
            Ok(trimmed.to_string())
        }
        other => Err(format!("Unsupported URL scheme: {other}")),
    }
}

/// Returns `true` when `canon_file` is strictly inside at least one canonicalized directory in `roots`.
pub(crate) fn is_canonical_file_within_roots(canon_file: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| {
        let Ok(canon_root) = root.canonicalize() else {
            return false;
        };
        canon_file != canon_root && canon_file.starts_with(&canon_root)
    })
}

/// Decodes CSS backslash escapes (`\XXXXXX[ \t\r\n]?` and `\<char>`) inside unquoted CSS
/// or `url(...)` payloads, stripping line-continuation `\<newline>` sequences.
fn decode_css_escapes_str(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.char_indices().peekable();
    while let Some((_, ch)) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let Some(&(_, next_ch)) = chars.peek() else {
            break;
        };
        if next_ch == '\n' || next_ch == '\r' {
            chars.next();
            if next_ch == '\r' && matches!(chars.peek(), Some(&(_, '\n'))) {
                chars.next();
            }
            continue;
        }
        if next_ch.is_ascii_hexdigit() {
            let mut hex = String::with_capacity(6);
            for _ in 0..6 {
                if let Some(&(_, hc)) = chars.peek() {
                    if hc.is_ascii_hexdigit() {
                        hex.push(hc);
                        chars.next();
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
            if let Some(&(_, ws)) = chars.peek() {
                if ws == ' ' || ws == '\t' || ws == '\n' || ws == '\r' {
                    chars.next();
                    if ws == '\r' && matches!(chars.peek(), Some(&(_, '\n'))) {
                        chars.next();
                    }
                }
            }
            let code = u32::from_str_radix(&hex, 16).unwrap_or(0xFFFD);
            let decoded = match code {
                0 | 0xD800..=0xDFFF | 0x11_0000.. => '\u{FFFD}',
                c => char::from_u32(c).unwrap_or('\u{FFFD}'),
            };
            out.push(decoded);
        } else {
            chars.next();
            out.push(next_ch);
        }
    }
    out
}

/// Advances `i` past a quoted CSS string starting at `bytes[i]` (`"` or `'`), respecting `\` escapes.
fn find_quoted_string_end(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = (i + 2).min(bytes.len());
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

/// Strips `/* ... */` comments (including unclosed comments) and decodes CSS escapes
/// outside quoted strings (`"..."` / `'...'`), preserving quoted `content: "..."` literals.
fn strip_comments_and_decode_unquoted(input: &str) -> (String, bool) {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut changed = false;
    let mut i = 0usize;
    let mut unquoted_start = 0usize;

    let flush_unquoted = |slice: &str, out: &mut String, changed: &mut bool| {
        if slice.is_empty() {
            return;
        }
        if slice.contains('\\') {
            let decoded = decode_css_escapes_str(slice);
            if decoded != slice {
                *changed = true;
            }
            out.push_str(&decoded);
        } else {
            out.push_str(slice);
        }
    };

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            flush_unquoted(&input[unquoted_start..i], &mut out, &mut changed);
            let end = find_quoted_string_end(bytes, i);
            out.push_str(&input[i..end]);
            i = end;
            unquoted_start = i;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            flush_unquoted(&input[unquoted_start..i], &mut out, &mut changed);
            changed = true;
            let mut j = i + 2;
            let mut closed = false;
            while j + 1 < bytes.len() {
                if bytes[j] == b'*' && bytes[j + 1] == b'/' {
                    j += 2;
                    closed = true;
                    break;
                }
                j += 1;
            }
            if !closed {
                j = bytes.len();
            }
            i = j;
            unquoted_start = i;
            continue;
        }
        i += 1;
    }
    flush_unquoted(&input[unquoted_start..], &mut out, &mut changed);
    (out, changed)
}

/// Strips dangerous constructs (`</style`, `<style`, multiline `@import`, external/script
/// `url(...)`, `expression(`, `javascript:`, `vbscript:`, `behavior:`, `-moz-binding`)
/// in a multi-pass convergence loop, stripping `/*...*/` comments and decoding `\xx` escapes
/// while preserving quoted `content: "..."` strings.
pub(crate) fn sanitize_boost_css(raw: &str) -> String {
    let mut s: String = raw
        .chars()
        .filter(|&c| !c.is_control() || c == '\n' || c == '\r' || c == '\t')
        .collect();

    fn strip_style_tags_once(input: &str) -> (String, bool) {
        let bytes = input.as_bytes();
        let lower = input.to_ascii_lowercase();
        let mut out = String::with_capacity(input.len());
        let mut pos = 0usize;
        let mut changed = false;
        while pos < bytes.len() {
            let b = bytes[pos];
            if b == b'"' || b == b'\'' {
                let end = find_quoted_string_end(bytes, pos);
                out.push_str(&input[pos..end]);
                pos = end;
                continue;
            }
            let rest_lower = &lower[pos..];
            if rest_lower.starts_with("</style") || rest_lower.starts_with("<style") {
                let tag_len = if rest_lower.starts_with("</style") {
                    7
                } else {
                    6
                };
                let after = pos + tag_len;
                let mut end = after;
                if let Some(&nb) = bytes.get(after) {
                    if nb == b'>' {
                        end = after + 1;
                    } else if nb.is_ascii_whitespace() || nb == b'/' {
                        let mut cursor = after;
                        while cursor < bytes.len() {
                            if bytes[cursor] == b'>' {
                                end = cursor + 1;
                                break;
                            }
                            if bytes[cursor] == b'<' {
                                break;
                            }
                            cursor += 1;
                        }
                    }
                }
                pos = end;
                changed = true;
                continue;
            }
            let ch_len = input[pos..].chars().next().map(char::len_utf8).unwrap_or(1);
            out.push_str(&input[pos..pos + ch_len]);
            pos += ch_len;
        }
        (out, changed)
    }

    fn strip_multiline_at_import_once(input: &str) -> (String, bool) {
        let bytes = input.as_bytes();
        let lower = input.to_ascii_lowercase();
        let mut out = String::with_capacity(input.len());
        let mut pos = 0usize;
        let mut changed = false;
        while pos < bytes.len() {
            let b = bytes[pos];
            if b == b'"' || b == b'\'' {
                let end = find_quoted_string_end(bytes, pos);
                out.push_str(&input[pos..end]);
                pos = end;
                continue;
            }
            if lower[pos..].starts_with("@import") {
                let boundary = bytes
                    .get(pos + 7)
                    .map(|nb| !nb.is_ascii_alphanumeric() && *nb != b'-' && *nb != b'_')
                    .unwrap_or(true);
                if !boundary {
                    // Nested obfuscation like `@im@importport`: strip inner `@import` so the next pass catches the outer rule.
                    pos += 7;
                    changed = true;
                    continue;
                }
                let mut cursor = pos + 7;
                let mut paren_depth = 0usize;
                while cursor < bytes.len() {
                    let cb = bytes[cursor];
                    if cb == b'"' || cb == b'\'' {
                        cursor = find_quoted_string_end(bytes, cursor);
                        continue;
                    }
                    if cb == b'(' {
                        paren_depth += 1;
                    } else if cb == b')' {
                        paren_depth = paren_depth.saturating_sub(1);
                    } else if cb == b';' && paren_depth == 0 {
                        cursor += 1;
                        break;
                    } else if cb == b'}' && paren_depth == 0 {
                        break;
                    }
                    cursor += 1;
                }
                pos = cursor;
                changed = true;
                continue;
            }
            let ch_len = input[pos..].chars().next().map(char::len_utf8).unwrap_or(1);
            out.push_str(&input[pos..pos + ch_len]);
            pos += ch_len;
        }
        (out, changed)
    }

    fn is_dangerous_css_url(inner: &str) -> bool {
        let trimmed = inner.trim();
        let unquoted = if (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2)
        {
            &trimmed[1..trimmed.len() - 1]
        } else {
            trimmed
        };
        let decoded = decode_css_escapes_str(unquoted);
        let compact: String = decoded
            .trim()
            .chars()
            .filter(|c| !c.is_ascii_whitespace() && !c.is_control())
            .collect::<String>()
            .to_ascii_lowercase();
        compact.starts_with("http://")
            || compact.starts_with("https://")
            || compact.starts_with("//")
            || compact.starts_with("javascript:")
            || compact.starts_with("vbscript:")
            || compact.starts_with("file:")
            || compact.starts_with("data:text/html")
            || compact.starts_with("data:image/svg")
    }

    fn strip_external_urls_once(input: &str) -> (String, bool) {
        let bytes = input.as_bytes();
        let lower = input.to_ascii_lowercase();
        let mut out = String::with_capacity(input.len());
        let mut pos = 0usize;
        let mut changed = false;
        while pos < bytes.len() {
            let b = bytes[pos];
            if b == b'"' || b == b'\'' {
                let end = find_quoted_string_end(bytes, pos);
                out.push_str(&input[pos..end]);
                pos = end;
                continue;
            }
            let is_ident_start = pos == 0
                || (!bytes[pos - 1].is_ascii_alphanumeric()
                    && bytes[pos - 1] != b'-'
                    && bytes[pos - 1] != b'_');
            if is_ident_start && lower[pos..].starts_with("url") {
                let mut open = pos + 3;
                while open < bytes.len() && bytes[open].is_ascii_whitespace() {
                    open += 1;
                }
                if bytes.get(open) == Some(&b'(') {
                    let mut cursor = open + 1;
                    while cursor < bytes.len() {
                        let cb = bytes[cursor];
                        if cb == b'"' || cb == b'\'' {
                            cursor = find_quoted_string_end(bytes, cursor);
                            continue;
                        }
                        if cb == b')' {
                            break;
                        }
                        cursor += 1;
                    }
                    let inner = &input[open + 1..cursor];
                    let end = if bytes.get(cursor) == Some(&b')') {
                        cursor + 1
                    } else {
                        cursor
                    };
                    if is_dangerous_css_url(inner) {
                        pos = end;
                        changed = true;
                        continue;
                    }
                    out.push_str(&input[pos..end]);
                    pos = end;
                    continue;
                }
            }
            let ch_len = input[pos..].chars().next().map(char::len_utf8).unwrap_or(1);
            out.push_str(&input[pos..pos + ch_len]);
            pos += ch_len;
        }
        (out, changed)
    }

    fn strip_ci_with_ws_delim_once(
        input: &str,
        keyword_lower: &str,
        delim: u8,
        delim_optional: bool,
    ) -> (String, bool) {
        let lower = input.to_ascii_lowercase();
        let bytes = lower.as_bytes();
        let mut out = String::with_capacity(input.len());
        let mut pos = 0usize;
        let mut changed = false;
        while pos < bytes.len() {
            let b = bytes[pos];
            if b == b'"' || b == b'\'' {
                let end = find_quoted_string_end(bytes, pos);
                out.push_str(&input[pos..end]);
                pos = end;
                continue;
            }
            if lower[pos..].starts_with(keyword_lower) {
                let mut end = pos + keyword_lower.len();
                while end < bytes.len() && bytes[end].is_ascii_whitespace() {
                    end += 1;
                }
                if bytes.get(end) == Some(&delim) {
                    pos = end + 1;
                    changed = true;
                    continue;
                } else if delim_optional {
                    pos += keyword_lower.len();
                    changed = true;
                    continue;
                }
            }
            let ch_len = input[pos..].chars().next().map(char::len_utf8).unwrap_or(1);
            out.push_str(&input[pos..pos + ch_len]);
            pos += ch_len;
        }
        (out, changed)
    }

    for _ in 0..32 {
        let mut any_changed = false;
        let (next, c0) = strip_comments_and_decode_unquoted(&s);
        any_changed |= c0;
        let (next, c1) = strip_style_tags_once(&next);
        any_changed |= c1;
        let (next, c2) = strip_multiline_at_import_once(&next);
        any_changed |= c2;
        let (next, c_url) = strip_external_urls_once(&next);
        any_changed |= c_url;
        let (next, c3) = strip_ci_with_ws_delim_once(&next, "expression", b'(', false);
        any_changed |= c3;
        let (next, c4) = strip_ci_with_ws_delim_once(&next, "javascript", b':', false);
        any_changed |= c4;
        let (next, c5) = strip_ci_with_ws_delim_once(&next, "vbscript", b':', false);
        any_changed |= c5;
        let (next, c6) = strip_ci_with_ws_delim_once(&next, "behavior", b':', false);
        any_changed |= c6;
        let (next, c7) = strip_ci_with_ws_delim_once(&next, "-moz-binding", b':', true);
        any_changed |= c7;
        s = next;
        if !any_changed {
            break;
        }
    }

    s.trim().to_string()
}

/// Sanitizes a single Element Zapper CSS selector against injection tokens.
pub fn sanitize_boost_selector(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| {
            let cp = c as u32;
            cp >= 0x20 && cp != 0x7F
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return String::new();
    }
    if trimmed.contains(['{', '}', ';', '<', '>'])
        || trimmed.contains("/*")
        || trimmed.contains("*/")
    {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("@import") || lower.contains("url(") {
        return String::new();
    }
    trimmed.to_string()
}

/// Sanitizes an optional Boost font-family override string.
pub fn sanitize_boost_font_family(raw: Option<&str>) -> String {
    let Some(raw) = raw else {
        return String::new();
    };
    let cleaned: String = raw
        .chars()
        .filter(|&c| {
            let cp = c as u32;
            cp >= 0x20 && cp != 0x7F
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("url(")
        || lower.contains("javascript:")
        || lower.contains("vbscript:")
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " ,'\"".contains(c) || c == '-')
    {
        return String::new();
    }
    trimmed.to_string()
}

/// Appends a zapped CSS selector to `SiteBoostConfig::hidden_selectors` and compiles updated live CSS.
pub fn append_zapper_selector_to_boost(
    origin: &str,
    existing: Option<SiteBoostConfig>,
    raw_selector: &str,
) -> Option<(SiteBoostConfig, String, String)> {
    let clean_sel = sanitize_boost_selector(raw_selector);
    if clean_sel.is_empty() {
        return None;
    }
    let mut cfg = existing.unwrap_or_else(|| SiteBoostConfig {
        host: origin.to_string(),
        enabled: true,
        ..Default::default()
    });
    if cfg.host.is_empty() {
        cfg.host = origin.to_string();
    }
    cfg.enabled = true;
    if !cfg.hidden_selectors.iter().any(|s| s == &clean_sel) {
        cfg.hidden_selectors.push(clean_sel.clone());
    }
    let effective_css = compile_boost_css(&cfg, None);
    Some((cfg, clean_sel, effective_css))
}

/// Compiles a typed `SiteBoostConfig` into live CSS matching `aetherClient.ts::compileBoostCss`.
pub fn compile_boost_css(cfg: &SiteBoostConfig, raw_extra: Option<&Value>) -> String {
    if !cfg.enabled {
        return String::new();
    }
    let mut rules: Vec<String> = Vec::new();
    let mut filters: Vec<&str> = Vec::new();

    let sepia_extra = cfg.sepia_tint
        || raw_extra
            .and_then(|v| v.get("sepiaTint"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
    let grayscale_extra = cfg.grayscale
        || raw_extra
            .and_then(|v| v.get("grayscale"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
    let hide_images = cfg.hide_images
        || raw_extra
            .and_then(|v| v.get("hideImages"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

    if cfg.force_dark {
        filters.push("invert(0.92) hue-rotate(180deg)");
    }
    if sepia_extra || cfg.reader_tint.eq_ignore_ascii_case("sepia") {
        filters.push("sepia(0.28) contrast(0.96)");
    }
    if grayscale_extra || cfg.reader_tint.eq_ignore_ascii_case("grayscale") {
        filters.push("grayscale(1)");
    }
    if !filters.is_empty() {
        rules.push(format!(
            "html {{ filter: {} !important; }}",
            filters.join(" ")
        ));
    }
    if cfg.force_dark {
        rules.push(
            "img, video, picture, canvas, svg, [style*=\"background-image\"] { filter: invert(1) hue-rotate(180deg) !important; }"
                .to_string(),
        );
    }
    if cfg.font_scale > 0.0 {
        let pct = if cfg.font_scale <= 4.0 {
            (cfg.font_scale * 100.0).round() as i32
        } else {
            cfg.font_scale.round() as i32
        };
        if pct != 100 && (50..=300).contains(&pct) {
            rules.push(format!("html {{ font-size: {pct}% !important; }}"));
        }
    }
    let safe_font = sanitize_boost_font_family(cfg.font_family.as_deref());
    if !safe_font.is_empty() {
        rules.push(format!(
            "html, body {{ font-family: {safe_font} !important; }}"
        ));
    }
    if hide_images {
        rules.push("img, picture, svg, video { opacity: 0.04 !important; }".into());
    }
    let safe_selectors: Vec<String> = cfg
        .hidden_selectors
        .iter()
        .map(|s| sanitize_boost_selector(s))
        .filter(|s| !s.is_empty())
        .collect();
    if !safe_selectors.is_empty() {
        rules.push(format!(
            "{} {{ display: none !important; }}",
            safe_selectors.join(", ")
        ));
    }
    if !cfg.custom_css.trim().is_empty() {
        let clean = sanitize_boost_css(&cfg.custom_css);
        if !clean.is_empty() {
            rules.push(clean);
        }
    } else if let Some(ref legacy_css) = cfg.css {
        let clean = sanitize_boost_css(legacy_css);
        if !clean.is_empty() {
            rules.push(clean);
        }
    }
    rules.join("\n")
}

pub fn parse_site_boost_payload(
    origin: &str,
    config_val: &Value,
) -> Result<SiteBoostConfig, String> {
    if !config_val.is_object() {
        return Err("Invalid SiteBoostConfig payload: expected JSON object".to_string());
    }
    let mut cfg = serde_json::from_value::<SiteBoostConfig>(config_val.clone())
        .map_err(|e| format!("Invalid SiteBoostConfig payload: {e}"))?;
    if cfg.host.is_empty() {
        cfg.host = origin.to_string();
    }
    cfg.normalize_legacy_css(config_val.get("customCss").is_some());
    cfg.custom_css = sanitize_boost_css(&cfg.custom_css);
    if let Some(ref mut raw_css) = cfg.css {
        *raw_css = sanitize_boost_css(raw_css);
    }
    cfg.hidden_selectors = cfg
        .hidden_selectors
        .iter()
        .map(|s| sanitize_boost_selector(s))
        .filter(|s| !s.is_empty())
        .collect();
    let safe_font = sanitize_boost_font_family(cfg.font_family.as_deref());
    cfg.font_family = if safe_font.is_empty() {
        None
    } else {
        Some(safe_font)
    };
    Ok(cfg)
}

pub fn parse_limiter_update(
    current: &ResourceLimiterConfig,
    patch: Option<&Value>,
) -> Result<ResourceLimiterConfig, String> {
    let mut cur = serde_json::to_value(current).unwrap_or(json!({}));
    merge_json_object_patch(&mut cur, patch, "ResourceLimiterConfig")?;
    serde_json::from_value::<ResourceLimiterConfig>(cur)
        .map(|c| c.clamped())
        .map_err(|e| format!("Invalid ResourceLimiterConfig payload: {e}"))
}

pub fn parse_importer_run_args(args: &[Value]) -> (String, ImportOptions) {
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        let browser_id = obj
            .get("browserId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let options =
            serde_json::from_value::<ImportOptions>(Value::Object(obj.clone())).unwrap_or_default();
        (browser_id, options)
    } else {
        let browser_id = arg_str(args, 0);
        let options = args
            .get(1)
            .and_then(|v| serde_json::from_value::<ImportOptions>(v.clone()).ok())
            .unwrap_or_default();
        (browser_id, options)
    }
}

pub fn resolve_session_save_tabs(
    tabs: &[Tab],
    active_workspace_id: &str,
    is_private_workspace: bool,
    fallback_arg: Option<&Value>,
) -> Vec<SavedTab> {
    if is_private_workspace {
        return Vec::new();
    }
    let mut saved_tabs: Vec<SavedTab> = tabs
        .iter()
        .filter(|t| {
            t.workspace_id == active_workspace_id
                && !t.is_private
                && !t.url.starts_with(INTERNAL_PROTOCOL)
        })
        .map(|t| SavedTab {
            id: t.id.clone(),
            url: t.url.clone(),
            title: t.title.clone(),
            favicon: t.favicon.clone(),
            is_pinned: t.is_pinned,
            is_muted: t.is_muted,
            group_id: t.group_id.clone(),
            workspace_id: t.workspace_id.clone(),
            zoom_factor: t.zoom_factor,
            scroll_y: t.scroll_y,
            island_id: t.island_id.clone(),
        })
        .collect();

    if saved_tabs.is_empty() {
        if let Some(arr) = fallback_arg.and_then(|v| v.as_array()) {
            for item in arr {
                if item.get("isPrivate").and_then(|v| v.as_bool()) == Some(true) {
                    continue;
                }
                let url = item
                    .get("url")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .unwrap_or("");
                if url.is_empty() || url.starts_with(INTERNAL_PROTOCOL) {
                    continue;
                }
                let title = item
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or(url)
                    .to_string();
                saved_tabs.push(SavedTab {
                    id: Uuid::new_v4().to_string(),
                    url: url.to_string(),
                    title,
                    favicon: String::new(),
                    is_pinned: false,
                    is_muted: false,
                    group_id: None,
                    workspace_id: active_workspace_id.to_string(),
                    zoom_factor: 1.0,
                    scroll_y: None,
                    island_id: None,
                });
            }
        }
    }

    saved_tabs
}

impl BrowserEngine {
    pub fn on_download_updated(&mut self, item: DownloadItem, tab_id: &str, is_private: bool) {
        if is_download_deleted(&item.id) {
            return;
        }
        let is_terminal =
            item.state == "completed" || item.state == "interrupted" || item.state == "cancelled";
        let origin_is_private = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.is_private)
            .unwrap_or(is_private);

        if origin_is_private {
            self.private_download_ids.insert(item.id.clone());
        }
        if let Some(existing) = self.downloads.iter_mut().find(|d| d.id == item.id) {
            *existing = item.clone();
        } else {
            self.downloads.insert(0, item.clone());
        }
        if !origin_is_private && (is_terminal || item.received_bytes == 0) {
            self.storage_lock().upsert_download(item);
        }
        if is_terminal {
            self.downloads_dirty = false;
            self.last_downloads_emit = Instant::now();
            self.emit("event:downloads-updated", json!(self.downloads));
        } else {
            self.emit_downloads_throttled();
        }
    }

    pub(super) fn purge_private_downloads_if_empty(&mut self) {
        if self.tabs.iter().any(|t| t.is_private) || self.private_download_ids.is_empty() {
            return;
        }
        let ids = std::mem::take(&mut self.private_download_ids);
        mark_downloads_deleted(ids.iter().cloned());
        let before = self.downloads.len();
        self.downloads.retain(|d| !ids.contains(&d.id));
        if self.downloads.len() != before {
            self.downloads_dirty = false;
            self.last_downloads_emit = Instant::now();
            self.emit("event:downloads-updated", json!(self.downloads));
        }
    }

    pub fn on_save_image_finished(
        &mut self,
        ipc_id: String,
        tab_id: String,
        img_url: String,
        result: Result<(PathBuf, u64, Option<String>), String>,
    ) {
        let is_private = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.is_private)
            .unwrap_or(false);

        match result {
            Ok((saved_path, size, sha)) => {
                let path_str = saved_path.to_string_lossy().to_string();
                let filename = saved_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("image.png")
                    .to_string();
                let now = now_millis();
                if !is_private {
                    let item = DownloadItem {
                        id: Uuid::new_v4().to_string(),
                        filename,
                        url: img_url,
                        save_path: path_str.clone(),
                        mime_type: "image/*".into(),
                        total_bytes: size,
                        received_bytes: size,
                        speed_bytes_per_sec: 0,
                        state: "completed".into(),
                        started_at: now,
                        completed_at: Some(now),
                        sha256: sha,
                        is_dangerous: false,
                        danger_reason: None,
                    };
                    self.on_download_updated(item, &tab_id, is_private);
                }
                if !ipc_id.is_empty() {
                    let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: json!({ "ok": true, "path": path_str }),
                    });
                }
            }
            Err(err) => {
                if !ipc_id.is_empty() {
                    let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: json!({ "ok": false, "error": err }),
                    });
                }
            }
        }
    }

    pub fn on_importer_finished(
        &mut self,
        ipc_id: String,
        browser_id: String,
        mut result: ImportedBrowserData,
    ) {
        let (bookmarks_imported, skipped_duplicates, history_imported) = {
            let mut storage = self.storage_lock();
            let (bm_imp, bm_skip) = if result.bookmarks.is_empty() {
                (0, 0)
            } else {
                storage.import_bookmarks_batch(result.bookmarks)
            };
            let hist_imp = if result.history.is_empty() {
                0
            } else {
                storage.import_history_batch(result.history)
            };
            (bm_imp, bm_skip, hist_imp)
        };

        let mut passwords_imported = 0usize;
        if !result.credentials.is_empty() {
            self.check_vault_auto_lock();
            let batch_res = {
                let mut vault = self.vault_lock();
                if vault.is_unlocked() {
                    let now = now_millis();
                    let entries: Vec<VaultEntry> = result
                        .credentials
                        .drain(..)
                        .map(|cred| VaultEntry {
                            id: String::new(),
                            title: cred.title,
                            origin: cred.origin,
                            username: cred.username,
                            password: cred.password,
                            notes: cred.notes,
                            created_at: now,
                            updated_at: now,
                            last_used_at: None,
                            totp_secret: cred.totp_secret,
                            password_updated_at: now,
                        })
                        .collect();
                    Some(vault.save_batch(entries))
                } else {
                    None
                }
            };
            match batch_res {
                Some(Ok(count)) => {
                    passwords_imported = count;
                    if count > 0 {
                        self.emit_autofill_state_for_active_tab(false);
                    }
                }
                Some(Err(err)) => result.errors.push(err),
                None => {
                    for cred in &mut result.credentials {
                        aether_vault::zeroize_string(&mut cred.password);
                        if let Some(ref mut totp) = cred.totp_secret {
                            aether_vault::zeroize_string(totp);
                        }
                    }
                    result
                        .errors
                        .push("Vault is locked; unlock Password Vault to import passwords".into());
                }
            }
        }

        let _ = self.proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: true,
            payload: json!(ImportResult {
                browser_id,
                bookmarks_imported,
                skipped_duplicates,
                history_imported,
                passwords_imported,
                passwords_require_csv: result.passwords_require_csv,
                errors: result.errors,
            }),
        });
    }

    pub(super) fn handle_ipc_data_deferred(
        &mut self,
        msg: &IpcMessage,
        window: &Window,
    ) -> Option<IpcReply> {
        match msg.channel.as_str() {
            "importer:detect" => {
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                std::thread::spawn(move || {
                    let detected = importer::detect_browsers();
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: json!(detected),
                    });
                });
                Some(IpcReply::Deferred)
            }
            "importer:run" => {
                let (browser_id, options) = parse_importer_run_args(&msg.args);
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                std::thread::spawn(move || {
                    let result = importer::import_from_browser(&browser_id, &options);
                    let _ = proxy.send_event(UserEvent::ImporterFinished {
                        ipc_id,
                        browser_id,
                        result,
                    });
                });
                Some(IpcReply::Deferred)
            }
            "dialog:pick-folder" => {
                let initial_dir = msg
                    .args
                    .first()
                    .and_then(|v| {
                        v.get("initialDir")
                            .and_then(|d| d.as_str())
                            .or_else(|| v.as_str())
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                let _ = window;
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                std::thread::spawn(move || {
                    let payload = match webview2_hooks::pick_folder_dialog_with_owner(
                        initial_dir.as_deref(),
                        None,
                    ) {
                        Some(path) if !path.is_empty() => {
                            json!({ "canceled": false, "path": path })
                        }
                        _ => json!({ "canceled": true }),
                    };
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload,
                    });
                });
                Some(IpcReply::Deferred)
            }
            "perf:trim-memory" => {
                let visible = self.visible_tab_ids();
                for (tid, wv) in &self.tab_webviews {
                    let tab_meta = self.tabs.iter().find(|t| &t.id == tid);
                    let is_suspended = tab_meta.map(|t| t.is_suspended).unwrap_or(false);
                    let is_protected = tab_meta.map(|t| t.is_audible || t.is_pip).unwrap_or(false)
                        || self
                            .tab_media_states
                            .get(tid)
                            .map(|m| m.is_pip)
                            .unwrap_or(false);
                    if !visible.contains(tid) && !is_protected {
                        let _ = webview2_hooks::set_memory_usage_target_low(wv, true);
                        let entry = self.tab_visual_state.entry(tid.clone()).or_insert(
                            WebViewVisualState {
                                visible: false,
                                low_memory: true,
                            },
                        );
                        entry.low_memory = true;
                        if !is_suspended {
                            collect_garbage_cdp(wv);
                        }
                    }
                }
                if let Some(chrome_wv) = self.chrome_webview.clone() {
                    self.refresh_chrome_process_pids(&*chrome_wv);
                }
                self.request_background_metrics(window);
                let (roles, tab_map) = self.collect_webview_roles();
                let pids = select_safe_trim_pids(
                    &roles,
                    &tab_map,
                    &self.latest_metrics.processes,
                    &visible,
                    self.active_tab_id.as_deref(),
                    &self.chrome_process_pids,
                    std::process::id(),
                );
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                std::thread::spawn(move || {
                    let (trimmed_count, freed_kb) = if pids.is_empty() {
                        (0, 0)
                    } else {
                        limiter::trim_process_memory_with_delta(&pids)
                    };
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: json!({
                            "ok": true,
                            "trimmedProcesses": trimmed_count,
                            "freedMB": freed_kb / 1024,
                            "freedKB": freed_kb,
                        }),
                    });
                });
                Some(IpcReply::Deferred)
            }
            _ => None,
        }
    }

    pub(super) fn handle_ipc_data(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            // Omnibox
            "omnibox:suggest" => {
                let q = arg_str(args, 0);
                let active_ws = self
                    .workspaces
                    .iter()
                    .find(|w| w.id == self.active_workspace_id);
                let active_is_private = self
                    .active_tab_id
                    .as_deref()
                    .and_then(|id| self.tabs.iter().find(|t| t.id == id))
                    .map(|t| t.is_private)
                    .unwrap_or_else(|| active_ws.map(|w| w.is_private).unwrap_or(false));
                let isolated_workspace_ids: HashSet<String> = self
                    .workspaces
                    .iter()
                    .filter(|w| w.strict_isolation || w.is_private || w.locked_by_biometric)
                    .map(|w| w.id.clone())
                    .collect();
                let redacted_tabs = self.redacted_tabs_for_ipc();
                let ws_ctx = OmniboxWorkspaceContext {
                    active_workspace_id: Some(self.active_workspace_id.as_str()),
                    strict_isolation: active_ws
                        .map(|w| w.strict_isolation || w.is_private || w.locked_by_biometric)
                        .unwrap_or(false),
                    isolated_workspace_ids,
                };
                let storage = self.storage_lock();
                let settings = storage.settings_ref();
                let out = build_omnibox_suggestions_with_workspace(
                    &q,
                    &settings.default_search_engine_id,
                    &settings.custom_search_engines,
                    &redacted_tabs,
                    storage.bookmarks_ref(),
                    storage.all_history(),
                    !active_is_private,
                    &ws_ctx,
                );
                Ok(json!(out))
            }

            // Bookmarks
            "bookmarks:list" => Ok(json!(self.storage_lock().list_bookmarks())),
            "bookmarks:add" => {
                let obj = args.first().cloned().unwrap_or(json!({}));
                let title = obj
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let raw_url = obj.get("url").and_then(|v| v.as_str()).unwrap_or("");
                let url = match validate_bookmark_url(raw_url) {
                    Ok(u) => u,
                    Err(e) => return Some(Err(e)),
                };
                let folder = obj
                    .get("folder")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Bookmarks Bar")
                    .to_string();
                let favicon = obj
                    .get("favicon")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                Ok(json!(self
                    .storage_lock()
                    .add_bookmark(title, url, folder, favicon)))
            }
            "bookmarks:remove" => Ok(json!(self
                .storage_lock()
                .remove_bookmark(&arg_str(args, 0)))),
            "bookmarks:update" => {
                let id = arg_str(args, 0);
                let patch = args.get(1).cloned().unwrap_or(json!({}));
                let validated_url = match patch.get("url") {
                    None | Some(Value::Null) => None,
                    Some(v) => {
                        let Some(raw) = v.as_str() else {
                            return Some(Err("Invalid bookmark URL: expected string".into()));
                        };
                        match validate_bookmark_url(raw) {
                            Ok(u) => Some(u),
                            Err(e) => return Some(Err(e)),
                        }
                    }
                };
                Ok(json!(self.storage_lock().update_bookmark(
                    &id,
                    patch
                        .get("title")
                        .and_then(|v| v.as_str())
                        .map(String::from),
                    validated_url,
                    patch
                        .get("folder")
                        .and_then(|v| v.as_str())
                        .map(String::from),
                )))
            }
            "bookmarks:reorder" => {
                let ordered_ids: Vec<String> =
                    if let Some(arr) = args.first().and_then(|v| v.as_array()) {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    } else if let Some(arr) = args
                        .first()
                        .and_then(|v| v.get("orderedIds"))
                        .and_then(|v| v.as_array())
                    {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    } else {
                        Vec::new()
                    };
                let mut storage = self.storage_lock();
                storage.reorder_bookmarks(&ordered_ids);
                Ok(json!(storage.list_bookmarks()))
            }
            "bookmarks:rename-folder" => {
                let (old_name, new_name) =
                    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                        (
                            obj.get("oldName")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .trim()
                                .to_string(),
                            obj.get("newName")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .trim()
                                .to_string(),
                        )
                    } else {
                        (
                            arg_str(args, 0).trim().to_string(),
                            arg_str(args, 1).trim().to_string(),
                        )
                    };
                if old_name.is_empty() || new_name.is_empty() {
                    return Some(Err("Bookmark folder names cannot be empty".into()));
                }
                let mut storage = self.storage_lock();
                storage.rename_bookmark_folder(&old_name, &new_name);
                Ok(json!(storage.list_bookmarks()))
            }
            "bookmarks:delete-folder" => {
                let name = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    obj.get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string()
                } else {
                    arg_str(args, 0).trim().to_string()
                };
                if name.is_empty() {
                    return Some(Err("Bookmark folder name cannot be empty".into()));
                }
                let mut storage = self.storage_lock();
                storage.delete_bookmark_folder(&name);
                Ok(json!(storage.list_bookmarks()))
            }
            "bookmarks:is-bookmarked" => {
                Ok(json!(self.storage_lock().is_bookmarked(&arg_str(args, 0))))
            }
            "bookmarks:export-html" => Ok(json!(self.storage_lock().export_bookmarks_html())),
            "bookmarks:import-html" => Ok(json!(self
                .storage_lock()
                .import_bookmarks_html(&arg_str(args, 0)))),

            // History
            "history:query" => {
                let q = arg_str(args, 0);
                let limit = args.get(1).and_then(|v| v.as_u64()).unwrap_or(100) as usize;
                let requested_ws = args
                    .get(2)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "all");
                let active_ws = self
                    .workspaces
                    .iter()
                    .find(|w| w.id == self.active_workspace_id);
                if active_ws.map(|w| w.is_private).unwrap_or(false) {
                    return Some(Ok(json!(Vec::<HistoryEntry>::new())));
                }
                let isolated_workspace_ids: HashSet<String> = self
                    .workspaces
                    .iter()
                    .filter(|w| w.strict_isolation || w.is_private)
                    .map(|w| w.id.clone())
                    .collect();
                let effective_ws = if active_ws.map(|w| w.strict_isolation).unwrap_or(false) {
                    Some(self.active_workspace_id.as_str())
                } else if let Some(req) = requested_ws {
                    if isolated_workspace_ids.contains(req) && req != self.active_workspace_id {
                        None
                    } else {
                        Some(req)
                    }
                } else {
                    None
                };
                Ok(json!(self.storage_lock().query_history_for_workspace(
                    &q,
                    limit,
                    effective_ws,
                    &isolated_workspace_ids,
                )))
            }
            "history:delete" => Ok(json!(self.storage_lock().delete_history(&arg_str(args, 0)))),
            "history:delete-domain" => {
                let domain = arg_str(args, 0);
                let workspace_id = args
                    .get(1)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "all");
                Ok(json!(self
                    .storage_lock()
                    .delete_history_by_domain_in_workspace(
                        &domain,
                        workspace_id
                    )))
            }
            "history:delete-batch" => {
                let ids: Vec<String> = args
                    .first()
                    .and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok())
                    .unwrap_or_default();
                Ok(json!(self.storage_lock().delete_history_batch(&ids)))
            }
            "history:clear" => {
                let range = args.first().and_then(|v| v.as_str()).unwrap_or("all");
                let workspace_id = args
                    .get(1)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "all");
                self.storage_lock()
                    .clear_history_for_workspace(range, workspace_id);
                Ok(Value::Null)
            }

            // Downloads (Safe Win32 ShellExecuteW + SHOpenFolderAndSelectItems)
            "downloads:list" => Ok(json!(self.downloads)),
            "downloads:pause" => {
                let id = arg_str(args, 0);
                let ok = webview2_hooks::pause_download(&id);
                if ok {
                    let mut to_persist = None;
                    if let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) {
                        d.state = "paused".into();
                        d.speed_bytes_per_sec = 0;
                        if !self.private_download_ids.contains(&id) {
                            to_persist = Some(d.clone());
                        }
                    }
                    if let Some(item) = to_persist {
                        self.storage_lock().upsert_download(item);
                    }
                    self.emit("event:downloads-updated", json!(self.downloads));
                }
                Ok(json!(ok))
            }
            "downloads:resume" => {
                let id = arg_str(args, 0);
                let ok = webview2_hooks::resume_download(&id);
                if ok {
                    let mut to_persist = None;
                    if let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) {
                        d.state = "progressing".into();
                        if !self.private_download_ids.contains(&id) {
                            to_persist = Some(d.clone());
                        }
                    }
                    if let Some(item) = to_persist {
                        self.storage_lock().upsert_download(item);
                    }
                    self.emit("event:downloads-updated", json!(self.downloads));
                }
                Ok(json!(ok))
            }
            "downloads:cancel" => {
                let id = arg_str(args, 0);
                let ok = webview2_hooks::cancel_download(&id);
                let mut cancelled_local = false;
                let mut to_persist = None;
                if let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) {
                    if ok || d.state == "progressing" || d.state == "paused" {
                        d.state = "cancelled".into();
                        d.speed_bytes_per_sec = 0;
                        d.completed_at = Some(now_millis());
                        cancelled_local = true;
                        if !self.private_download_ids.contains(&id) {
                            to_persist = Some(d.clone());
                        }
                    }
                }
                if let Some(item) = to_persist {
                    self.storage_lock().upsert_download(item);
                }
                if ok || cancelled_local {
                    self.emit("event:downloads-updated", json!(self.downloads));
                }
                Ok(json!(ok || cancelled_local))
            }
            "downloads:delete" => {
                let id = arg_str(args, 0);
                let is_active = self
                    .downloads
                    .iter()
                    .any(|d| d.id == id && (d.state == "progressing" || d.state == "paused"));
                if is_active {
                    let _ = webview2_hooks::cancel_download(&id);
                }
                mark_downloads_deleted([id.clone()]);
                let before_len = self.downloads.len();
                self.downloads.retain(|d| d.id != id);
                self.private_download_ids.remove(&id);
                let removed_mem = self.downloads.len() < before_len;
                let removed_disk = self.storage_lock().delete_download(&id);
                let deleted = removed_mem || removed_disk;
                if deleted {
                    self.downloads_dirty = false;
                    self.last_downloads_emit = Instant::now();
                    self.emit("event:downloads-updated", json!(self.downloads));
                }
                Ok(json!(deleted))
            }
            "downloads:open" => {
                let (id, confirm_dangerous) = if let Some(obj) =
                    args.first().and_then(|v| v.as_object())
                {
                    (
                        obj.get("id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        obj.get("confirmDangerous")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false),
                    )
                } else {
                    (
                        arg_str(args, 0),
                        args.get(1)
                            .and_then(|v| {
                                v.as_bool()
                                    .or_else(|| v.get("confirmDangerous").and_then(|b| b.as_bool()))
                            })
                            .unwrap_or(false),
                    )
                };
                if let Some(d) = self.downloads.iter().find(|d| d.id == id) {
                    if d.is_dangerous && !confirm_dangerous {
                        return Some(Err(
                            "Opening dangerous executable requires confirmDangerous: true"
                                .to_string(),
                        ));
                    }
                    Ok(json!(
                        limiter::open_file_safely(Path::new(&d.save_path)).is_ok()
                    ))
                } else {
                    Ok(json!(false))
                }
            }
            "downloads:show-in-folder" => {
                let id = arg_str(args, 0);
                if let Some(d) = self.downloads.iter().find(|d| d.id == id) {
                    Ok(json!(
                        limiter::reveal_in_explorer(Path::new(&d.save_path)).is_ok()
                    ))
                } else {
                    Ok(json!(false))
                }
            }
            "shell:show-file-in-folder" => {
                let raw_path = arg_str(args, 0);
                let ok = if let Ok(canon) = Path::new(&raw_path).canonicalize() {
                    if canon.is_file() {
                        let screenshots_dir = self.storage_lock().data_dir().join("screenshots");
                        let cdp_screenshots_dir = dirs::picture_dir()
                            .or_else(dirs::download_dir)
                            .map(|p| p.join("AetherBrowser"));
                        let allowed_roots: Vec<PathBuf> = [
                            Some(self.resolve_download_dir()),
                            Some(screenshots_dir),
                            cdp_screenshots_dir,
                            dirs::picture_dir(),
                        ]
                        .into_iter()
                        .flatten()
                        .collect();
                        if is_canonical_file_within_roots(&canon, &allowed_roots) {
                            limiter::reveal_in_explorer(&canon).is_ok()
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    false
                };
                Ok(json!(ok))
            }
            "downloads:clear-completed" => {
                mark_downloads_deleted(
                    self.downloads
                        .iter()
                        .filter(|d| d.state != "progressing" && d.state != "paused")
                        .map(|d| d.id.clone()),
                );
                self.downloads
                    .retain(|d| d.state == "progressing" || d.state == "paused");
                self.private_download_ids
                    .retain(|pid| self.downloads.iter().any(|d| &d.id == pid));
                self.storage_lock().clear_completed_downloads();
                self.emit("event:downloads-updated", json!(self.downloads));
                Ok(Value::Null)
            }

            // App Auto-Updater (GitHub Releases)
            "updater:get-state" => Ok(json!(self.update_state)),
            "updater:check" => {
                if !self.update_check_in_flight.swap(true, Ordering::AcqRel) {
                    self.update_state.status = "checking".into();
                    self.update_state.error = None;
                    self.emit("event:app-update-state", json!(self.update_state));

                    let proxy = self.proxy.clone();
                    let in_flight = self.update_check_in_flight.clone();
                    std::thread::spawn(move || {
                        let next = updater::check_for_updates(APP_VERSION);
                        in_flight.store(false, Ordering::Release);
                        let _ = proxy.send_event(UserEvent::AppUpdateStateChanged(next));
                    });
                }
                Ok(json!(self.update_state))
            }
            "updater:download" => {
                if self.update_state.download_url.is_none()
                    || (self.update_state.status != "available"
                        && self.update_state.status != "error")
                {
                    return Some(Err("No downloadable update is currently available".into()));
                }
                if !self.update_download_in_flight.swap(true, Ordering::AcqRel) {
                    self.update_state.status = "downloading".into();
                    self.update_state.downloaded_bytes = 0;
                    self.update_state.percent = 0;
                    self.update_state.sha256_verified = false;
                    self.update_state.error = None;
                    self.emit("event:app-update-state", json!(self.update_state));

                    let data_dir = self.storage_lock().data_dir().to_path_buf();
                    let snapshot = self.update_state.clone();
                    let strict_signature =
                        self.storage_lock().settings_ref().strict_update_signature;
                    let proxy = self.proxy.clone();
                    let in_flight = self.update_download_in_flight.clone();
                    std::thread::spawn(move || {
                        let progress_base = snapshot.clone();
                        let result = updater::download_and_verify_update(
                            &snapshot,
                            strict_signature,
                            &data_dir,
                            |downloaded, total, pct| {
                                let mut progress_state = progress_base.clone();
                                progress_state.status = "downloading".into();
                                progress_state.downloaded_bytes = downloaded;
                                progress_state.total_bytes = total;
                                progress_state.percent = pct;
                                progress_state.error = None;
                                let _ = proxy
                                    .send_event(UserEvent::AppUpdateStateChanged(progress_state));
                            },
                        );
                        in_flight.store(false, Ordering::Release);
                        let final_state = match result {
                            Ok(ready) => ready,
                            Err(err) => {
                                let mut failed = snapshot;
                                failed.status = "error".into();
                                failed.error = Some(err);
                                failed
                            }
                        };
                        let _ = proxy.send_event(UserEvent::AppUpdateStateChanged(final_state));
                    });
                }
                Ok(json!(self.update_state))
            }
            "updater:install-and-restart" => {
                if self.update_state.status != "ready" {
                    return Some(Err("Update package is not ready to install".into()));
                }
                let Some(staged_path) = self.update_state.staged_path.clone() else {
                    return Some(Err("Staged update path is missing".into()));
                };
                let strict_signature = self.storage_lock().settings_ref().strict_update_signature;
                let data_dir = self.storage_lock().data_dir().to_path_buf();
                match updater::spawn_windows_self_updater(
                    Path::new(&staged_path),
                    self.update_state.staged_sha256.as_deref(),
                    strict_signature,
                    self.update_state.latest_version.as_deref(),
                    &data_dir,
                ) {
                    Ok(()) => {
                        let _ = self.proxy.send_event(UserEvent::QuitApp);
                        Ok(json!({ "ok": true }))
                    }
                    Err(e) => {
                        self.update_state.error = Some(e.clone());
                        self.emit("event:app-update-state", json!(self.update_state));
                        Err(e)
                    }
                }
            }

            // Windows Installation & Default Browser Integration
            "app:install-status" => Ok(json!(installer::get_install_status())),
            "app:install-windows" => {
                let desktop_shortcut = args
                    .first()
                    .and_then(|v| {
                        v.get("desktopShortcut")
                            .and_then(|d| d.as_bool())
                            .or_else(|| v.as_bool())
                    })
                    .unwrap_or(true);
                match installer::install_app(desktop_shortcut) {
                    Ok(status) => Ok(json!(status)),
                    Err(e) => Err(e),
                }
            }
            "app:open-default-apps" => match installer::open_windows_default_apps_settings() {
                Ok(()) => Ok(json!(true)),
                Err(e) => Err(e),
            },

            // Settings, Eco Performance & Opera GX+ Resource Limiters
            "settings:get" => {
                let storage = self.storage_lock();
                let mut safe = storage.settings().redacted_for_ipc();
                safe.ai_api_key_configured = storage.has_ai_api_key();
                Ok(json!(safe))
            }
            "settings:update" => self.update_settings_from_patch(args.first(), window),
            "perf:get-metrics" => {
                if let Some(chrome_wv) = self.chrome_webview.clone() {
                    self.refresh_chrome_process_pids(&*chrome_wv);
                }
                self.request_background_metrics(window);
                Ok(json!(self.latest_metrics))
            }
            "perf:set-eco-mode" => {
                let Some(raw_mode) = args.first() else {
                    return Some(Err("Invalid EcoMode payload: missing mode".into()));
                };
                let mode: EcoMode = match serde_json::from_value(raw_mode.clone()) {
                    Ok(m) => m,
                    Err(e) => return Some(Err(format!("Invalid EcoMode payload: {e}"))),
                };
                let policy = self.hibernation_lock().set_eco_mode(mode);
                self.block_heavy_media
                    .store(policy.block_heavy_media, Ordering::Relaxed);
                let mut s = self.storage_lock().settings();
                s.eco = policy.clone();
                self.save_and_emit_settings(s);
                self.apply_memory_target_all();
                self.apply_eco_throttle_all();
                self.layout_webviews(window);
                self.sweep_delayed_suspends();
                Ok(json!(policy))
            }
            "perf:update-eco-policy" => {
                let mut cur =
                    serde_json::to_value(self.hibernation_lock().policy()).unwrap_or(json!({}));
                if let Err(e) = merge_json_object_patch(&mut cur, args.first(), "EcoPolicy") {
                    return Some(Err(e));
                }
                let next = match serde_json::from_value::<EcoPolicy>(cur) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(format!("Invalid EcoPolicy payload: {e}"))),
                };
                let policy = self.hibernation_lock().update_policy(next);
                self.block_heavy_media
                    .store(policy.block_heavy_media, Ordering::Relaxed);
                let mut s = self.storage_lock().settings();
                s.eco = policy.clone();
                self.save_and_emit_settings(s);
                self.apply_memory_target_all();
                self.apply_eco_throttle_all();
                Ok(json!(policy))
            }
            "perf:update-limiter" => {
                let next = {
                    let storage = self.storage_lock();
                    match parse_limiter_update(
                        &storage.settings_ref().resource_limiter,
                        args.first(),
                    ) {
                        Ok(v) => v,
                        Err(e) => return Some(Err(e)),
                    }
                };
                self.cpu_limiter_lock()
                    .set_limit(next.cpu_limit_enabled, next.cpu_limit_percent);
                self.apply_network_limiter_all(&next);
                if next.ram_limit_enabled && self.latest_metrics.total_memory_mb > next.ram_limit_mb
                {
                    self.enforce_ram_limit(
                        self.latest_metrics.total_memory_mb,
                        next.ram_limit_mb,
                        next.ram_hard_limit,
                        window,
                    );
                }
                let mut s = self.storage_lock().settings();
                s.resource_limiter = next.clone();
                self.save_and_emit_settings(s);
                Ok(json!(next))
            }
            "perf:kill-tab" => Ok(json!(self.kill_tab_process(&arg_str(args, 0), window))),
            "perf:set-telemetry-active" => {
                let active = args
                    .first()
                    .and_then(|v| {
                        v.as_bool()
                            .or_else(|| v.get("active").and_then(|a| a.as_bool()))
                    })
                    .unwrap_or(false);
                self.renderer_telemetry_active = active;
                self.sync_telemetry_active();
                if active {
                    if let Some(chrome_wv) = self.chrome_webview.clone() {
                        self.refresh_chrome_process_pids(&*chrome_wv);
                    }
                    self.request_background_metrics(window);
                }
                Ok(json!(true))
            }

            // Reading List
            "reading-list:list" => Ok(json!(self.storage_lock().list_reading_list())),
            "reading-list:add" => {
                let obj = args.first().cloned().unwrap_or(json!({}));
                let raw_url = obj.get("url").and_then(|v| v.as_str()).unwrap_or("");
                let url = match validate_http_https_url(raw_url) {
                    Ok(u) => u,
                    Err(e) => return Some(Err(e)),
                };
                let title = obj
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let favicon = obj
                    .get("favicon")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                Ok(json!(self
                    .storage_lock()
                    .add_reading_list_item(url, title, favicon)))
            }
            "reading-list:toggle-read" => Ok(json!(self
                .storage_lock()
                .toggle_reading_list_item(&arg_str(args, 0)))),
            "reading-list:delete" => Ok(json!(self
                .storage_lock()
                .delete_reading_list_item(&arg_str(args, 0)))),

            // Quick Notes
            "notes:get" => Ok(json!(self.storage_lock().get_notes())),
            "notes:save" => {
                self.storage_lock().save_notes(arg_str(args, 0));
                Ok(json!(true))
            }

            // Site Boosts (Full SiteBoostConfig persistence + live CSS compilation)
            "tab:apply-boost" => {
                let (id, raw_css) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    (
                        obj.get("tabId")
                            .and_then(|v| v.as_str())
                            .map(String::from)
                            .or_else(|| self.active_tab_id.clone())
                            .unwrap_or_default(),
                        obj.get("css")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    )
                } else {
                    (arg_str(args, 0), arg_str(args, 1))
                };
                let css = sanitize_boost_css(&raw_css);
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::apply_site_boost_css(wv, &css);
                }
                if let Some(tab) = self.tabs.iter().find(|t| t.id == id) {
                    if let Ok(parsed) = url::Url::parse(&tab.url) {
                        let origin = parsed.origin().ascii_serialization();
                        if let Ok(mut map) = self.boost_css_map.lock() {
                            if css.trim().is_empty() {
                                map.remove(&origin);
                            } else {
                                map.insert(origin, css);
                            }
                        }
                    }
                }
                Ok(json!(true))
            }
            "boosts:list" => Ok(json!(self.storage_lock().list_boost_configs())),
            "boosts:save" => {
                let (origin, config_val) =
                    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                        (
                            obj.get("origin")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            obj.get("config").cloned().unwrap_or(json!({})),
                        )
                    } else {
                        (arg_str(args, 0), args.get(1).cloned().unwrap_or(json!({})))
                    };
                if !origin.is_empty() {
                    let cfg = match parse_site_boost_payload(&origin, &config_val) {
                        Ok(v) => v,
                        Err(e) => return Some(Err(e)),
                    };
                    let effective_css = compile_boost_css(&cfg, Some(&config_val));

                    if let Ok(mut map) = self.boost_css_map.lock() {
                        if effective_css.trim().is_empty() {
                            map.remove(&origin);
                        } else {
                            map.insert(origin.clone(), effective_css.clone());
                        }
                    }
                    for tab in &self.tabs {
                        if let Ok(parsed) = url::Url::parse(&tab.url) {
                            if parsed.origin().ascii_serialization() == origin {
                                if let Some(wv) = self.tab_webviews.get(&tab.id) {
                                    webview2_hooks::apply_site_boost_css(wv, &effective_css);
                                }
                            }
                        }
                    }
                    let all = self.storage_lock().save_boost_config(origin, cfg);
                    Ok(json!(all))
                } else {
                    Ok(json!(self.storage_lock().list_boost_configs()))
                }
            }
            "boosts:delete" => {
                let origin = arg_str(args, 0);
                if let Ok(mut map) = self.boost_css_map.lock() {
                    map.remove(&origin);
                }
                for tab in &self.tabs {
                    if let Ok(parsed) = url::Url::parse(&tab.url) {
                        if parsed.origin().ascii_serialization() == origin {
                            if let Some(wv) = self.tab_webviews.get(&tab.id) {
                                webview2_hooks::apply_site_boost_css(wv, "");
                            }
                        }
                    }
                }
                Ok(json!(self.storage_lock().delete_boost(&origin)))
            }
            "boost:start-zapper" => {
                let target_tab_id = args
                    .first()
                    .and_then(|v| {
                        v.get("tabId")
                            .and_then(|t| t.as_str())
                            .or_else(|| v.as_str())
                    })
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .or_else(|| self.active_tab_id.clone());
                let Some(tid) = target_tab_id else {
                    return Some(Ok(
                        json!({ "ok": false, "active": false, "error": "No active tab" }),
                    ));
                };
                let is_web =
                    self.tabs.iter().find(|t| t.id == tid).is_some_and(|t| {
                        t.url.starts_with("http://") || t.url.starts_with("https://")
                    });
                if !is_web {
                    return Some(Ok(json!({
                        "ok": false,
                        "active": false,
                        "error": "Element Zapper is only available on web pages"
                    })));
                }
                let ok = self
                    .tab_webviews
                    .get(&tid)
                    .is_some_and(|wv| webview2_hooks::start_element_zapper(wv, &tid));
                Ok(json!({ "ok": ok, "active": ok }))
            }
            "boost:stop-zapper" => {
                let target_tab_id = args
                    .first()
                    .and_then(|v| {
                        v.get("tabId")
                            .and_then(|t| t.as_str())
                            .or_else(|| v.as_str())
                    })
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .or_else(|| self.active_tab_id.clone());
                if let Some(tid) = target_tab_id {
                    if let Some(wv) = self.tab_webviews.get(&tid) {
                        webview2_hooks::stop_element_zapper(wv, &tid);
                    }
                } else {
                    for (tid, wv) in &self.tab_webviews {
                        webview2_hooks::stop_element_zapper(wv, tid);
                    }
                }
                Ok(json!({ "ok": true, "active": false }))
            }

            // Copy Clean Tracking-Free URL
            "tab:copy-clean-url" => {
                let id = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    obj.get("tabId")
                        .and_then(|v| v.as_str())
                        .map(String::from)
                        .or_else(|| self.active_tab_id.clone())
                } else {
                    args.first()
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .or_else(|| self.active_tab_id.clone())
                };
                let raw_url = id
                    .as_deref()
                    .and_then(|tid| self.tabs.iter().find(|t| t.id == tid))
                    .map(|t| t.url.clone())
                    .unwrap_or_default();
                let mut stripped_any = false;
                let clean = self
                    .shield
                    .lock()
                    .map(|mut s| {
                        let (url, stripped) = s.sanitize_url_with_count(&raw_url);
                        if stripped > 0 {
                            stripped_any = true;
                        }
                        aether_shield::sanitize_copied_url(&url)
                    })
                    .unwrap_or_else(|_| aether_shield::sanitize_copied_url(&raw_url));
                if stripped_any {
                    self.shield_stats_dirty = true;
                    self.mark_coalesced_dirty();
                }
                let ok = if !clean.is_empty() {
                    webview2_hooks::write_text_to_clipboard(&clean)
                } else {
                    false
                };
                Ok(json!({ "ok": ok, "url": clean }))
            }

            // Sensitive Clipboard Write & Match-Conditional Scrub (Vault / TOTP auto-clear)
            "clipboard:write-sensitive" => {
                const MAX_SENSITIVE_CLIPBOARD_BYTES: usize = 64 * 1024;
                let Some(text) = args.first().and_then(|v| v.as_str()) else {
                    return Some(Err("Sensitive clipboard text must be a string".into()));
                };
                if text.is_empty() || text.len() > MAX_SENSITIVE_CLIPBOARD_BYTES {
                    return Some(Err(
                        "Sensitive clipboard text must be non-empty and at most 64KB".into(),
                    ));
                }
                let ok = webview2_hooks::ipc_bridge::write_text_to_clipboard(text);
                Ok(json!({ "ok": ok }))
            }
            "clipboard:clear-if-matches" => {
                const MAX_SENSITIVE_CLIPBOARD_BYTES: usize = 64 * 1024;
                let expected = args.first().and_then(|v| v.as_str()).unwrap_or("");
                let cleared =
                    if expected.is_empty() || expected.len() > MAX_SENSITIVE_CLIPBOARD_BYTES {
                        false
                    } else {
                        webview2_hooks::ipc_bridge::clear_clipboard_if_matches(expected)
                    };
                Ok(json!({ "cleared": cleared }))
            }

            // Named Session Snapshots & Crash Recovery
            "sessions:list" => Ok(json!(self.storage_lock().list_session_snapshots())),
            "sessions:save" => {
                let name = arg_str(args, 0);
                let is_private_ws = self
                    .workspaces
                    .iter()
                    .find(|w| w.id == self.active_workspace_id)
                    .map(|w| w.is_private)
                    .unwrap_or(false);
                if is_private_ws {
                    return Some(Err(
                        "Cannot save session snapshot in a private workspace".into()
                    ));
                }
                let mut saved_tabs = resolve_session_save_tabs(
                    &self.tabs,
                    &self.active_workspace_id,
                    is_private_ws,
                    args.get(1),
                );
                let mut storage = self.storage_lock();
                let forgetful_domains = &storage.settings_ref().shield.forgetful_domains;
                saved_tabs
                    .retain(|t| !super::forgetful::is_url_forgetful(&t.url, forgetful_domains));
                Ok(json!(storage.save_session_snapshot(name, saved_tabs)))
            }
            "sessions:restore" => {
                let id = arg_str(args, 0);
                let (snap_opt, forgetful_domains) = {
                    let storage = self.storage_lock();
                    (
                        storage.get_session_snapshot(&id),
                        storage.settings_ref().shield.forgetful_domains.clone(),
                    )
                };
                if let Some(snap) = snap_opt {
                    let non_private_ws_ids: HashSet<String> = self
                        .workspaces
                        .iter()
                        .filter(|w| !w.is_private)
                        .map(|w| w.id.clone())
                        .collect();
                    let fallback_ws = if non_private_ws_ids.contains(&self.active_workspace_id) {
                        self.active_workspace_id.clone()
                    } else {
                        self.workspaces
                            .iter()
                            .find(|w| !w.is_private)
                            .map(|w| w.id.clone())
                            .unwrap_or_else(|| "ws-default".into())
                    };

                    let mut first_new_id: Option<String> = None;
                    for st in snap.tabs {
                        if super::forgetful::is_url_forgetful(&st.url, &forgetful_domains) {
                            continue;
                        }
                        let target_ws = if non_private_ws_ids.contains(&st.workspace_id) {
                            st.workspace_id
                        } else {
                            fallback_ws.clone()
                        };
                        let valid_group_id = st.group_id.filter(|gid| {
                            self.tab_groups
                                .iter()
                                .any(|g| g.id == *gid && g.workspace_id == target_ws)
                        });
                        let new_id = Uuid::new_v4().to_string();
                        let is_first = first_new_id.is_none();
                        if is_first {
                            first_new_id = Some(new_id.clone());
                        }
                        let hibernated = !is_first && !st.url.starts_with(INTERNAL_PROTOCOL);
                        self.tabs.push(Tab {
                            id: new_id.clone(),
                            url: st.url.clone(),
                            title: st.title,
                            favicon: st.favicon,
                            is_loading: false,
                            can_go_back: false,
                            can_go_forward: false,
                            is_pinned: st.is_pinned,
                            is_muted: st.is_muted,
                            is_audible: false,
                            is_hibernated: hibernated,
                            group_id: valid_group_id,
                            workspace_id: target_ws,
                            memory_kb: 0,
                            cpu_percent: 0.0,
                            last_active_at: now_millis(),
                            is_private: false,
                            zoom_factor: st.zoom_factor,
                            scroll_y: st.scroll_y,
                            blocked_count: Some(0),
                            parent_tab_id: None,
                            island_id: st.island_id,
                            is_suspended: false,
                            media_paused: false,
                            is_pip: false,
                            thumbnail_url: None,
                            pin_tier: "none".into(),
                            essential_container_id: None,
                            folder_id: None,
                            last_touched_at: now_millis(),
                        });
                    }
                    if let Some(first_id) = first_new_id {
                        self.activate_tab(&first_id, window);
                    } else {
                        self.emit_tabs_now();
                    }
                    Ok(json!(true))
                } else {
                    Ok(json!(false))
                }
            }
            "sessions:delete" => Ok(json!(self
                .storage_lock()
                .delete_session_snapshot(&arg_str(args, 0)))),
            "session:restore-crash" => {
                self.unclean_shutdown = false;
                let mut restored = 0usize;
                let existing_urls: HashSet<String> =
                    self.tabs.iter().map(|t| t.url.clone()).collect();
                let non_private_ws_ids: HashSet<String> = self
                    .workspaces
                    .iter()
                    .filter(|w| !w.is_private)
                    .map(|w| w.id.clone())
                    .collect();
                let fallback_ws = if non_private_ws_ids.contains(&self.active_workspace_id) {
                    self.active_workspace_id.clone()
                } else {
                    self.workspaces
                        .iter()
                        .find(|w| !w.is_private)
                        .map(|w| w.id.clone())
                        .unwrap_or_else(|| "ws-default".into())
                };
                let forgetful_domains = self
                    .storage_lock()
                    .settings_ref()
                    .shield
                    .forgetful_domains
                    .clone();
                let to_restore = std::mem::take(&mut self.crash_session_tabs);
                for st in to_restore {
                    if st.url.starts_with(INTERNAL_PROTOCOL)
                        || existing_urls.contains(&st.url)
                        || super::forgetful::is_url_forgetful(&st.url, &forgetful_domains)
                    {
                        continue;
                    }
                    let zoom_factor = if st.zoom_factor.is_finite() {
                        st.zoom_factor.clamp(0.25, 3.0)
                    } else {
                        1.0
                    };
                    let target_ws = if non_private_ws_ids.contains(&st.workspace_id) {
                        st.workspace_id
                    } else {
                        fallback_ws.clone()
                    };
                    let valid_group_id = st.group_id.filter(|gid| {
                        self.tab_groups
                            .iter()
                            .any(|g| g.id == *gid && g.workspace_id == target_ws)
                    });
                    self.tabs.push(Tab {
                        id: Uuid::new_v4().to_string(),
                        url: st.url,
                        title: st.title,
                        favicon: st.favicon,
                        is_loading: false,
                        can_go_back: false,
                        can_go_forward: false,
                        is_pinned: st.is_pinned,
                        is_muted: st.is_muted,
                        is_audible: false,
                        is_hibernated: true,
                        group_id: valid_group_id,
                        workspace_id: target_ws,
                        memory_kb: 0,
                        cpu_percent: 0.0,
                        last_active_at: now_millis(),
                        is_private: false,
                        zoom_factor,
                        scroll_y: st.scroll_y,
                        blocked_count: Some(0),
                        parent_tab_id: None,
                        island_id: st.island_id,
                        is_suspended: false,
                        media_paused: false,
                        is_pip: false,
                        thumbnail_url: None,
                        pin_tier: "none".into(),
                        essential_container_id: None,
                        folder_id: None,
                        last_touched_at: now_millis(),
                    });
                    restored += 1;
                }
                if restored > 0 {
                    self.emit_tabs_now();
                    self.persist_session();
                }
                Ok(json!({ "ok": true, "restoredCount": restored }))
            }
            _ => return None,
        };
        Some(res)
    }

    fn update_settings_from_patch(
        &mut self,
        patch: Option<&Value>,
        window: &Window,
    ) -> Result<Value, String> {
        let explicit_key_patch = patch
            .and_then(|v| v.as_object())
            .and_then(|o| o.get("aiApiKey"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let prev = self.storage_lock().settings();
        let mut current = serde_json::to_value(&prev).unwrap_or(json!({}));
        merge_json_object_patch(&mut current, patch, "BrowserSettings")?;
        let mut next = serde_json::from_value::<BrowserSettings>(current)
            .map_err(|e| format!("Invalid BrowserSettings payload: {e}"))?;
        if explicit_key_patch.is_none() {
            next.ai_api_key = prev.ai_api_key.clone();
        }
        next.resource_limiter = next.resource_limiter.clone().clamped();
        next.tunnel = next.tunnel.clone().sanitized();

        // Validate and apply DoH changes before mutating any other runtime subsystem
        // so an invalid custom DoH URL fails atomically without partial state updates.
        if prev.shield != next.shield
            && (prev.shield.doh_provider != next.shield.doh_provider
                || prev.shield.doh_custom_url != next.shield.doh_custom_url
                || prev.shield.doh_enabled != next.shield.doh_enabled)
        {
            if let Some(ref tunnel) = self.tunnel {
                let is_empty_custom = next
                    .shield
                    .doh_provider
                    .trim()
                    .eq_ignore_ascii_case("custom")
                    && next.shield.doh_custom_url.trim().is_empty();
                if !is_empty_custom {
                    tunnel.update_doh(
                        next.shield.doh_provider.clone(),
                        next.shield.doh_custom_url.clone(),
                    )?;
                }
                tunnel.set_doh_enabled(next.shield.doh_enabled);
            }
        }

        if prev.eco != next.eco {
            self.hibernation_lock().update_policy(next.eco.clone());
            self.block_heavy_media
                .store(next.eco.block_heavy_media, Ordering::Relaxed);
            self.apply_memory_target_all();
            self.apply_eco_throttle_all();
        }
        if prev.shield != next.shield {
            if let Ok(mut sh) = self.shield.write() {
                sh.update_config(next.shield.clone());
            }
            webview2_hooks::resource_filter::set_shield_enabled_hint(next.shield.enabled);
            self.refresh_all_tab_shields();
        }
        let tunnel_changed = prev.tunnel != next.tunnel;
        let shield_or_hw_changed = prev.shield != next.shield
            || prev.eco.hardware_acceleration != next.eco.hardware_acceleration;
        if tunnel_changed {
            if let Some(ref tunnel) = self.tunnel {
                let runtime_cfg = super::ipc_tunnel::to_runtime_config(&next.tunnel);
                tunnel.update_config(runtime_cfg);
                if prev.tunnel.mode != next.tunnel.mode {
                    if let Ok(mode) =
                        super::ipc_tunnel::parse_allowed_tunnel_mode(&next.tunnel.mode)
                    {
                        if let Ok(st) = tunnel.set_mode(mode) {
                            self.set_effective_proxy_port(st.proxy_port);
                        }
                    }
                }
            }
        }
        if prev.resource_limiter != next.resource_limiter {
            self.cpu_limiter_lock().set_limit(
                next.resource_limiter.cpu_limit_enabled,
                next.resource_limiter.cpu_limit_percent,
            );
            self.apply_network_limiter_all(&next.resource_limiter);
        }
        if prev.vault_auto_lock_minutes != next.vault_auto_lock_minutes {
            self.vault_lock()
                .set_auto_lock_minutes(next.vault_auto_lock_minutes);
        }
        let prev_ua = prev.user_agent_preset.clone();
        let next_ua = next.user_agent_preset.clone();
        if explicit_key_patch.as_deref() == Some("") {
            self.storage_lock().clear_unreadable_ai_api_key();
        }
        let ipc_safe = self.save_and_emit_settings(next);
        if shield_or_hw_changed {
            self.sync_tab_env_config_from_settings(&ipc_safe);
        }
        if tunnel_changed {
            let (mode, port) = self.current_tunnel_mode_and_port();
            self.reconcile_tunnel_tab_migration(mode, port, window);
        }

        if prev.shortcut_overrides != ipc_safe.shortcut_overrides
            || prev.language != ipc_safe.language
        {
            self.runtime
                .sync_shortcuts_and_locale(&ipc_safe.shortcut_overrides, &ipc_safe.language);
        }

        let theme_changed = theme_or_schedule_changed(&prev, &ipc_safe);
        let mica_changed = prev.mica_backdrop != ipc_safe.mica_backdrop;
        if theme_changed || mica_changed {
            for (tid, wv) in &self.tab_webviews {
                let ws_id = self
                    .tabs
                    .iter()
                    .find(|t| &t.id == tid)
                    .map(|t| t.workspace_id.as_str())
                    .unwrap_or(self.active_workspace_id.as_str());
                let effective = self.effective_theme_for_workspace(ws_id);
                webview2_hooks::set_preferred_color_scheme(wv, &effective);
            }
            let active_effective = self.effective_theme_for_workspace(&self.active_workspace_id);
            if let Some(ref swv) = self.sidebar_webview {
                webview2_hooks::set_preferred_color_scheme(swv, &active_effective);
            }
            if let Some(ref chrome_wv) = self.chrome_webview {
                crate::compositor::apply_window_mica_policy(
                    window,
                    &**chrome_wv,
                    &active_effective,
                    ipc_safe.mica_backdrop,
                );
            }
            if theme_changed {
                self.last_applied_chrome_theme = active_effective.clone();
                if let Some(window_id) = self.window_id {
                    let _ = self.proxy.send_event(UserEvent::ThemeChanged {
                        window_id,
                        theme: active_effective,
                    });
                }
            }
        }
        if next_ua != prev_ua {
            for wv in self.tab_webviews.values() {
                webview2_hooks::apply_user_agent_preset(wv, &next_ua);
            }
        }
        if prev.global_launcher_enabled != ipc_safe.global_launcher_enabled {
            crate::window_subclass::sync_global_launcher_hotkey(
                window,
                ipc_safe.global_launcher_enabled,
            );
        }
        self.sync_download_settings();
        Ok(json!(ipc_safe))
    }

    pub(crate) fn on_zapper_element_selected(
        &mut self,
        tab_id: &str,
        selector: String,
        stopped: bool,
    ) {
        let origin = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .and_then(|t| url::Url::parse(&t.url).ok())
            .filter(|u| matches!(u.scheme(), "http" | "https"))
            .map(|u| u.origin().ascii_serialization())
            .unwrap_or_default();

        if !selector.is_empty() && !origin.is_empty() {
            let existing = self.storage_lock().list_boost_configs().remove(&origin);
            if let Some((cfg, clean_sel, effective_css)) =
                append_zapper_selector_to_boost(&origin, existing, &selector)
            {
                if let Ok(mut map) = self.boost_css_map.lock() {
                    if effective_css.trim().is_empty() {
                        map.remove(&origin);
                    } else {
                        map.insert(origin.clone(), effective_css.clone());
                    }
                }
                for tab in &self.tabs {
                    if let Ok(parsed) = url::Url::parse(&tab.url) {
                        if parsed.origin().ascii_serialization() == origin {
                            if let Some(wv) = self.tab_webviews.get(&tab.id) {
                                webview2_hooks::apply_site_boost_css(wv, &effective_css);
                            }
                        }
                    }
                }
                let _ = self
                    .storage_lock()
                    .save_boost_config(origin.clone(), cfg.clone());
                self.emit(
                    "event:zapper-selected",
                    json!({
                        "tabId": tab_id,
                        "origin": origin,
                        "selector": clean_sel,
                        "stopped": stopped,
                        "config": cfg,
                    }),
                );
                return;
            }
        }
        if stopped {
            self.emit(
                "event:zapper-selected",
                json!({
                    "tabId": tab_id,
                    "origin": origin,
                    "selector": "",
                    "stopped": true,
                }),
            );
        }
    }

    pub(super) fn resolve_download_dir(&self) -> PathBuf {
        let storage = self.storage_lock();
        let configured = storage.settings_ref().download_directory.trim();
        if !configured.is_empty() {
            return PathBuf::from(configured);
        }
        dirs::download_dir().unwrap_or_else(|| PathBuf::from("."))
    }

    pub(super) fn sync_download_settings(&self) {
        let ask_where_to_save = self.storage_lock().settings_ref().ask_where_to_save;
        let dir = self.resolve_download_dir();
        if let Ok(mut g) = self.download_settings.lock() {
            g.download_dir = dir;
            g.ask_where_to_save = ask_where_to_save;
        }
    }

    /// Marks session state dirty; flushed after `SESSION_SAVE_DEBOUNCE` (~2s) and on shutdown.
    pub fn persist_session(&mut self) {
        if self.is_secondary_window {
            return;
        }
        self.session_dirty = true;
        self.mark_coalesced_dirty();
    }

    pub fn persist_session_now(&mut self) {
        if self.is_secondary_window {
            self.session_dirty = false;
            return;
        }
        self.session_dirty = false;
        self.last_session_persist = Instant::now();
        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();
        let session = build_session_data(self, &[self], &forgetful_domains, 20);
        self.storage_lock().save_session(session);
    }
}

pub(super) struct SessionBuildInput<'a> {
    pub active_workspace_id: &'a str,
    pub active_tab_id: Option<&'a str>,
    pub split_view: &'a SplitViewState,
    pub workspaces: &'a [Workspace],
    pub tab_groups: &'a [TabGroup],
    pub primary_closed_tabs: &'a [ClosedTabEntry],
    pub primary_tabs: &'a [Tab],
    pub window_tab_lists: &'a [&'a [Tab]],
    pub forgetful_domains: &'a [String],
    pub closed_limit: usize,
}

pub(super) fn build_session_data_from_parts(input: SessionBuildInput<'_>) -> SessionData {
    let active_is_private_or_forgetful = input
        .active_tab_id
        .and_then(|id| input.primary_tabs.iter().find(|t| t.id == id))
        .map(|t| {
            t.is_private || super::forgetful::is_url_forgetful(&t.url, input.forgetful_domains)
        })
        .unwrap_or(false);

    let closed_tabs: Vec<Tab> = input
        .primary_closed_tabs
        .iter()
        .filter(|c| !super::forgetful::is_url_forgetful(&c.url, input.forgetful_domains))
        .take(input.closed_limit)
        .map(|c| Tab {
            id: Uuid::new_v4().to_string(),
            url: c.url.clone(),
            title: c.title.clone(),
            favicon: c.favicon.clone(),
            is_loading: false,
            can_go_back: false,
            can_go_forward: false,
            is_pinned: c.is_pinned,
            is_muted: false,
            is_audible: false,
            is_hibernated: true,
            group_id: c.group_id.clone(),
            workspace_id: c.workspace_id.clone(),
            memory_kb: 0,
            cpu_percent: 0.0,
            last_active_at: c.closed_at,
            is_private: false,
            zoom_factor: 1.0,
            scroll_y: None,
            blocked_count: None,
            parent_tab_id: None,
            island_id: None,
            is_suspended: false,
            media_paused: false,
            is_pip: false,
            thumbnail_url: None,
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: c.closed_at,
        })
        .collect();

    let mut saved_tabs: Vec<SavedTab> = Vec::new();
    for tabs in input.window_tab_lists {
        for t in *tabs {
            if !t.is_private && !super::forgetful::is_url_forgetful(&t.url, input.forgetful_domains)
            {
                saved_tabs.push(SavedTab {
                    id: t.id.clone(),
                    url: t.url.clone(),
                    title: t.title.clone(),
                    favicon: t.favicon.clone(),
                    is_pinned: t.is_pinned,
                    is_muted: t.is_muted,
                    group_id: t.group_id.clone(),
                    workspace_id: t.workspace_id.clone(),
                    zoom_factor: t.zoom_factor,
                    scroll_y: t.scroll_y,
                    island_id: t.island_id.clone(),
                });
            }
        }
    }

    SessionData {
        version: 2,
        saved_at: now_millis(),
        active_workspace_id: input.active_workspace_id.to_string(),
        active_tab_id: if active_is_private_or_forgetful {
            None
        } else {
            input.active_tab_id.map(str::to_string)
        },
        split_view: input.split_view.clone(),
        workspaces: input.workspaces.to_vec(),
        tab_groups: input.tab_groups.to_vec(),
        tabs: saved_tabs,
        closed_tabs,
        unclean_shutdown: true,
    }
}

pub(super) fn build_session_data(
    primary: &BrowserEngine,
    engines: &[&BrowserEngine],
    forgetful_domains: &[String],
    closed_limit: usize,
) -> SessionData {
    let window_tab_lists: Vec<&[Tab]> = engines.iter().map(|e| e.tabs.as_slice()).collect();
    build_session_data_from_parts(SessionBuildInput {
        active_workspace_id: &primary.active_workspace_id,
        active_tab_id: primary.active_tab_id.as_deref(),
        split_view: &primary.split_view,
        workspaces: &primary.workspaces,
        tab_groups: &primary.tab_groups,
        primary_closed_tabs: &primary.closed_tabs,
        primary_tabs: &primary.tabs,
        window_tab_lists: &window_tab_lists,
        forgetful_domains,
        closed_limit,
    })
}

/// Returns `true` when `theme` or any `theme_schedule_*` field changed between `prev` and `next`.
pub(crate) fn theme_or_schedule_changed(prev: &BrowserSettings, next: &BrowserSettings) -> bool {
    prev.theme != next.theme
        || prev.theme_schedule_enabled != next.theme_schedule_enabled
        || prev.theme_schedule_light_start != next.theme_schedule_light_start
        || prev.theme_schedule_dark_start != next.theme_schedule_dark_start
        || prev.theme_schedule_light_theme != next.theme_schedule_light_theme
        || prev.theme_schedule_dark_theme != next.theme_schedule_dark_theme
}

#[cfg(test)]
mod tests {
    use super::{is_canonical_file_within_roots, validate_bookmark_url, validate_http_https_url};
    use std::path::PathBuf;

    #[test]
    fn validate_bookmark_url_allows_http_https_aether_and_rejects_xss_schemes() {
        assert_eq!(
            validate_bookmark_url("  https://rust-lang.org/learn  ").unwrap(),
            "https://rust-lang.org/learn"
        );
        assert_eq!(
            validate_bookmark_url("http://localhost:3000/").unwrap(),
            "http://localhost:3000/"
        );
        assert_eq!(
            validate_bookmark_url("aether://settings").unwrap(),
            "aether://settings"
        );

        assert!(validate_bookmark_url("").is_err());
        assert!(validate_bookmark_url("javascript:alert(1)").is_err());
        assert!(validate_bookmark_url("data:text/html,<script>alert(1)</script>").is_err());
        assert!(validate_bookmark_url("vbscript:msgbox(1)").is_err());
        assert!(validate_bookmark_url("file:///C:/Windows/System32").is_err());
        assert!(validate_bookmark_url("not a url").is_err());

        assert!(validate_http_https_url("https://example.com").is_ok());
        assert!(validate_http_https_url("aether://settings").is_err());
        assert!(validate_http_https_url("javascript:alert(1)").is_err());
    }

    #[test]
    fn canonical_file_containment_rejects_sibling_prefix_and_outside_files() {
        let base = std::env::temp_dir().join(format!(
            "aether-root-contain-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let root_ok = base.join("downloads");
        let root_sibling = base.join("downloads_evil");
        std::fs::create_dir_all(&root_ok).unwrap();
        std::fs::create_dir_all(&root_sibling).unwrap();

        let good_file = root_ok.join("report.pdf");
        let sibling_file = root_sibling.join("secret.txt");
        std::fs::write(&good_file, b"ok").unwrap();
        std::fs::write(&sibling_file, b"nope").unwrap();

        let canon_good = good_file.canonicalize().unwrap();
        let canon_sibling = sibling_file.canonicalize().unwrap();
        let roots: Vec<PathBuf> = vec![root_ok.clone()];

        assert!(is_canonical_file_within_roots(&canon_good, &roots));
        assert!(!is_canonical_file_within_roots(&canon_sibling, &roots));
        assert!(!is_canonical_file_within_roots(
            &root_ok.canonicalize().unwrap(),
            &roots
        ));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn deleted_download_ids_prevent_late_callback_resurrection() {
        let id = format!("dl-test-{}", uuid::Uuid::new_v4());
        assert!(!super::is_download_deleted(&id));
        super::mark_downloads_deleted([id.clone()]);
        assert!(super::is_download_deleted(&id));
    }

    #[test]
    fn sanitize_boost_css_blocks_obfuscated_imports_urls_and_preserves_content_strings() {
        // Comments & \xx CSS hex escapes must not bypass expression() / -moz-binding
        let obfuscated = r#"
            div { width: exp/*comment*/ression(alert(1)); }
            span { width: \65\78pression(alert(2)); }
            p { behavior: url(https://evil.test/x.htc); -moz-\62inding: url(//evil.test/b.xml); }
        "#;
        let out_obf = super::sanitize_boost_css(obfuscated);
        let lower_obf = out_obf.to_ascii_lowercase();
        assert!(!lower_obf.contains("expression("));
        assert!(!lower_obf.contains("behavior:"));
        assert!(!lower_obf.contains("-moz-binding"));
        assert!(!lower_obf.contains("evil.test"));

        // Multiline @import and external url(http/https/protocol-relative) must be stripped
        let multiline_import = "@im/*x*/port\n  url(\n  \"https://evil.example/a.css\"\n);\nbody { color: #fff; background: url(\"https://tracker.example/px.png\"); mask: url(//cdn.evil/m.png); clip-path: url(#safe-clip); }";
        let out_imp = super::sanitize_boost_css(multiline_import);
        assert!(!out_imp.to_ascii_lowercase().contains("@import"));
        assert!(!out_imp.contains("evil.example"));
        assert!(!out_imp.contains("tracker.example"));
        assert!(!out_imp.contains("cdn.evil"));
        assert!(out_imp.contains("color: #fff;"));
        assert!(out_imp.contains("url(#safe-clip)"));

        // Quoted content: "..." strings (including tags / unicode escapes) must remain intact
        let quoted = r#".badge::before { content: "<tag> \2022 @import url(https://ok)"; color: red; }</style>"#;
        let out_q = super::sanitize_boost_css(quoted);
        assert!(out_q.contains(r#"content: "<tag> \2022 @import url(https://ok)";"#));
        assert!(!out_q.to_ascii_lowercase().contains("</style>"));
    }

    #[test]
    fn select_safe_trim_pids_excludes_host_chrome_gpu_and_active_tabs() {
        use super::select_safe_trim_pids;
        use aether_core::models::ProcessMetric;
        use aether_core::telemetry::ProcessRole;
        use std::collections::HashMap;

        let host_pid = 1000;
        let mut roles = HashMap::new();
        roles.insert(host_pid, ProcessRole::Browser);
        roles.insert(1001, ProcessRole::Browser); // Chrome UI browser
        roles.insert(1002, ProcessRole::Renderer); // Chrome UI renderer
        roles.insert(1003, ProcessRole::Gpu); // GPU
        roles.insert(1004, ProcessRole::Utility); // Network utility
        roles.insert(2001, ProcessRole::Renderer); // Active tab renderer
        roles.insert(2002, ProcessRole::Renderer); // Split-visible tab renderer
        roles.insert(2003, ProcessRole::Renderer); // Background tab renderer
        roles.insert(2004, ProcessRole::Renderer); // Suspended background tab renderer

        let mut tab_map = HashMap::new();
        tab_map.insert(2001, ("tab-active".into(), "Active".into()));
        tab_map.insert(2002, ("tab-split".into(), "Split".into()));
        tab_map.insert(2003, ("tab-bg".into(), "Background".into()));
        tab_map.insert(2004, ("tab-susp".into(), "Suspended".into()));

        let metrics_processes = vec![
            ProcessMetric {
                pid: 2005,
                name: "msedgewebview2.exe".into(),
                proc_type: "Renderer".into(),
                memory_kb: 50_000,
                cpu_percent: 0.1,
                tab_id: Some("tab-bg-2".into()),
                tab_title: Some("BG 2".into()),
            },
            ProcessMetric {
                pid: 1003,
                name: "msedgewebview2.exe".into(),
                proc_type: "GPU".into(),
                memory_kb: 80_000,
                cpu_percent: 1.0,
                tab_id: None,
                tab_title: None,
            },
        ];

        let chrome_pids = vec![(1001, "browser".into()), (1002, "renderer".into())];
        let visible = vec!["tab-active".to_string(), "tab-split".to_string()];

        let mut pids = select_safe_trim_pids(
            &roles,
            &tab_map,
            &metrics_processes,
            &visible,
            Some("tab-active"),
            &chrome_pids,
            host_pid,
        );
        pids.sort_unstable();
        assert_eq!(pids, vec![2003, 2004, 2005]);
    }

    #[test]
    fn zapper_selector_sanitizes_and_compiles_display_none_boost_css() {
        use super::{append_zapper_selector_to_boost, compile_boost_css, sanitize_boost_selector};
        use aether_core::models::SiteBoostConfig;

        assert_eq!(sanitize_boost_selector("  .ad-banner  "), ".ad-banner");
        assert!(sanitize_boost_selector(".evil { color: red; }").is_empty());
        assert!(sanitize_boost_selector("@import url(https://evil.test)").is_empty());
        assert!(sanitize_boost_selector("</style><script>").is_empty());

        let (cfg, sel, css) = append_zapper_selector_to_boost(
            "https://example.com",
            Some(SiteBoostConfig {
                host: "https://example.com".into(),
                enabled: false,
                font_family: Some("Inter, sans-serif".into()),
                ..Default::default()
            }),
            "#cookie-wall",
        )
        .expect("valid zapper selector compiles");
        assert!(cfg.enabled);
        assert_eq!(sel, "#cookie-wall");
        assert_eq!(cfg.hidden_selectors, vec!["#cookie-wall".to_string()]);
        assert!(css.contains("#cookie-wall { display: none !important; }"));
        assert!(css.contains("font-family: Inter, sans-serif !important;"));

        // Duplicate selector is not added twice
        let (cfg2, _, _) =
            append_zapper_selector_to_boost("https://example.com", Some(cfg), "#cookie-wall")
                .unwrap();
        assert_eq!(cfg2.hidden_selectors.len(), 1);
        assert!(!compile_boost_css(&cfg2, None).is_empty());
    }
}
