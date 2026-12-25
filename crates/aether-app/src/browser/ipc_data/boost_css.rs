//! Pure CSS sanitization, selector/font filtering, and Site Boost compilation helpers.

use aether_core::models::SiteBoostConfig;
use serde_json::Value;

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

/// Advances `i` past a quoted CSS string starting at `bytes[i]` (`"` or `'`), respecting `\` escapes
/// and terminating at unescaped newlines (`\n`, `\r`, `\f`, CSS `<bad-string-token>`) without ever
/// stopping inside a multi-byte UTF-8 sequence.
fn find_quoted_string_end(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            i = (i + 1).min(bytes.len());
            if i < bytes.len() {
                if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
                    i += 2;
                    continue;
                }
                i += 1;
                while i < bytes.len() && (bytes[i] & 0xC0) == 0x80 {
                    i += 1;
                }
            }
            continue;
        }
        if b == quote || b == b'\n' || b == b'\r' || b == 0x0C {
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
pub(in crate::browser) fn sanitize_boost_css(raw: &str) -> String {
    let mut s: String = raw
        .chars()
        .filter_map(|c| {
            if c == '\x0c' {
                Some('\n')
            } else if !c.is_control() || c == '\n' || c == '\r' || c == '\t' {
                Some(c)
            } else {
                None
            }
        })
        .collect();

    fn strip_style_tags_once(input: &str) -> (String, bool) {
        let bytes = input.as_bytes();
        let lower = input.to_ascii_lowercase();
        let mut out = String::with_capacity(input.len());
        let mut pos = 0usize;
        let mut changed = false;
        while pos < bytes.len() {
            let rest_lower = &lower.as_bytes()[pos..];
            if rest_lower.starts_with(b"</style") || rest_lower.starts_with(b"<style") {
                let tag_len = if rest_lower.starts_with(b"</style") {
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
            if lower.as_bytes()[pos..].starts_with(b"@import") {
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

    fn is_safe_data_image_uri(compact_lower: &str) -> bool {
        let Some(rest) = compact_lower.strip_prefix("data:") else {
            return false;
        };
        ["image/png", "image/jpeg", "image/webp", "image/gif"]
            .iter()
            .any(|mime| {
                rest.strip_prefix(mime)
                    .is_some_and(|after| after.starts_with(';') || after.starts_with(','))
            })
    }

    fn is_dangerous_css_url(inner: &str) -> bool {
        let trimmed = inner.trim();
        let unquoted = if let Some(first) = trimmed.as_bytes().first().copied() {
            if first == b'"' || first == b'\'' {
                let rest = &trimmed[1..];
                rest.strip_suffix(first as char).unwrap_or(rest)
            } else {
                trimmed
            }
        } else {
            trimmed
        };
        let decoded = decode_css_escapes_str(unquoted);
        let compact: String = decoded
            .trim()
            .chars()
            .filter(|c| !c.is_ascii_whitespace() && !c.is_control())
            .map(|c| if c == '\\' { '/' } else { c })
            .collect::<String>()
            .to_ascii_lowercase();
        if compact.starts_with("data:") {
            return !is_safe_data_image_uri(&compact);
        }
        if compact.starts_with("//") {
            return true;
        }
        let before_delim = compact.split(['/', '?', '#']).next().unwrap_or(&compact);
        before_delim.contains(':')
    }

    fn image_set_contains_dangerous_source(inner: &str) -> bool {
        let bytes = inner.as_bytes();
        let lower = inner.to_ascii_lowercase();
        let lower_bytes = lower.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'"' || b == b'\'' {
                let end = find_quoted_string_end(bytes, i);
                if is_dangerous_css_url(&inner[i..end]) {
                    return true;
                }
                i = end;
                continue;
            }
            let is_ident_start = i == 0
                || (!bytes[i - 1].is_ascii_alphanumeric()
                    && bytes[i - 1] != b'-'
                    && bytes[i - 1] != b'_');
            let rest = &lower_bytes[i..];
            let nested_fn = if !is_ident_start {
                None
            } else if rest.starts_with(b"url") || rest.starts_with(b"src") {
                Some((3usize, false))
            } else if rest.starts_with(b"-webkit-image-set") {
                Some((17usize, true))
            } else if rest.starts_with(b"image-set") {
                Some((9usize, true))
            } else if rest.starts_with(b"image") {
                Some((5usize, true))
            } else {
                None
            };
            if let Some((kw_len, is_nested_set)) = nested_fn {
                let mut open = i + kw_len;
                while open < bytes.len() && bytes[open].is_ascii_whitespace() {
                    open += 1;
                }
                if bytes.get(open) == Some(&b'(') {
                    let mut depth = 1usize;
                    let mut cursor = open + 1;
                    while cursor < bytes.len() && depth > 0 {
                        let cb = bytes[cursor];
                        if cb == b'"' || cb == b'\'' {
                            cursor = find_quoted_string_end(bytes, cursor);
                            continue;
                        }
                        if cb == b'(' {
                            depth += 1;
                        } else if cb == b')' {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        cursor += 1;
                    }
                    let arg = &inner[open + 1..cursor];
                    let is_bad = if is_nested_set {
                        image_set_contains_dangerous_source(arg)
                    } else {
                        is_dangerous_css_url(arg)
                    };
                    if is_bad {
                        return true;
                    }
                    i = if bytes.get(cursor) == Some(&b')') {
                        cursor + 1
                    } else {
                        cursor
                    };
                    continue;
                }
            }
            if !b.is_ascii_whitespace() && !matches!(b, b',' | b'(' | b')') {
                let tok_start = i;
                while i < bytes.len()
                    && !bytes[i].is_ascii_whitespace()
                    && !matches!(bytes[i], b',' | b'"' | b'\'' | b'(' | b')')
                {
                    let ch_len = inner[i..].chars().next().map(char::len_utf8).unwrap_or(1);
                    i += ch_len;
                }
                if i > tok_start {
                    if is_dangerous_css_url(&inner[tok_start..i]) {
                        return true;
                    }
                    continue;
                }
            }
            let ch_len = inner[i..].chars().next().map(char::len_utf8).unwrap_or(1);
            i += ch_len;
        }
        false
    }

    fn strip_image_set_external_once(input: &str) -> (String, bool) {
        let bytes = input.as_bytes();
        let lower = input.to_ascii_lowercase();
        let lower_bytes = lower.as_bytes();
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
            let rest = &lower_bytes[pos..];
            let matched_len = if !is_ident_start {
                None
            } else if rest.starts_with(b"-webkit-image-set") {
                Some(17)
            } else if rest.starts_with(b"image-set") {
                Some(9)
            } else if rest.starts_with(b"image") {
                Some(5)
            } else {
                None
            };
            if let Some(kw_len) = matched_len {
                let mut open = pos + kw_len;
                while open < bytes.len() && bytes[open].is_ascii_whitespace() {
                    open += 1;
                }
                if bytes.get(open) == Some(&b'(') {
                    let mut depth = 1usize;
                    let mut cursor = open + 1;
                    while cursor < bytes.len() && depth > 0 {
                        let cb = bytes[cursor];
                        if cb == b'"' || cb == b'\'' {
                            cursor = find_quoted_string_end(bytes, cursor);
                            continue;
                        }
                        if cb == b'(' {
                            depth += 1;
                        } else if cb == b')' {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        cursor += 1;
                    }
                    let inner = &input[open + 1..cursor];
                    let end = if bytes.get(cursor) == Some(&b')') {
                        cursor + 1
                    } else {
                        cursor
                    };
                    if image_set_contains_dangerous_source(inner) {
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

    fn strip_external_urls_once(input: &str) -> (String, bool) {
        let bytes = input.as_bytes();
        let lower = input.to_ascii_lowercase();
        let lower_bytes = lower.as_bytes();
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
            let rest = &lower_bytes[pos..];
            let matched_kw = if !is_ident_start {
                None
            } else if rest.starts_with(b"url") || rest.starts_with(b"src") {
                Some(3usize)
            } else {
                None
            };
            if let Some(kw_len) = matched_kw {
                let mut open = pos + kw_len;
                while open < bytes.len() && bytes[open].is_ascii_whitespace() {
                    open += 1;
                }
                if bytes.get(open) == Some(&b'(') {
                    let mut depth = 1usize;
                    let mut cursor = open + 1;
                    while cursor < bytes.len() && depth > 0 {
                        let cb = bytes[cursor];
                        if cb == b'"' || cb == b'\'' {
                            cursor = find_quoted_string_end(bytes, cursor);
                            continue;
                        }
                        if cb == b'(' {
                            depth += 1;
                        } else if cb == b')' {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        cursor += 1;
                    }
                    let inner = &input[open + 1..cursor];
                    let end = if bytes.get(cursor) == Some(&b')') {
                        cursor + 1
                    } else {
                        cursor
                    };
                    if is_dangerous_css_url(inner) || image_set_contains_dangerous_source(inner) {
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
        let kw_bytes = keyword_lower.as_bytes();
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
            if bytes[pos..].starts_with(kw_bytes) {
                let mut end = pos + kw_bytes.len();
                while end < bytes.len() && bytes[end].is_ascii_whitespace() {
                    end += 1;
                }
                if bytes.get(end) == Some(&delim) {
                    pos = end + 1;
                    changed = true;
                    continue;
                } else if delim_optional {
                    pos += kw_bytes.len();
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
        let (next, c_img_set) = strip_image_set_external_once(&next);
        any_changed |= c_img_set;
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

/// Sanitizes a single Element Zapper CSS selector against injection tokens,
/// decoding CSS backslash/hex escapes before checking dangerous syntax.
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
    let decoded = decode_css_escapes_str(trimmed);
    // Reject NUL/invalid surrogate escapes that decoded into U+FFFD when absent from raw input.
    if !trimmed.contains('\u{FFFD}') && decoded.contains('\u{FFFD}') {
        return String::new();
    }
    if decoded.chars().any(|c| {
        let cp = c as u32;
        cp < 0x20 || cp == 0x7F
    }) {
        return String::new();
    }
    for candidate in [trimmed, decoded.as_str()] {
        if candidate.contains(['{', '}', ';', '<', '>'])
            || candidate.contains("/*")
            || candidate.contains("*/")
        {
            return String::new();
        }
        let lower = candidate.to_ascii_lowercase();
        let compact: String = lower.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        if lower.contains("@import")
            || compact.contains("@import")
            || compact.contains("url(")
            || compact.contains("src(")
            || compact.contains("image(")
            || compact.contains("image-set(")
            || compact.contains("expression(")
            || compact.contains("javascript:")
            || compact.contains("vbscript:")
        {
            return String::new();
        }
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

#[cfg(test)]
mod tests {
    use super::{sanitize_boost_css, sanitize_boost_selector};

    #[test]
    fn sanitize_boost_css_blocks_image_set_and_non_safe_data_uris() {
        assert!(!sanitize_boost_css(
            "body { background: image-set(\"https://evil.example/px.png\" 1x, url(https://evil.example/2.png) 2x); }"
        )
        .contains("evil.example"));
        assert!(!sanitize_boost_css(
            "body { background: -webkit-image-set('data:text/css,body{}' 1x); }"
        )
        .contains("data:text/css"));
        assert!(
            !sanitize_boost_css("body { background: url(data:image/svg+xml,<svg/>); }")
                .contains("svg+xml")
        );
        assert!(
            !sanitize_boost_css("body { background: url(data:text/plain;base64,AAAA); }")
                .contains("data:text/plain")
        );
        assert!(sanitize_boost_css(
            "body { background: url(data:image/png;base64,iVBORw0KGgo=); }"
        )
        .contains("data:image/png;base64,iVBORw0KGgo="));
        assert!(
            sanitize_boost_css("body { background: url(data:image/webp;base64,AA==); }")
                .contains("data:image/webp")
        );
        assert!(sanitize_boost_css(
            "body { background: image-set(\"data:image/gif;base64,AA==\" 1x); }"
        )
        .contains("data:image/gif"));
    }

    #[test]
    fn sanitize_boost_css_handles_multibyte_utf8_in_image_set_without_panic() {
        // Turkish (ğüşöçıİ), accented (é), emoji, and CJK inside image-set / -webkit-image-set
        let safe_tr =
            "body { background: image-set(\"data:image/png;base64,AA==\" type(\"image/png\") /* ğüşöçıİ */ 1x); }";
        assert!(sanitize_boost_css(safe_tr).contains("data:image/png"));

        let unquoted_utf8 =
            "body { background: image-set(ğüşöçıİ é 🚀 日本語 \"data:image/png;base64,AA==\" 1x); }";
        assert!(sanitize_boost_css(unquoted_utf8).contains("data:image/png"));

        let webkit_utf8_evil =
            "body { background: -webkit-image-set(ğüşöçıİ é 🚀 日本語 url(https://evil.example/tr.png) 1x); }";
        assert!(!sanitize_boost_css(webkit_utf8_evil).contains("evil.example"));

        let image_set_utf8_quoted_evil =
            "body { background: image-set(日本語 \"https://evil.example/é🚀ğüşöçıİ.png\" 2x); }";
        assert!(!sanitize_boost_css(image_set_utf8_quoted_evil).contains("evil.example"));

        let escaped_utf8_quote =
            "body { background: image-set(\"data:image/png;base64,AA==\\ğ\" 1x); }";
        let _ = sanitize_boost_css(escaped_utf8_quote);
    }

    #[test]
    fn sanitize_boost_css_blocks_css_image_and_src_functions() {
        assert!(!sanitize_boost_css(
            "body { background: image(ltr \"https://evil.example/bg.png\", #111); }"
        )
        .contains("evil.example"));
        assert!(!sanitize_boost_css(
            "body { background: image(url(https://evil.example/nested.png), black); }"
        )
        .contains("evil.example"));
        assert!(
            !sanitize_boost_css("body { background: image('data:image/svg+xml,<svg/>'); }")
                .contains("svg+xml")
        );
        assert!(sanitize_boost_css(
            "body { background: image(\"data:image/png;base64,AA==\", black); }"
        )
        .contains("data:image/png"));
        assert!(
            sanitize_boost_css("body { background-image: linear-gradient(red, blue); }")
                .contains("linear-gradient")
        );

        assert!(!sanitize_boost_css(
            "body { background: src(\"https://evil.example/track.png\"); }"
        )
        .contains("evil.example"));
        assert!(
            !sanitize_boost_css("body { background: src(javascript:alert(1)); }")
                .contains("javascript")
        );
        assert!(
            !sanitize_boost_css("body { background: src(\"data:text/html,<script>\"); }")
                .contains("text/html")
        );
        assert!(
            sanitize_boost_css("body { background: src(\"data:image/webp;base64,AA==\"); }")
                .contains("data:image/webp")
        );
    }

    #[test]
    fn sanitize_boost_selector_decodes_css_hex_escapes() {
        // Legitimate selector with benign numeric ID escape stays allowed.
        assert_eq!(
            sanitize_boost_selector("#\\31 23.banner"),
            "#\\31 23.banner"
        );
        assert_eq!(
            sanitize_boost_selector("div.ad-slot span"),
            "div.ad-slot span"
        );
        // Raw angle brackets remain blocked against </style> breakout.
        assert!(sanitize_boost_selector("div.ad-slot > span").is_empty());

        // Hex-escaped injection tokens must be rejected.
        assert!(sanitize_boost_selector("div\\7b color:red\\7d").is_empty());
        assert!(sanitize_boost_selector("div\\3b color:red").is_empty());
        assert!(sanitize_boost_selector("div\\3c /style\\3e").is_empty());
        assert!(sanitize_boost_selector("\\40 import 'evil.css'").is_empty());
        assert!(sanitize_boost_selector("div\\75\\72\\6c\\28 https://evil.example\\29").is_empty());
        assert!(sanitize_boost_selector("div\\2f*comment*\\2f").is_empty());
        assert!(sanitize_boost_selector("div\\00 a").is_empty());
        assert!(sanitize_boost_selector("div\\0a body").is_empty());
    }

    #[test]
    fn sanitize_boost_css_blocks_scheme_normalization_and_eof_quote_bypasses() {
        for bypass in [
            "body { background: url(http:/evil.example/x.png); }",
            "body { background: url(https:evil.example/x.png); }",
            "body { background: url(https:\\\\evil.example/x.png); }",
            "body { background: url(/\\evil.example/x.png); }",
            "body { background: url(\\\\evil.example/x.png); }",
            "body { background: url(//evil.example/x.png); }",
            "body { background: url(filesystem:https://evil.example/temp/x.png); }",
            "body { background: url(ws://evil.example/socket); }",
            "body { background: url(wss:evil.example/socket); }",
            "body { background: url(\"https://evil.example/unclosed.png",
            "body { background: url('http:/evil.example/unclosed.png",
            "body { background: image-set(https://evil.example/unquoted.png 1x); }",
            "body { background: image-set(data:image/svg+xml,<svg>evil.example</svg> 1x); }",
        ] {
            let clean = sanitize_boost_css(bypass);
            assert!(
                !clean.contains("evil.example"),
                "expected external URL bypass stripped for `{bypass}`, got `{clean}`"
            );
        }
        // Safe fragment references and allowlisted data:image URIs survive.
        assert!(sanitize_boost_css("svg { clip-path: url(#mask); }").contains("#mask"));
        assert!(
            sanitize_boost_css("body { background: url(data:image/jpeg;base64,AA==); }")
                .contains("data:image/jpeg;base64,AA==")
        );
    }

    #[test]
    fn sanitize_boost_css_strips_style_tags_even_inside_quotes() {
        let input = r#"a::before { content: "</style><script>alert(1)</script>"; }"#;
        let clean = sanitize_boost_css(input);
        assert!(
            !clean.to_ascii_lowercase().contains("</style"),
            "expected </style stripped even inside quotes, got `{clean}`"
        );
        let open_input = r#"a::before { content: "<style>.x{}"; }"#;
        let clean_open = sanitize_boost_css(open_input);
        assert!(
            !clean_open.to_ascii_lowercase().contains("<style"),
            "expected <style stripped even inside quotes, got `{clean_open}`"
        );
    }

    #[test]
    fn sanitize_boost_css_terminates_bad_string_at_unescaped_newline() {
        for sep in ["\n", "\r", "\x0c"] {
            let payload = format!(
                "a::before {{ content: \"unclosed{sep}background: url(https://evil.example/a.png); \" }}"
            );
            let clean = sanitize_boost_css(&payload);
            assert!(
                !clean.contains("evil.example"),
                "expected bad-string newline breakout blocked for sep={sep:?}, got `{clean}`"
            );
        }
        // Valid line-continuation escape still keeps the quoted string intact.
        let continued = "a::before { content: \"hello\\\nworld\"; }";
        let clean_cont = sanitize_boost_css(continued);
        assert!(clean_cont.contains("hello\\\nworld"), "got `{clean_cont}`");
    }
}
