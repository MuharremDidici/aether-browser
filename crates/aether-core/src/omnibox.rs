use crate::models::{
    now_millis, Bookmark, CustomSearchEngine, HistoryEntry, OmniboxSuggestion, Tab,
    INTERNAL_NEW_TAB_URL, INTERNAL_PROTOCOL,
};
use crate::storage::is_transient_auth_or_redirect_url;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

pub struct SearchEngineDef {
    pub id: &'static str,
    pub name: &'static str,
    pub template: &'static str,
}

pub const SEARCH_ENGINES: &[SearchEngineDef] = &[
    SearchEngineDef {
        id: "duckduckgo",
        name: "DuckDuckGo",
        template: "https://duckduckgo.com/?q={query}",
    },
    SearchEngineDef {
        id: "google",
        name: "Google",
        template: "https://www.google.com/search?q={query}",
    },
    SearchEngineDef {
        id: "brave",
        name: "Brave Search",
        template: "https://search.brave.com/search?q={query}",
    },
    SearchEngineDef {
        id: "startpage",
        name: "Startpage",
        template: "https://www.startpage.com/do/search?q={query}",
    },
    SearchEngineDef {
        id: "kagi",
        name: "Kagi",
        template: "https://kagi.com/search?q={query}",
    },
    SearchEngineDef {
        id: "wikipedia",
        name: "Wikipedia",
        template: "https://en.wikipedia.org/wiki/Special:Search?search={query}",
    },
];

pub struct BangDef {
    pub bang: &'static str,
    pub name: &'static str,
    pub template: &'static str,
}

pub const BANG_DEFINITIONS: &[BangDef] = &[
    BangDef {
        bang: "!g",
        name: "Google",
        template: "https://www.google.com/search?q={query}",
    },
    BangDef {
        bang: "!ddg",
        name: "DuckDuckGo",
        template: "https://duckduckgo.com/?q={query}",
    },
    BangDef {
        bang: "!gh",
        name: "GitHub",
        template: "https://github.com/search?q={query}",
    },
    BangDef {
        bang: "!yt",
        name: "YouTube",
        template: "https://www.youtube.com/results?search_query={query}",
    },
    BangDef {
        bang: "!w",
        name: "Wikipedia",
        template: "https://en.wikipedia.org/wiki/Special:Search?search={query}",
    },
    BangDef {
        bang: "!mdn",
        name: "MDN Web Docs",
        template: "https://developer.mozilla.org/en-US/search?q={query}",
    },
    BangDef {
        bang: "!npm",
        name: "npm",
        template: "https://www.npmjs.com/search?q={query}",
    },
    BangDef {
        bang: "!so",
        name: "Stack Overflow",
        template: "https://stackoverflow.com/search?q={query}",
    },
    BangDef {
        bang: "!r",
        name: "Reddit",
        template: "https://www.reddit.com/search/?q={query}",
    },
    BangDef {
        bang: "!a",
        name: "Amazon",
        template: "https://www.amazon.com/s?k={query}",
    },
];

fn encode_query(q: &str) -> String {
    url::form_urlencoded::byte_serialize(q.as_bytes()).collect()
}

fn is_ipv4_host(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| p.parse::<u8>().is_ok())
}

fn is_safe_http_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some_and(|h| !h.is_empty())
}

fn is_local_or_ip_input(trimmed: &str) -> bool {
    if trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        let Some(close) = rest.find(']') else {
            return false;
        };
        let ipv6_str = &rest[..close];
        if ipv6_str.parse::<std::net::Ipv6Addr>().is_err() {
            return false;
        }
        let after = &rest[close + 1..];
        if after.is_empty()
            || after.starts_with('/')
            || after.starts_with('?')
            || after.starts_with('#')
        {
            return true;
        }
        if let Some(port_and_rest) = after.strip_prefix(':') {
            let port_str = port_and_rest.split(['/', '?', '#']).next().unwrap_or("");
            return port_str.parse::<u16>().ok().is_some_and(|p| p > 0);
        }
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let host = lower.split(&[':', '/', '?', '#'][..]).next().unwrap_or("");
    host == "localhost" || is_ipv4_host(host)
}

fn is_domain_like_input(trimmed: &str) -> bool {
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) || !trimmed.contains('.') {
        return false;
    }
    let authority = trimmed.split(['/', '?', '#']).next().unwrap_or("");
    if authority.starts_with('[') {
        return false;
    }
    let host_part = match authority.rsplit_once(':') {
        Some((h, p)) => {
            if p.parse::<u16>().ok().filter(|&v| v > 0).is_none() {
                return false;
            }
            h
        }
        None => authority,
    };
    if host_part.len() < 3
        || host_part.starts_with('.')
        || host_part.ends_with('.')
        || host_part.contains("..")
    {
        return false;
    }
    let labels: Vec<&str> = host_part.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    if labels
        .iter()
        .any(|lbl| lbl.is_empty() || !lbl.chars().all(|c| c.is_alphanumeric() || c == '-'))
    {
        return false;
    }
    let tld = labels.last().copied().unwrap_or("");
    tld.len() >= 2 && tld.chars().any(char::is_alphabetic)
}

/// Resolves Omnibox input into a navigable URL (internal page, bang, direct URL, localhost, or search).
pub fn resolve_omnibox_input(raw_input: &str, default_search_engine_id: &str) -> String {
    resolve_omnibox_input_with_custom(raw_input, default_search_engine_id, &[])
}

/// Resolves Omnibox input while also honoring user-defined custom search engines and `@`/`!` keywords.
fn format_custom_search_url(search_url: &str, query: &str) -> String {
    let encoded = encode_query(query);
    if search_url.contains("{query}") {
        search_url.replace("{query}", &encoded)
    } else if encoded.is_empty() {
        search_url.to_string()
    } else if search_url.contains('?') {
        if search_url.ends_with('?') || search_url.ends_with('&') {
            format!("{search_url}q={encoded}")
        } else {
            format!("{search_url}&q={encoded}")
        }
    } else {
        format!("{search_url}?q={encoded}")
    }
}

pub fn resolve_omnibox_input_with_custom(
    raw_input: &str,
    default_search_engine_id: &str,
    custom_engines: &[CustomSearchEngine],
) -> String {
    let cleaned_owned: String;
    let trimmed = if raw_input.chars().any(char::is_control) {
        cleaned_owned = raw_input.chars().filter(|c| !c.is_control()).collect();
        cleaned_owned.trim()
    } else {
        raw_input.trim()
    };
    if trimmed.is_empty() {
        return INTERNAL_NEW_TAB_URL.to_string();
    }
    if starts_with_ascii_ci(trimmed, "aether://") {
        return format!("aether://{}", &trimmed[9..]);
    }
    if trimmed.eq_ignore_ascii_case("about:blank") {
        return "about:blank".to_string();
    }

    // Custom search engine keyword prefix (e.g. "crates tokio", "@crates tokio", or "!crates tokio")
    if let Some((prefix, rest)) = trimmed.split_once(char::is_whitespace) {
        let key = prefix
            .trim_start_matches(&['!', '@'][..])
            .to_ascii_lowercase();
        let query = rest.trim();
        if !query.is_empty() && !key.is_empty() {
            if let Some(custom) = custom_engines.iter().find(|e| {
                e.keyword
                    .trim_start_matches(&['!', '@'][..])
                    .eq_ignore_ascii_case(&key)
                    && is_safe_http_url(&e.search_url)
            }) {
                return format_custom_search_url(&custom.search_url, query);
            }
        }
    }

    // Built-in bang syntax: "!gh rust webview2"
    if trimmed.starts_with('!') {
        if let Some((prefix, rest)) = trimmed.split_once(char::is_whitespace) {
            let key = prefix.to_ascii_lowercase();
            let query = rest.trim();
            if !query.is_empty() {
                if let Some(bang) = BANG_DEFINITIONS.iter().find(|b| b.bang == key) {
                    return bang.template.replace("{query}", &encode_query(query));
                }
            }
        }
    }

    // Explicit http(s)
    if is_safe_http_url(trimmed) {
        return trimmed.to_string();
    }

    // Exact localhost or IPv4 (never matches "localhost-foo")
    if is_local_or_ip_input(trimmed) {
        return format!("http://{trimmed}");
    }

    // Domain-like token without whitespace (e.g. github.com/rust-lang; excludes decimals like 3.14)
    if is_domain_like_input(trimmed) {
        return format!("https://{trimmed}");
    }

    if let Some(custom) = custom_engines
        .iter()
        .find(|e| e.id == default_search_engine_id && is_safe_http_url(&e.search_url))
    {
        return format_custom_search_url(&custom.search_url, trimmed);
    }

    let engine = SEARCH_ENGINES
        .iter()
        .find(|e| e.id == default_search_engine_id)
        .unwrap_or(&SEARCH_ENGINES[0]);
    engine.template.replace("{query}", &encode_query(trimmed))
}

/// Strips commas ONLY when they form valid thousands-grouped numbers (`\d{1,3}(,\d{3})+`).
/// Rejects malformed comma usages such as `1,2`, `1,23`, `1234,567`, or `,100`.
fn strip_thousands_commas(body: &str) -> Option<String> {
    if !body.contains(',') {
        return Some(body.to_string());
    }
    let bytes = body.as_bytes();
    let mut out = String::with_capacity(body.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b',' {
            return None;
        }
        if b.is_ascii_digit() {
            let preceded_by_dot = i > 0 && bytes[i - 1] == b'.';
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b',' {
                if preceded_by_dot || !(1..=3).contains(&(i - start)) {
                    return None;
                }
                out.push_str(&body[start..i]);
                while i < bytes.len() && bytes[i] == b',' {
                    i += 1;
                    let group_end = i.checked_add(3)?;
                    let group = bytes.get(i..group_end)?;
                    if !group.iter().all(u8::is_ascii_digit) {
                        return None;
                    }
                    if bytes.get(group_end).is_some_and(u8::is_ascii_digit) {
                        return None;
                    }
                    out.push_str(&body[i..group_end]);
                    i = group_end;
                }
            } else {
                out.push_str(&body[start..i]);
            }
        } else {
            let ch = body[i..].chars().next()?;
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    Some(out)
}

/// Safe recursive-descent arithmetic evaluator (zero eval / code injection).
/// Supports both `= (128 * 4) / 16` and `(128 * 4) / 16` with exponent overflow protection.
pub fn evaluate_safe_math(expr: &str) -> Option<String> {
    let trimmed = expr.trim();
    let (explicit_eq, body) = if let Some(rest) = trimmed.strip_prefix('=') {
        (true, rest.trim())
    } else {
        (false, trimmed)
    };
    let cleaned = strip_thousands_commas(body)?;
    if cleaned.is_empty() {
        return None;
    }
    if !cleaned.chars().all(|c| {
        c.is_ascii_digit() || matches!(c, '+' | '-' | '*' | '/' | '(' | ')' | '.' | '^' | '%' | ' ')
    }) {
        return None;
    }
    if !explicit_eq
        && !cleaned
            .chars()
            .any(|c| matches!(c, '+' | '-' | '*' | '/' | '^' | '%'))
    {
        return None;
    }

    let tokens = tokenize_math(&cleaned)?;
    if !explicit_eq && tokens.len() < 3 {
        return None;
    }
    if tokens.is_empty() {
        return None;
    }

    let mut pos = 0usize;
    let val = parse_expr(&tokens, &mut pos, 0)?;
    if pos != tokens.len() || !val.is_finite() || val.abs() > 1e15 {
        return None;
    }
    if (val - val.trunc()).abs() < 1e-12 && val.abs() <= (i64::MAX as f64) {
        Some(format!("{}", val.trunc() as i64))
    } else {
        let rounded = (val * 1e8).round() / 1e8;
        Some(format!("{rounded}"))
    }
}

#[derive(Debug, Clone)]
enum MathTok {
    Num(f64),
    Op(char),
}

const MAX_MATH_DEPTH: usize = 64;
const MAX_EXPONENT_ABS: f64 = 1000.0;

fn tokenize_math(s: &str) -> Option<Vec<MathTok>> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let ch = bytes[i] as char;
        if ch.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if ch.is_ascii_digit() || ch == '.' {
            let start = i;
            let mut seen_dot = ch == '.';
            i += 1;
            while i < bytes.len() {
                let c = bytes[i] as char;
                if c.is_ascii_digit() {
                    i += 1;
                } else if c == '.' && !seen_dot {
                    seen_dot = true;
                    i += 1;
                } else {
                    break;
                }
            }
            let num: f64 = s[start..i].parse().ok()?;
            if !num.is_finite() {
                return None;
            }
            out.push(MathTok::Num(num));
        } else if matches!(ch, '+' | '-' | '*' | '/' | '(' | ')' | '^' | '%') {
            out.push(MathTok::Op(ch));
            i += 1;
        } else {
            return None;
        }
    }
    Some(out)
}

fn parse_expr(toks: &[MathTok], pos: &mut usize, depth: usize) -> Option<f64> {
    if depth > MAX_MATH_DEPTH {
        return None;
    }
    let mut left = parse_term(toks, pos, depth + 1)?;
    while let Some(MathTok::Op(op @ ('+' | '-'))) = toks.get(*pos) {
        let op = *op;
        *pos += 1;
        let right = parse_term(toks, pos, depth + 1)?;
        left = if op == '+' {
            left + right
        } else {
            left - right
        };
        if !left.is_finite() {
            return None;
        }
    }
    Some(left)
}

fn parse_term(toks: &[MathTok], pos: &mut usize, depth: usize) -> Option<f64> {
    if depth > MAX_MATH_DEPTH {
        return None;
    }
    let mut left = parse_power(toks, pos, depth + 1)?;
    while let Some(MathTok::Op(op @ ('*' | '/' | '%'))) = toks.get(*pos) {
        let op = *op;
        *pos += 1;
        let right = parse_power(toks, pos, depth + 1)?;
        match op {
            '*' => left *= right,
            '/' => {
                if right == 0.0 {
                    return None;
                }
                left /= right;
            }
            '%' => {
                if right == 0.0 {
                    return None;
                }
                left %= right;
            }
            _ => unreachable!(),
        }
        if !left.is_finite() {
            return None;
        }
    }
    Some(left)
}

fn parse_power(toks: &[MathTok], pos: &mut usize, depth: usize) -> Option<f64> {
    if depth > MAX_MATH_DEPTH {
        return None;
    }
    let base = parse_unary(toks, pos, depth + 1)?;
    if let Some(MathTok::Op('^')) = toks.get(*pos) {
        *pos += 1;
        let exp = parse_power(toks, pos, depth + 1)?;
        if !exp.is_finite() || exp.abs() > MAX_EXPONENT_ABS {
            return None;
        }
        let val = base.powf(exp);
        if !val.is_finite() || val.abs() > 1e15 {
            return None;
        }
        return Some(val);
    }
    Some(base)
}

fn parse_unary(toks: &[MathTok], pos: &mut usize, depth: usize) -> Option<f64> {
    if depth > MAX_MATH_DEPTH {
        return None;
    }
    match toks.get(*pos) {
        Some(MathTok::Op('-')) => {
            *pos += 1;
            Some(-parse_unary(toks, pos, depth + 1)?)
        }
        Some(MathTok::Op('+')) => {
            *pos += 1;
            parse_unary(toks, pos, depth + 1)
        }
        Some(MathTok::Op('(')) => {
            *pos += 1;
            let v = parse_expr(toks, pos, depth + 1)?;
            if !matches!(toks.get(*pos), Some(MathTok::Op(')'))) {
                return None;
            }
            *pos += 1;
            Some(v)
        }
        Some(MathTok::Num(n)) => {
            *pos += 1;
            Some(*n)
        }
        _ => None,
    }
}

fn strip_common_subdomains(host: &str) -> &str {
    if starts_with_ascii_ci(host, "www.") {
        host.get(4..).unwrap_or(host)
    } else if starts_with_ascii_ci(host, "m.") {
        host.get(2..).unwrap_or(host)
    } else if starts_with_ascii_ci(host, "mobile.") {
        host.get(7..).unwrap_or(host)
    } else {
        host
    }
}

fn fold_case_query(q: &str) -> String {
    let mut out = String::with_capacity(q.len());
    let mut prev_was_dotted_i = false;
    for ch in q.chars() {
        if ch == '\u{0307}' && prev_was_dotted_i {
            prev_was_dotted_i = false;
            continue;
        }
        if ch == '\u{0130}' {
            out.push('i');
            prev_was_dotted_i = true;
            continue;
        }
        prev_was_dotted_i = ch == 'i' || ch == 'I';
        for lc in ch.to_lowercase() {
            out.push(lc);
        }
    }
    out
}

fn char_matches_turkish_ci(hay: char, needle_folded: char) -> bool {
    if hay.is_ascii() && needle_folded.is_ascii() {
        return (hay as u8).eq_ignore_ascii_case(&(needle_folded as u8));
    }
    match needle_folded {
        'i' => matches!(hay, 'i' | 'I' | '\u{0130}'),
        '\u{0131}' => matches!(hay, '\u{0131}' | 'I'),
        _ => {
            if hay == needle_folded {
                return true;
            }
            let mut lower = hay.to_lowercase();
            lower.next() == Some(needle_folded) && lower.next().is_none()
        }
    }
}

fn next_folded_hay_char(
    chars: &mut std::str::Chars<'_>,
    prev_was_dotted_i: &mut bool,
) -> Option<char> {
    for ch in chars.by_ref() {
        if ch == '\u{0307}' && *prev_was_dotted_i {
            *prev_was_dotted_i = false;
            continue;
        }
        *prev_was_dotted_i = matches!(ch, 'i' | 'I' | '\u{0130}');
        return Some(ch);
    }
    None
}

fn contains_ci(haystack: &str, needle_folded: &str) -> bool {
    if needle_folded.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_folded.is_ascii() {
        let n = needle_folded.as_bytes();
        let h = haystack.as_bytes();
        return h.len() >= n.len() && h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n));
    }
    haystack
        .char_indices()
        .any(|(idx, _)| starts_with_ci(&haystack[idx..], needle_folded))
}

fn starts_with_ci(haystack: &str, prefix_folded: &str) -> bool {
    if haystack.is_ascii() && prefix_folded.is_ascii() {
        return starts_with_ascii_ci(haystack, prefix_folded);
    }
    let mut hay_chars = haystack.chars();
    let mut prev_dotted_i = false;
    for p in prefix_folded.chars() {
        let Some(h) = next_folded_hay_char(&mut hay_chars, &mut prev_dotted_i) else {
            return false;
        };
        if !char_matches_turkish_ci(h, p) {
            return false;
        }
    }
    true
}

fn equals_ci(a: &str, b_folded: &str) -> bool {
    if a.is_ascii() && b_folded.is_ascii() {
        return a.eq_ignore_ascii_case(b_folded);
    }
    let mut a_chars = a.chars();
    let mut prev_dotted_i = false;
    for b in b_folded.chars() {
        let Some(ac) = next_folded_hay_char(&mut a_chars, &mut prev_dotted_i) else {
            return false;
        };
        if !char_matches_turkish_ci(ac, b) {
            return false;
        }
    }
    next_folded_hay_char(&mut a_chars, &mut prev_dotted_i).is_none()
}

fn starts_with_ascii_ci(haystack: &str, prefix_lower: &str) -> bool {
    let p = prefix_lower.as_bytes();
    haystack
        .as_bytes()
        .get(..p.len())
        .map(|head| head.eq_ignore_ascii_case(p))
        .unwrap_or(false)
}

fn contains_word_prefix_ci(text: &str, token_folded: &str) -> bool {
    if token_folded.is_empty() {
        return true;
    }
    if text.is_ascii() && token_folded.is_ascii() {
        if starts_with_ascii_ci(text, token_folded) {
            return true;
        }
        let bytes = text.as_bytes();
        let t_bytes = token_folded.as_bytes();
        if bytes.len() <= t_bytes.len() {
            return false;
        }
        for i in 1..=bytes.len() - t_bytes.len() {
            if !bytes[i - 1].is_ascii_alphanumeric()
                && bytes[i..i + t_bytes.len()].eq_ignore_ascii_case(t_bytes)
            {
                return true;
            }
        }
        return false;
    }
    let mut prev_alnum = false;
    for (idx, ch) in text.char_indices() {
        if !prev_alnum && starts_with_ci(&text[idx..], token_folded) {
            return true;
        }
        prev_alnum = ch.is_alphanumeric() || ch == '\u{0307}';
    }
    false
}

struct FastUrlParts<'a> {
    scheme: &'a str,
    host: &'a str,
    path: &'a str,
    query: &'a str,
}

/// Fast single-pass ASCII URL slicer for standard `http://` and `https://` URLs without ports
/// or percent-encoded/non-ASCII hosts. Returns `None` for unusual URLs so callers fall back
/// to `url::Url::parse` only when strictly needed.
fn split_http_url_fast(raw: &str) -> Option<FastUrlParts<'_>> {
    let (scheme, rest) = if starts_with_ascii_ci(raw, "https://") {
        ("https", raw.get(8..)?)
    } else if starts_with_ascii_ci(raw, "http://") {
        ("http", raw.get(7..)?)
    } else {
        return None;
    };

    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    if authority.is_empty()
        || !authority.is_ascii()
        || authority.contains(['@', ':', '%', '\\'])
        || authority.bytes().any(|b| b.is_ascii_whitespace())
    {
        return None;
    }

    let after_auth = &rest[auth_end..];
    let frag_pos = after_auth.find('#').unwrap_or(after_auth.len());
    let pq = &after_auth[..frag_pos];
    let (raw_path, query) = match pq.find('?') {
        Some(q_pos) => (&pq[..q_pos], &pq[q_pos + 1..]),
        None => (pq, ""),
    };
    let path = if raw_path.is_empty() { "/" } else { raw_path };
    Some(FastUrlParts {
        scheme,
        host: authority,
        path,
        query,
    })
}

enum ParsedCandidateUrl<'a> {
    Fast(FastUrlParts<'a>),
    Full(Option<url::Url>),
}

impl<'a> ParsedCandidateUrl<'a> {
    fn parse(raw_url: &'a str) -> Self {
        if let Some(fast) = split_http_url_fast(raw_url) {
            Self::Fast(fast)
        } else {
            Self::Full(url::Url::parse(raw_url).ok())
        }
    }

    fn scheme(&self) -> &str {
        match self {
            Self::Fast(f) => f.scheme,
            Self::Full(Some(u)) => u.scheme(),
            Self::Full(None) => "",
        }
    }

    fn host_raw(&self) -> &str {
        match self {
            Self::Fast(f) => f.host,
            Self::Full(Some(u)) => u.host_str().unwrap_or(""),
            Self::Full(None) => "",
        }
    }

    fn port(&self) -> Option<u16> {
        match self {
            Self::Fast(_) => None,
            Self::Full(Some(u)) => u.port(),
            Self::Full(None) => None,
        }
    }

    fn path(&self) -> &str {
        match self {
            Self::Fast(f) => f.path,
            Self::Full(Some(u)) => u.path(),
            Self::Full(None) => "",
        }
    }

    fn query(&self) -> &str {
        match self {
            Self::Fast(f) => f.query,
            Self::Full(Some(u)) => u.query().unwrap_or(""),
            Self::Full(None) => "",
        }
    }
}

fn normalize_dedupe_url(raw: &str) -> String {
    if let Ok(mut parsed) = url::Url::parse(raw) {
        parsed.set_fragment(None);
        let mut s = parsed.to_string();
        if parsed.path() == "/" && parsed.query().is_none() && s.ends_with('/') {
            s.pop();
        }
        return s.to_ascii_lowercase();
    }
    raw.trim().trim_end_matches('/').to_ascii_lowercase()
}

fn extract_clean_host(raw_url: &str) -> String {
    if let Some(fast) = split_http_url_fast(raw_url) {
        return strip_common_subdomains(fast.host).to_ascii_lowercase();
    }
    url::Url::parse(raw_url)
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|h| strip_common_subdomains(&h.to_ascii_lowercase()).to_string())
        })
        .unwrap_or_default()
}

fn capitalize_site_label(clean_host: &str) -> String {
    let primary = clean_host.split('.').next().unwrap_or(clean_host);
    let mut chars = primary.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
        None => clean_host.to_string(),
    }
}

struct CandidateMeta<'a> {
    url: &'a str,
    parsed: &'a ParsedCandidateUrl<'a>,
    title: &'a str,
    visit_count: u32,
    last_visited_at: u64,
}

fn score_candidate(
    tokens: &[&str],
    raw_query_lower: &str,
    cand: &CandidateMeta<'_>,
    now_ms: u64,
) -> Option<i32> {
    if tokens.is_empty() {
        return None;
    }
    let clean_host = strip_common_subdomains(cand.parsed.host_raw());
    let path = cand.parsed.path();
    let query = cand.parsed.query();
    let url = cand.url;
    let title = cand.title;
    let visit_count = cand.visit_count;
    let last_visited_at = cand.last_visited_at;
    let allow_query_match = raw_query_lower.contains('=') || raw_query_lower.contains('?');

    // Every token must match clean_host, title, or path (reject query-param-only matches like `?continue=youtube`)
    for tok in tokens {
        let in_main =
            contains_ci(clean_host, tok) || contains_ci(title, tok) || contains_ci(path, tok);
        let in_query = allow_query_match && contains_ci(query, tok);
        if !in_main && !in_query {
            return None;
        }
    }

    let mut score: i32 = 0;

    if tokens.len() == 1 {
        let tok = tokens[0];
        let primary_label = clean_host.split('.').next().unwrap_or("");
        if equals_ci(clean_host, tok) || equals_ci(primary_label, tok) {
            score += 480;
        } else if starts_with_ci(clean_host, tok) {
            score += 380;
        } else if contains_word_prefix_ci(clean_host, tok) {
            score += 220;
        } else if contains_ci(clean_host, tok) {
            score += 140;
        }
    } else {
        for tok in tokens {
            if contains_word_prefix_ci(clean_host, tok) {
                score += 170;
            } else if contains_ci(clean_host, tok) {
                score += 110;
            }
        }
    }

    if starts_with_ci(title, raw_query_lower) {
        score += 220;
    } else if tokens.iter().all(|t| contains_word_prefix_ci(title, t)) {
        score += 170;
    } else {
        for tok in tokens {
            if contains_word_prefix_ci(title, tok) {
                score += 110;
            } else if contains_ci(title, tok) {
                score += 75;
            }
        }
    }

    for tok in tokens {
        if contains_ci(path, tok) {
            score += 110;
        }
    }

    // URL cleanliness vs noisy tracking/auth URLs
    if (path.is_empty() || path == "/") && query.is_empty() {
        score += 95;
    } else if query.is_empty() && url.len() <= 60 {
        score += 35;
    } else if url.len() > 110 || query.len() > 35 {
        score -= 80;
    }

    // Frecency: visit count + recency decay
    if visit_count > 0 {
        score += ((visit_count as f64).ln_1p() * 45.0).round() as i32;
    }
    if last_visited_at > 0 && now_ms >= last_visited_at {
        let age_ms = now_ms - last_visited_at;
        let hour = 3_600_000u64;
        if age_ms < hour {
            score += 90;
        } else if age_ms < 24 * hour {
            score += 65;
        } else if age_ms < 7 * 24 * hour {
            score += 40;
        } else if age_ms < 30 * 24 * hour {
            score += 20;
        }
    }

    Some(score)
}

#[derive(Debug, Clone, Default)]
struct DomainAgg {
    origin_url: String,
    clean_host: String,
    total_visits: u32,
    latest_at: u64,
    favicon: Option<String>,
    in_active_ws: bool,
    workspace_id: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct OmniboxWorkspaceContext<'a> {
    pub active_workspace_id: Option<&'a str>,
    pub strict_isolation: bool,
    pub isolated_workspace_ids: HashSet<String>,
}

pub fn build_omnibox_suggestions(
    query: &str,
    default_search_engine_id: &str,
    tabs: &[Tab],
    bookmarks: &[Bookmark],
    history: &[HistoryEntry],
) -> Vec<OmniboxSuggestion> {
    build_omnibox_suggestions_with_options(
        query,
        default_search_engine_id,
        &[],
        tabs,
        bookmarks,
        history,
        true,
    )
}

pub fn build_omnibox_suggestions_with_options(
    query: &str,
    default_search_engine_id: &str,
    custom_engines: &[CustomSearchEngine],
    tabs: &[Tab],
    bookmarks: &[Bookmark],
    history: &[HistoryEntry],
    exclude_private: bool,
) -> Vec<OmniboxSuggestion> {
    build_omnibox_suggestions_with_workspace(
        query,
        default_search_engine_id,
        custom_engines,
        tabs,
        bookmarks,
        history,
        exclude_private,
        &OmniboxWorkspaceContext::default(),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_omnibox_suggestions_with_workspace(
    query: &str,
    default_search_engine_id: &str,
    custom_engines: &[CustomSearchEngine],
    tabs: &[Tab],
    bookmarks: &[Bookmark],
    history: &[HistoryEntry],
    exclude_private: bool,
    ws_ctx: &OmniboxWorkspaceContext<'_>,
) -> Vec<OmniboxSuggestion> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();

    if let Some(calc) = evaluate_safe_math(q) {
        out.push(OmniboxSuggestion {
            kind: "calculator".into(),
            title: format!("= {calc}"),
            subtitle: Some(q.into()),
            url: resolve_omnibox_input_with_custom(q, default_search_engine_id, custom_engines),
            favicon: None,
            tab_id: None,
            workspace_id: None,
            score: 1500,
        });
    }

    if q.starts_with('!') || q.starts_with('@') {
        let first_tok = q.split_whitespace().next().unwrap_or("");
        let rest_query = q
            .split_once(char::is_whitespace)
            .map(|(_, r)| r.trim())
            .unwrap_or("");
        let prefix_clean = first_tok
            .trim_start_matches(&['!', '@'][..])
            .to_ascii_lowercase();

        for custom in custom_engines {
            if !is_safe_http_url(&custom.search_url) {
                continue;
            }
            let kw = custom
                .keyword
                .trim_start_matches(&['!', '@'][..])
                .to_ascii_lowercase();
            if kw.starts_with(&prefix_clean) {
                let badge = if q.starts_with('@') {
                    format!("@{kw}")
                } else {
                    format!("!{kw}")
                };
                out.push(OmniboxSuggestion {
                    kind: "bang".into(),
                    title: if rest_query.is_empty() {
                        format!("{badge} — {}", custom.name)
                    } else {
                        format!("Search {} for \"{rest_query}\"", custom.name)
                    },
                    subtitle: Some(badge),
                    url: format_custom_search_url(&custom.search_url, rest_query),
                    favicon: None,
                    tab_id: None,
                    workspace_id: None,
                    score: 1420,
                });
            }
        }
    }

    if q.starts_with('!') {
        let prefix = q
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let after_ws = q
            .split_once(char::is_whitespace)
            .map(|(_, r)| r.trim())
            .unwrap_or("");
        for bang in BANG_DEFINITIONS {
            if bang.bang.starts_with(&prefix) {
                let rest = if prefix == bang.bang { after_ws } else { "" };
                out.push(OmniboxSuggestion {
                    kind: "bang".into(),
                    title: if rest.is_empty() {
                        format!("{} — {}", bang.bang, bang.name)
                    } else {
                        format!("Search {} for \"{}\"", bang.name, rest)
                    },
                    subtitle: Some(bang.bang.into()),
                    url: bang.template.replace("{query}", &encode_query(rest)),
                    favicon: None,
                    tab_id: None,
                    workspace_id: None,
                    score: 1400,
                });
            }
        }
    }

    let is_ws_allowed = |entry_ws: Option<&str>| -> bool {
        let eff_ws = entry_ws.unwrap_or("ws-default");
        if ws_ctx.strict_isolation {
            return ws_ctx.active_workspace_id == Some(eff_ws);
        }
        !(ws_ctx.isolated_workspace_ids.contains(eff_ws)
            && ws_ctx.active_workspace_id != Some(eff_ws))
    };
    let is_active_ws = |entry_ws: Option<&str>| -> bool {
        ws_ctx
            .active_workspace_id
            .map(|active| entry_ws.unwrap_or("ws-default") == active)
            .unwrap_or(false)
    };

    let lower = if q.is_ascii() {
        q.to_ascii_lowercase()
    } else {
        fold_case_query(q)
    };
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    let now_ms = now_millis();
    let explicit_auth_query = lower.contains("signin")
        || lower.contains("login")
        || lower.contains("oauth")
        || lower.contains("accounts.");
    let all_ascii_tokens = tokens.iter().all(|t| t.is_ascii());
    let quick_miss = |url: &str, title: &str| -> bool {
        all_ascii_tokens
            && url.is_ascii()
            && title.is_ascii()
            && !tokens
                .iter()
                .all(|tok| contains_ci(url, tok) || contains_ci(title, tok))
    };

    let mut domain_aggs: HashMap<String, DomainAgg> = HashMap::new();
    let single_domain_query = tokens.len() == 1
        && !lower.contains('/')
        && !lower.starts_with('!')
        && !lower.starts_with('@');

    let mut consider_domain = |parsed: &ParsedCandidateUrl<'_>,
                               is_transient: bool,
                               visits: u32,
                               visited_at: u64,
                               favicon: Option<&String>,
                               source_ws: Option<&str>| {
        if !single_domain_query || is_transient {
            return;
        }
        let scheme = parsed.scheme();
        if scheme != "http" && scheme != "https" {
            return;
        }
        let host = parsed.host_raw();
        if host.is_empty() {
            return;
        }
        let clean_slice = strip_common_subdomains(host);
        if clean_slice.is_empty() || !starts_with_ci(clean_slice, tokens[0]) {
            return;
        }
        let host_low = host.to_ascii_lowercase();
        let clean = strip_common_subdomains(&host_low).to_string();
        let origin_url = if let Some(port) = parsed.port() {
            format!("{scheme}://{host_low}:{port}/")
        } else {
            format!("{scheme}://{host_low}/")
        };
        let in_active = is_active_ws(source_ws);
        let entry = domain_aggs
            .entry(clean.clone())
            .or_insert_with(|| DomainAgg {
                origin_url: origin_url.clone(),
                clean_host: clean,
                total_visits: 0,
                latest_at: 0,
                favicon: None,
                in_active_ws: in_active,
                workspace_id: source_ws.map(str::to_string),
            });
        if in_active {
            entry.in_active_ws = true;
            entry.workspace_id = ws_ctx
                .active_workspace_id
                .map(str::to_string)
                .or_else(|| source_ws.map(str::to_string));
        } else if entry.workspace_id.is_none() {
            entry.workspace_id = source_ws.map(str::to_string);
        }
        // Prefer https root over http root if encountered
        if scheme == "https" && entry.origin_url.starts_with("http://") {
            entry.origin_url = origin_url;
        }
        entry.total_visits = entry.total_visits.saturating_add(visits.max(1));
        if visited_at > entry.latest_at {
            entry.latest_at = visited_at;
        }
        if entry.favicon.is_none() {
            if let Some(fav) = favicon {
                if !fav.is_empty() {
                    entry.favicon = Some(fav.clone());
                }
            }
        }
    };

    for tab in tabs {
        if exclude_private && tab.is_private {
            continue;
        }
        if !is_ws_allowed(Some(&tab.workspace_id)) {
            continue;
        }
        if quick_miss(&tab.url, &tab.title) {
            continue;
        }
        let is_transient = (!explicit_auth_query || single_domain_query)
            && is_transient_auth_or_redirect_url(&tab.url);
        let parsed = ParsedCandidateUrl::parse(&tab.url);
        if !tab.url.starts_with(INTERNAL_PROTOCOL) {
            let fav = if tab.favicon.is_empty() {
                None
            } else {
                Some(&tab.favicon)
            };
            consider_domain(
                &parsed,
                is_transient,
                2,
                tab.last_active_at,
                fav,
                Some(&tab.workspace_id),
            );
        }
        if !explicit_auth_query && is_transient {
            continue;
        }
        if let Some(match_score) = score_candidate(
            &tokens,
            &lower,
            &CandidateMeta {
                url: &tab.url,
                parsed: &parsed,
                title: &tab.title,
                visit_count: 2,
                last_visited_at: tab.last_active_at,
            },
            now_ms,
        ) {
            let ws_bonus = if is_active_ws(Some(&tab.workspace_id)) {
                90
            } else {
                0
            };
            out.push(OmniboxSuggestion {
                kind: "tab".into(),
                title: tab.title.clone(),
                subtitle: Some(tab.url.clone()),
                url: tab.url.clone(),
                favicon: if tab.favicon.is_empty() {
                    None
                } else {
                    Some(tab.favicon.clone())
                },
                tab_id: Some(tab.id.clone()),
                workspace_id: Some(tab.workspace_id.clone()),
                score: 480 + match_score + ws_bonus,
            });
        }
    }

    for bm in bookmarks {
        if quick_miss(&bm.url, &bm.title) {
            continue;
        }
        let parsed = ParsedCandidateUrl::parse(&bm.url);
        let is_transient = single_domain_query && is_transient_auth_or_redirect_url(&bm.url);
        consider_domain(
            &parsed,
            is_transient,
            3,
            bm.created_at,
            bm.favicon.as_ref(),
            None,
        );
        if let Some(match_score) = score_candidate(
            &tokens,
            &lower,
            &CandidateMeta {
                url: &bm.url,
                parsed: &parsed,
                title: &bm.title,
                visit_count: 3,
                last_visited_at: bm.created_at,
            },
            now_ms,
        ) {
            out.push(OmniboxSuggestion {
                kind: "bookmark".into(),
                title: bm.title.clone(),
                subtitle: Some(bm.url.clone()),
                url: bm.url.clone(),
                favicon: bm.favicon.clone(),
                tab_id: None,
                workspace_id: None,
                score: 500 + match_score,
            });
        }
    }

    let mut hist_hits: Vec<(i32, usize)> = Vec::new();
    for (idx, h) in history.iter().enumerate() {
        if !exclude_private {
            continue;
        }
        if !is_ws_allowed(h.workspace_id.as_deref()) {
            continue;
        }
        if quick_miss(&h.url, &h.title) {
            continue;
        }
        let is_transient = (!explicit_auth_query || single_domain_query)
            && is_transient_auth_or_redirect_url(&h.url);
        if !explicit_auth_query && is_transient {
            continue;
        }
        let eff_ws = h.workspace_id.as_deref().unwrap_or("ws-default");
        let parsed = ParsedCandidateUrl::parse(&h.url);
        consider_domain(
            &parsed,
            is_transient,
            h.visit_count,
            h.last_visited_at,
            h.favicon.as_ref(),
            Some(eff_ws),
        );
        if let Some(match_score) = score_candidate(
            &tokens,
            &lower,
            &CandidateMeta {
                url: &h.url,
                parsed: &parsed,
                title: &h.title,
                visit_count: h.visit_count,
                last_visited_at: h.last_visited_at,
            },
            now_ms,
        ) {
            let ws_bonus = if is_active_ws(Some(eff_ws)) { 160 } else { 0 };
            hist_hits.push((350 + match_score + ws_bonus, idx));
        }
    }

    if !hist_hits.is_empty() {
        hist_hits.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let max_hist_keep = 8 + out.len().min(16);
        let mut hist_kept = 0usize;
        let mut seen_hist_urls: HashSet<String> = HashSet::new();
        let mut seen_hist_host_titles: HashSet<(String, String)> = HashSet::new();
        let mut hist_per_host: HashMap<String, usize> = HashMap::new();
        for (score, idx) in hist_hits {
            let h = &history[idx];
            let norm = normalize_dedupe_url(&h.url);
            if !seen_hist_urls.insert(norm) {
                continue;
            }
            let host = extract_clean_host(&h.url);
            let title_key = h.title.trim().to_ascii_lowercase();
            if !seen_hist_host_titles.insert((host.clone(), title_key)) {
                continue;
            }
            let count = hist_per_host.entry(host).or_insert(0);
            if *count >= 4 {
                continue;
            }
            *count += 1;
            let eff_ws = h.workspace_id.as_deref().unwrap_or("ws-default");
            out.push(OmniboxSuggestion {
                kind: "history".into(),
                title: h.title.clone(),
                subtitle: Some(h.url.clone()),
                url: h.url.clone(),
                favicon: h.favicon.clone(),
                tab_id: None,
                workspace_id: Some(eff_ws.to_string()),
                score,
            });
            hist_kept += 1;
            if hist_kept >= max_hist_keep {
                break;
            }
        }
    }

    // Synthesize clean root-domain entries (e.g. typing `youtube` or `you` -> `https://www.youtube.com/`)
    for agg in domain_aggs.into_values() {
        let primary_label = agg.clean_host.split('.').next().unwrap_or("");
        let exact_label_bonus = if primary_label == lower || agg.clean_host == lower {
            100
        } else {
            0
        };
        let frecency_bonus = ((agg.total_visits as f64).ln_1p() * 30.0).round() as i32;
        let ws_bonus = if agg.in_active_ws { 120 } else { 0 };
        let sugg_ws = if agg.in_active_ws {
            ws_ctx.active_workspace_id.map(str::to_string)
        } else {
            agg.workspace_id
        };
        out.push(OmniboxSuggestion {
            kind: "url".into(),
            title: format!(
                "{} — {}",
                capitalize_site_label(&agg.clean_host),
                agg.clean_host
            ),
            subtitle: Some(agg.origin_url.clone()),
            url: agg.origin_url,
            favicon: agg.favicon,
            tab_id: None,
            workspace_id: sugg_ws,
            score: 1180 + exact_label_bonus + frecency_bonus + ws_bonus,
        });
    }

    let resolved = resolve_omnibox_input_with_custom(q, default_search_engine_id, custom_engines);
    let is_url = starts_with_ascii_ci(q, "http://")
        || starts_with_ascii_ci(q, "https://")
        || is_local_or_ip_input(q)
        || is_domain_like_input(q);
    if !q.starts_with('!') && !q.starts_with('@') {
        out.push(OmniboxSuggestion {
            kind: if is_url { "url" } else { "search" }.into(),
            title: if is_url {
                resolved.clone()
            } else {
                format!("Search for \"{q}\"")
            },
            subtitle: Some(if is_url {
                "Navigate to URL".into()
            } else {
                resolved.clone()
            }),
            url: resolved,
            favicon: None,
            tab_id: None,
            workspace_id: None,
            score: if is_url { 1360 } else { 280 },
        });
    }

    out.sort_by_key(|s| Reverse(s.score));

    // Deduplicate by normalized URL, cap noisy per-host history rows to 3, and dedupe same (host, title)
    let mut seen_urls: HashSet<String> = HashSet::new();
    let mut seen_host_titles: HashSet<(String, String)> = HashSet::new();
    let mut history_per_host: HashMap<String, usize> = HashMap::new();
    out.retain(|s| {
        if s.kind == "calculator" || s.kind == "bang" {
            return true;
        }
        let norm = normalize_dedupe_url(&s.url);
        if !seen_urls.insert(norm) {
            return false;
        }
        if s.kind == "history" {
            let host = extract_clean_host(&s.url);
            let title_key = s.title.trim().to_ascii_lowercase();
            if !seen_host_titles.insert((host.clone(), title_key)) {
                return false;
            }
            let count = history_per_host.entry(host).or_insert(0);
            if *count >= 3 {
                return false;
            }
            *count += 1;
        }
        true
    });

    out.truncate(8);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_urls_localhost_bangs_custom_and_search() {
        assert_eq!(
            resolve_omnibox_input("github.com", "duckduckgo"),
            "https://github.com"
        );
        assert_eq!(
            resolve_omnibox_input("localhost:5173", "duckduckgo"),
            "http://localhost:5173"
        );
        assert_eq!(
            resolve_omnibox_input("localhost/api", "duckduckgo"),
            "http://localhost/api"
        );
        // Must NOT treat "localhost-foo" as localhost!
        assert_eq!(
            resolve_omnibox_input("localhost-foo", "duckduckgo"),
            "https://duckduckgo.com/?q=localhost-foo"
        );
        assert_eq!(
            resolve_omnibox_input("!gh rust wry", "duckduckgo"),
            "https://github.com/search?q=rust+wry"
        );
        assert_eq!(
            resolve_omnibox_input("best rust browser", "google"),
            "https://www.google.com/search?q=best+rust+browser"
        );

        let custom = vec![CustomSearchEngine {
            id: "crates".into(),
            name: "Crates.io".into(),
            keyword: "crates".into(),
            search_url: "https://crates.io/search?q={query}".into(),
        }];
        assert_eq!(
            resolve_omnibox_input_with_custom("@crates serde", "duckduckgo", &custom),
            "https://crates.io/search?q=serde"
        );
        assert_eq!(
            resolve_omnibox_input_with_custom("!crates tokio", "duckduckgo", &custom),
            "https://crates.io/search?q=tokio"
        );
    }

    #[test]
    fn evaluates_safe_math_with_leading_equals_and_overflow_guard() {
        assert_eq!(evaluate_safe_math("2 + 2 * 10").as_deref(), Some("22"));
        assert_eq!(
            evaluate_safe_math("= (128 * 4) / 16").as_deref(),
            Some("32")
        );
        assert_eq!(evaluate_safe_math("(3 + 5) ^ 2 / 4").as_deref(), Some("16"));
        assert_eq!(evaluate_safe_math("process.exit(1)"), None);
        assert_eq!(evaluate_safe_math("1 / 0"), None);
        // Overflow guard on huge exponents
        assert_eq!(evaluate_safe_math("9 ^ 9 ^ 9"), None);
        assert_eq!(evaluate_safe_math("2 ^ 5000"), None);
    }

    #[test]
    fn excludes_private_tabs_and_suggests_custom_engines() {
        let custom = vec![CustomSearchEngine {
            id: "crates".into(),
            name: "Crates.io".into(),
            keyword: "crates".into(),
            search_url: "https://crates.io/search?q={query}".into(),
        }];
        let make_tab = |id: &str, title: &str, is_private: bool| Tab {
            id: id.into(),
            url: format!("https://{id}.example.com"),
            title: title.into(),
            favicon: String::new(),
            is_loading: false,
            can_go_back: false,
            can_go_forward: false,
            is_pinned: false,
            is_muted: false,
            is_audible: false,
            is_hibernated: false,
            group_id: None,
            workspace_id: "ws-default".into(),
            memory_kb: 0,
            cpu_percent: 0.0,
            last_active_at: 0,
            is_private,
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
            last_touched_at: 0,
        };
        let tabs = vec![
            make_tab("pub", "Secret Public", false),
            make_tab("priv", "Secret Private", true),
        ];

        let suggestions = build_omnibox_suggestions_with_options(
            "secret",
            "duckduckgo",
            &custom,
            &tabs,
            &[],
            &[],
            true,
        );
        assert!(suggestions
            .iter()
            .any(|s| s.tab_id.as_deref() == Some("pub")));
        assert!(!suggestions
            .iter()
            .any(|s| s.tab_id.as_deref() == Some("priv")));

        let custom_sugg = build_omnibox_suggestions_with_options(
            "@crates serde",
            "duckduckgo",
            &custom,
            &[],
            &[],
            &[],
            true,
        );
        assert!(custom_sugg
            .iter()
            .any(|s| s.kind == "bang" && s.url == "https://crates.io/search?q=serde"));

        // Case-insensitive built-in bang stripping (e.g. "!GH rust")
        let upper_bang = build_omnibox_suggestions_with_options(
            "!GH rust",
            "duckduckgo",
            &[],
            &[],
            &[],
            &[],
            true,
        );
        assert!(upper_bang
            .iter()
            .any(|s| s.kind == "bang" && s.url == "https://github.com/search?q=rust"));
    }

    #[test]
    fn filters_oauth_noise_synthesizes_root_domain_and_ranks_all_history_by_frecency() {
        let now = now_millis();
        let make_hist = |url: &str, title: &str, visits: u32, age_ms: u64| HistoryEntry {
            id: uuid::Uuid::new_v4().to_string(),
            url: url.to_string(),
            title: title.to_string(),
            favicon: None,
            visit_count: visits,
            last_visited_at: now.saturating_sub(age_ms),
            workspace_id: None,
        };

        // Simulate 5 noisy OAuth/SetSID entries + 1 real YouTube watch + older GitHub Aether entry beyond index 6
        let history = vec![
            make_hist(
                "https://gds.google.com/web/landing?continue=https://www.youtube.com/",
                "Profil resmi ekleyin",
                1,
                1000,
            ),
            make_hist(
                "https://www.youtube.com/signin?action_handle_signin=true&next=/watch?v=dIRJonw5zP0",
                "Profil resmi ekleyin",
                1,
                2000,
            ),
            make_hist(
                "https://accounts.google.com.tr/accounts/SetSID?ssdc=1&continue=https://www.youtube.com",
                "Profil resmi ekleyin",
                1,
                3000,
            ),
            make_hist(
                "https://accounts.youtube.com/accounts/SetSID?ssdc=1&u=youtube",
                "Profil resmi ekleyin",
                1,
                4000,
            ),
            make_hist(
                "https://accounts.google.com/ServiceLogin?continue=https://www.youtube.com/signin",
                "Profil resmi ekleyin",
                1,
                5000,
            ),
            make_hist(
                "https://www.youtube.com/watch?v=dIRJonw5zP0",
                "YouTube - Rust Async Deep Dive",
                6,
                60_000,
            ),
            make_hist(
                "https://news.ycombinator.com/",
                "Hacker News",
                3,
                120_000,
            ),
            make_hist(
                "https://github.com/MuharremDidici/aether-browser",
                "MuharremDidici/aether-browser",
                12,
                5000,
            ),
        ];

        let yt = build_omnibox_suggestions_with_options(
            "youtube",
            "duckduckgo",
            &[],
            &[],
            &[],
            &history,
            true,
        );
        // Must surface clean root domain first and watch page cleanly, with ZERO OAuth/SetSID entries
        assert_eq!(yt[0].kind, "url");
        assert_eq!(yt[0].url, "https://www.youtube.com/");
        assert!(yt
            .iter()
            .any(|s| s.url == "https://www.youtube.com/watch?v=dIRJonw5zP0"));
        assert!(!yt.iter().any(|s| s.url.contains("SetSID")
            || s.url.contains("ServiceLogin")
            || s.url.contains("gds.google.com")));

        // Partial prefix `you` also synthesizes youtube.com root cleanly
        let partial = build_omnibox_suggestions_with_options(
            "you",
            "duckduckgo",
            &[],
            &[],
            &[],
            &history,
            true,
        );
        assert_eq!(partial[0].url, "https://www.youtube.com/");

        // Multi-token search beyond 6th entry must still match github.com/MuharremDidici/aether-browser
        let multi = build_omnibox_suggestions_with_options(
            "github aether",
            "duckduckgo",
            &[],
            &[],
            &[],
            &history,
            true,
        );
        assert!(multi
            .iter()
            .any(|s| s.url == "https://github.com/MuharremDidici/aether-browser"));
    }

    #[test]
    fn hybrid_workspace_priority_boosts_active_and_respects_strict_isolation() {
        let now = now_millis();
        let make_ws_hist = |url: &str, title: &str, ws: &str, visits: u32| HistoryEntry {
            id: uuid::Uuid::new_v4().to_string(),
            url: url.into(),
            title: title.into(),
            favicon: None,
            visit_count: visits,
            last_visited_at: now.saturating_sub(2_000),
            workspace_id: Some(ws.into()),
        };

        let history = vec![
            make_ws_hist(
                "https://docs.work.example/api",
                "Docs Portal Work",
                "ws-work",
                1,
            ),
            make_ws_hist(
                "https://docs.personal.example/notes",
                "Docs Notes Personal",
                "ws-default",
                5,
            ),
            make_ws_hist(
                "https://docs.isolated.example/secret",
                "Docs Secret Vault",
                "ws-iso",
                10,
            ),
        ];

        let mut isolated = HashSet::new();
        isolated.insert("ws-iso".to_string());

        // 1. Non-isolated active workspace (ws-work) ranks its own history above ws-default,
        // still includes ws-default with workspace_id, and hides strictly isolated ws-iso.
        let ctx_hybrid = OmniboxWorkspaceContext {
            active_workspace_id: Some("ws-work"),
            strict_isolation: false,
            isolated_workspace_ids: isolated.clone(),
        };
        let hybrid = build_omnibox_suggestions_with_workspace(
            "docs",
            "duckduckgo",
            &[],
            &[],
            &[],
            &history,
            true,
            &ctx_hybrid,
        );
        let hist_items: Vec<&OmniboxSuggestion> =
            hybrid.iter().filter(|s| s.kind == "history").collect();
        assert_eq!(hist_items.len(), 2);
        assert_eq!(hist_items[0].url, "https://docs.work.example/api");
        assert_eq!(hist_items[0].workspace_id.as_deref(), Some("ws-work"));
        assert_eq!(hist_items[1].url, "https://docs.personal.example/notes");
        assert_eq!(hist_items[1].workspace_id.as_deref(), Some("ws-default"));
        assert!(!hybrid.iter().any(|s| s.url.contains("isolated.example")));

        // 2. Strictly isolated active workspace (ws-iso) sees ONLY its own history
        let ctx_strict = OmniboxWorkspaceContext {
            active_workspace_id: Some("ws-iso"),
            strict_isolation: true,
            isolated_workspace_ids: isolated,
        };
        let strict = build_omnibox_suggestions_with_workspace(
            "docs",
            "duckduckgo",
            &[],
            &[],
            &[],
            &history,
            true,
            &ctx_strict,
        );
        let strict_hist: Vec<&OmniboxSuggestion> =
            strict.iter().filter(|s| s.kind == "history").collect();
        assert_eq!(strict_hist.len(), 1);
        assert_eq!(strict_hist[0].url, "https://docs.isolated.example/secret");
    }

    #[test]
    fn fast_url_slicer_matches_url_parse_semantics_across_5000_entries() {
        let fast = split_http_url_fast("https://www.Example.COM/Docs/Guide?q=rust#intro").unwrap();
        assert_eq!(fast.scheme, "https");
        assert_eq!(fast.host, "www.Example.COM");
        assert_eq!(fast.path, "/Docs/Guide");
        assert_eq!(fast.query, "q=rust");

        let root_no_slash = split_http_url_fast("http://news.ycombinator.com").unwrap();
        assert_eq!(root_no_slash.path, "/");
        assert_eq!(root_no_slash.query, "");

        // Ports / non-ASCII / custom schemes safely fall back to url::Url::parse
        assert!(split_http_url_fast("http://localhost:8080/api").is_none());
        assert!(split_http_url_fast("aether://settings").is_none());

        let now = now_millis();
        let mut history: Vec<HistoryEntry> = (0..5000)
            .map(|i| HistoryEntry {
                id: format!("h-{i}"),
                url: format!("https://site-{i}.example.org/articles/{i}"),
                title: format!("Article {i} Overview"),
                favicon: None,
                visit_count: 1,
                last_visited_at: now.saturating_sub((i as u64) * 1000),
                workspace_id: Some("ws-default".into()),
            })
            .collect();

        history.push(HistoryEntry {
            id: "target-port".into(),
            url: "http://localhost:5173/dashboard".into(),
            title: "Local Dev Dashboard".into(),
            favicon: None,
            visit_count: 8,
            last_visited_at: now,
            workspace_id: Some("ws-default".into()),
        });
        history.push(HistoryEntry {
            id: "target-rust".into(),
            url: "https://doc.rust-lang.org/book/ch04-00-understanding-ownership.html".into(),
            title: "Understanding Ownership - The Rust Book".into(),
            favicon: None,
            visit_count: 15,
            last_visited_at: now.saturating_sub(500),
            workspace_id: Some("ws-default".into()),
        });

        let rust_results = build_omnibox_suggestions_with_options(
            "rust ownership",
            "duckduckgo",
            &[],
            &[],
            &[],
            &history,
            true,
        );
        assert_eq!(rust_results[0].kind, "history");
        assert_eq!(
            rust_results[0].url,
            "https://doc.rust-lang.org/book/ch04-00-understanding-ownership.html"
        );

        let local_results = build_omnibox_suggestions_with_options(
            "localhost",
            "duckduckgo",
            &[],
            &[],
            &[],
            &history,
            true,
        );
        assert!(local_results
            .iter()
            .any(|s| s.url == "http://localhost:5173/"));
        assert!(local_results
            .iter()
            .any(|s| s.url == "http://localhost:5173/dashboard"));

        // Decimals & version numbers must resolve to search, never https://3.14
        assert_eq!(
            resolve_omnibox_input("3.14", "duckduckgo"),
            "https://duckduckgo.com/?q=3.14"
        );
        assert_eq!(
            resolve_omnibox_input("v2.1", "duckduckgo"),
            "https://duckduckgo.com/?q=v2.1"
        );
        assert_eq!(
            resolve_omnibox_input("hızlı tarayıcı", "duckduckgo"),
            "https://duckduckgo.com/?q=h%C4%B1zl%C4%B1+taray%C4%B1c%C4%B1"
        );
        assert_eq!(
            resolve_omnibox_input("türkiye.gov.tr", "duckduckgo"),
            "https://türkiye.gov.tr"
        );

        // Dangerous schemes and unsafe custom search templates must never pass through
        assert_eq!(
            resolve_omnibox_input("about:srcdoc", "duckduckgo"),
            "https://duckduckgo.com/?q=about%3Asrcdoc"
        );
        assert_eq!(
            resolve_omnibox_input("javascript:alert(1)", "duckduckgo"),
            "https://duckduckgo.com/?q=javascript%3Aalert%281%29"
        );
        assert_eq!(
            resolve_omnibox_input("https://example.com/\r\nX-Test", "duckduckgo"),
            "https://example.com/X-Test"
        );
        // URLs containing whitespace after control-char stripping fall back to search
        assert_eq!(
            resolve_omnibox_input("https://example.com/\r\nX-Test: 1", "duckduckgo"),
            "https://duckduckgo.com/?q=https%3A%2F%2Fexample.com%2FX-Test%3A+1"
        );
        let evil_custom = vec![CustomSearchEngine {
            id: "evil".into(),
            name: "Evil".into(),
            keyword: "evil".into(),
            search_url: "javascript:alert('{query}')".into(),
        }];
        assert_eq!(
            resolve_omnibox_input_with_custom("@evil test", "duckduckgo", &evil_custom),
            "https://duckduckgo.com/?q=%40evil+test"
        );
        assert_eq!(
            resolve_omnibox_input_with_custom("anything", "evil", &evil_custom),
            "https://duckduckgo.com/?q=anything"
        );
    }

    #[test]
    fn case_insensitive_url_prefixes_and_utf8_safe_subdomain_stripping() {
        assert_eq!(strip_common_subdomains("WWW.Example.com"), "Example.com");
        assert_eq!(strip_common_subdomains("M.reddit.com"), "reddit.com");
        assert_eq!(strip_common_subdomains("MOBILE.twitter.com"), "twitter.com");
        assert_eq!(strip_common_subdomains("şeker.example"), "şeker.example");

        let suggestions =
            build_omnibox_suggestions("HTTPS://EXAMPLE.COM/docs", "duckduckgo", &[], &[], &[]);
        assert!(suggestions
            .iter()
            .any(|s| s.kind == "url" && s.url == "HTTPS://EXAMPLE.COM/docs"));

        assert!(contains_ci("🦀 Rust — Güncel Rehber", "rust"));

        // Bracketed IPv6 local and global inputs
        assert!(is_local_or_ip_input("[::1]"));
        assert!(is_local_or_ip_input("[::1]:8080/api"));
        assert!(is_local_or_ip_input("[2001:db8::1]"));
        assert!(is_local_or_ip_input("[2001:db8::1]:8443/app"));
        assert!(!is_local_or_ip_input("[2001:db8::1]:abc"));
        assert!(!is_local_or_ip_input("[not-ipv6]"));
        assert_eq!(
            resolve_omnibox_input("[2001:db8::1]:8443/app", "duckduckgo"),
            "http://[2001:db8::1]:8443/app"
        );

        // Whitespace in HTTP URLs rejected by is_safe_http_url
        assert!(!is_safe_http_url("https://example.com foo"));
        assert_eq!(
            resolve_omnibox_input("https://example.com foo", "duckduckgo"),
            "https://duckduckgo.com/?q=https%3A%2F%2Fexample.com+foo"
        );

        // Thousands commas only stripped for valid \d{1,3}(,\d{3})+ groups
        assert_eq!(evaluate_safe_math("1,000 + 2,500").as_deref(), Some("3500"));
        assert_eq!(
            evaluate_safe_math("= 1,234,567.5 * 2").as_deref(),
            Some("2469135")
        );
        assert_eq!(evaluate_safe_math("1,2 + 3"), None);
        assert_eq!(evaluate_safe_math("1234,567 + 1"), None);
        assert_eq!(evaluate_safe_math("1.234,567 + 1"), None);
        assert_eq!(evaluate_safe_math("= (1, 2)"), None);

        // Unicode / Turkish case-insensitive prefix & word-boundary matching
        assert!(starts_with_ci("İstanbul Rehberi", "ist"));
        assert!(starts_with_ci(
            "TÜRKİYE Portal",
            &fold_case_query("türkiye")
        ));
        assert!(contains_word_prefix_ci(
            "Merhaba Türkiye",
            &fold_case_query("türk")
        ));
        assert!(!contains_word_prefix_ci("börek", "rek"));
        let tr_history = vec![HistoryEntry {
            id: "tr-1".into(),
            url: "https://example.com.tr/istanbul".into(),
            title: "İstanbul Haberleri — Güncel".into(),
            favicon: None,
            visit_count: 5,
            last_visited_at: now_millis(),
            workspace_id: Some("ws-default".into()),
        }];
        let tr_res = build_omnibox_suggestions_with_options(
            "istanbul",
            "duckduckgo",
            &[],
            &[],
            &[],
            &tr_history,
            true,
        );
        assert!(tr_res
            .iter()
            .any(|s| s.url == "https://example.com.tr/istanbul"));
        let tr_upper_res = build_omnibox_suggestions_with_options(
            "İSTANBUL",
            "duckduckgo",
            &[],
            &[],
            &[],
            &tr_history,
            true,
        );
        assert!(tr_upper_res
            .iter()
            .any(|s| s.url == "https://example.com.tr/istanbul"));

        // Custom search engine without `{query}` placeholder appends encoded query cleanly
        let no_placeholder = vec![CustomSearchEngine {
            id: "kagi".into(),
            name: "Kagi".into(),
            keyword: "kg".into(),
            search_url: "https://kagi.com/search".into(),
        }];
        assert_eq!(
            resolve_omnibox_input_with_custom("!kg rust async", "duckduckgo", &no_placeholder),
            "https://kagi.com/search?q=rust+async"
        );
        assert_eq!(
            resolve_omnibox_input_with_custom("rust async", "kagi", &no_placeholder),
            "https://kagi.com/search?q=rust+async"
        );
    }

    #[test]
    fn is_safe_http_url_rejects_hostless_urls_and_bounded_history_caps_suggestions() {
        assert!(!is_safe_http_url("http://"));
        assert!(!is_safe_http_url("https://"));
        assert!(!is_safe_http_url("https://:8080"));
        assert!(!is_safe_http_url("http://user@:8080"));
        assert!(is_safe_http_url("https://example.com"));
        assert!(is_safe_http_url("https://kagi.com/search?q={query}"));

        // Hostless `https://` input falls back to search rather than navigating to broken URL
        let resolved = resolve_omnibox_input("https://", "duckduckgo");
        assert!(resolved.starts_with("https://duckduckgo.com/?q="));

        // 200 history entries on a single host + other hosts -> bounded top-8 with 3-per-host cap
        let now = now_millis();
        let mut hist = Vec::new();
        for i in 0..200 {
            hist.push(HistoryEntry {
                id: format!("gh-{i}"),
                url: format!("https://github.com/org/repo-{i}"),
                title: format!("Alpha Repo {i}"),
                favicon: None,
                visit_count: 100 + i as u32,
                last_visited_at: now,
                workspace_id: Some("ws-default".into()),
            });
        }
        for i in 0..10 {
            hist.push(HistoryEntry {
                id: format!("docs-{i}"),
                url: format!("https://docs{i}.example.org/alpha"),
                title: format!("Alpha Docs {i}"),
                favicon: None,
                visit_count: 5,
                last_visited_at: now,
                workspace_id: Some("ws-default".into()),
            });
        }
        let suggs = build_omnibox_suggestions("alpha", "duckduckgo", &[], &[], &hist);
        assert_eq!(suggs.len(), 8);
        let gh_count = suggs
            .iter()
            .filter(|s| s.kind == "history" && s.url.contains("github.com"))
            .count();
        assert!(gh_count <= 3);
        let docs_count = suggs
            .iter()
            .filter(|s| s.kind == "history" && s.url.contains("example.org"))
            .count();
        assert!(docs_count >= 1);
    }
}
