//! Resilient JSON extraction and truncated-payload recovery for Aether Work LLM replies.

use serde_json::{json, Value};

const MAX_CANVAS_ROWS: usize = 24;

pub(super) fn extract_json_object_slice(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let body = if let Some(start_fence) = trimmed.find("```") {
        let after_open = &trimmed[start_fence + 3..];
        let after_lang = after_open
            .strip_prefix("json")
            .or_else(|| after_open.strip_prefix("JSON"))
            .unwrap_or(after_open);
        after_lang
            .find("```")
            .map(|end_fence| after_lang[..end_fence].trim())
            .unwrap_or(trimmed)
    } else {
        trimmed
    };
    let start = body.find('{')?;
    let end = body.rfind('}')?;
    (end >= start).then_some(&body[start..=end])
}

pub(super) fn strip_trailing_json_commas(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut in_str = false;
    let mut escaped = false;
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if in_str {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            in_str = true;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && matches!(chars[j], '}' | ']') {
                i += 1;
                continue;
            }
        }
        out.push(ch);
        i += 1;
    }
    out
}

fn find_json_key_value_start(src: &str, key: &str) -> Option<usize> {
    let needle = format!("\"{key}\"");
    let mut pos = 0usize;
    while let Some(rel) = src[pos..].find(&needle) {
        let after_key = pos + rel + needle.len();
        let rest = &src[after_key..];
        let ws_len = rest.len() - rest.trim_start().len();
        let after_ws = &rest[ws_len..];
        if let Some(after_colon) = after_ws.strip_prefix(':') {
            let val_ws_len = after_colon.len() - after_colon.trim_start().len();
            return Some(after_key + ws_len + 1 + val_ws_len);
        }
        pos = after_key;
    }
    None
}

fn extract_balanced_json_span(src: &str, start: usize, open: char, close: char) -> Option<&str> {
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escaped = false;
    for (offset, ch) in src[start..].char_indices() {
        if in_str {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        if ch == '"' {
            in_str = true;
        } else if ch == open {
            depth += 1;
        } else if ch == close {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                let end = start + offset + ch.len_utf8();
                return Some(&src[start..end]);
            }
        }
    }
    None
}

fn extract_json_string_literal(src: &str, start: usize) -> Option<String> {
    let bytes = src.as_bytes();
    if bytes.get(start) != Some(&b'"') {
        return None;
    }
    let mut escaped = false;
    for (offset, ch) in src[start + 1..].char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            let end = start + 1 + offset + 1;
            return serde_json::from_str::<String>(&src[start..end]).ok();
        }
    }
    None
}

pub(super) fn recover_truncated_work_json(raw: &str) -> Option<Value> {
    let trimmed = raw.trim();
    let body = if let Some(start_fence) = trimmed.find("```") {
        let after_open = &trimmed[start_fence + 3..];
        let after_lang = after_open
            .strip_prefix("json")
            .or_else(|| after_open.strip_prefix("JSON"))
            .unwrap_or(after_open);
        after_lang
            .find("```")
            .map(|end_fence| after_lang[..end_fence].trim())
            .unwrap_or(after_lang.trim())
    } else {
        trimmed
    };
    let obj_start = body.find('{')?;
    let slice = &body[obj_start..];

    let title = find_json_key_value_start(slice, "title")
        .and_then(|s| extract_json_string_literal(slice, s))
        .unwrap_or_default();

    let cols_start = find_json_key_value_start(slice, "columns")?;
    if !slice[cols_start..].starts_with('[') {
        return None;
    }
    let cols_span = extract_balanced_json_span(slice, cols_start, '[', ']')?;
    let columns: Value = serde_json::from_str(&strip_trailing_json_commas(cols_span)).ok()?;
    if columns.as_array().is_none_or(|arr| arr.is_empty()) {
        return None;
    }

    let rows_start = find_json_key_value_start(slice, "rows")?;
    if !slice[rows_start..].starts_with('[') {
        return None;
    }
    let mut recovered_rows = Vec::new();
    let mut cursor = rows_start + 1;
    let bytes = slice.as_bytes();
    while cursor < bytes.len() && recovered_rows.len() < MAX_CANVAS_ROWS {
        while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'\t' | b'\r' | b'\n' | b',') {
            cursor += 1;
        }
        if cursor >= bytes.len() || bytes[cursor] != b'{' {
            break;
        }
        let Some(row_span) = extract_balanced_json_span(slice, cursor, '{', '}') else {
            break;
        };
        if let Ok(row_val) = serde_json::from_str::<Value>(&strip_trailing_json_commas(row_span)) {
            if row_val.is_object() {
                recovered_rows.push(row_val);
            }
        }
        cursor += row_span.len();
    }

    if recovered_rows.is_empty() {
        return None;
    }
    Some(json!({
        "title": title,
        "columns": columns,
        "rows": recovered_rows,
    }))
}

pub(super) fn parse_or_recover_work_json(raw: &str) -> Option<Value> {
    if let Some(json_slice) = extract_json_object_slice(raw) {
        if let Ok(parsed) = serde_json::from_str::<Value>(json_slice) {
            if parsed.is_object() {
                return Some(parsed);
            }
        }
        let cleaned = strip_trailing_json_commas(json_slice);
        if let Ok(parsed) = serde_json::from_str::<Value>(&cleaned) {
            if parsed.is_object() {
                return Some(parsed);
            }
        }
    }
    recover_truncated_work_json(raw)
}
