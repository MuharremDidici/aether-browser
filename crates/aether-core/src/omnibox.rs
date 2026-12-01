use crate::models::{
    Bookmark, CustomSearchEngine, HistoryEntry, OmniboxSuggestion, Tab, INTERNAL_NEW_TAB_URL,
    INTERNAL_PROTOCOL,
};
use std::cmp::Reverse;
use std::collections::HashSet;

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
    BangDef { bang: "!g", name: "Google", template: "https://www.google.com/search?q={query}" },
    BangDef { bang: "!ddg", name: "DuckDuckGo", template: "https://duckduckgo.com/?q={query}" },
    BangDef { bang: "!gh", name: "GitHub", template: "https://github.com/search?q={query}" },
    BangDef { bang: "!yt", name: "YouTube", template: "https://www.youtube.com/results?search_query={query}" },
    BangDef { bang: "!w", name: "Wikipedia", template: "https://en.wikipedia.org/wiki/Special:Search?search={query}" },
    BangDef { bang: "!mdn", name: "MDN Web Docs", template: "https://developer.mozilla.org/en-US/search?q={query}" },
    BangDef { bang: "!npm", name: "npm", template: "https://www.npmjs.com/search?q={query}" },
    BangDef { bang: "!so", name: "Stack Overflow", template: "https://stackoverflow.com/search?q={query}" },
    BangDef { bang: "!r", name: "Reddit", template: "https://www.reddit.com/search/?q={query}" },
    BangDef { bang: "!a", name: "Amazon", template: "https://www.amazon.com/s?k={query}" },
];

fn encode_query(q: &str) -> String {
    url::form_urlencoded::byte_serialize(q.as_bytes()).collect()
}

fn is_ipv4_host(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| p.parse::<u8>().is_ok())
}

fn is_local_or_ip_input(trimmed: &str) -> bool {
    if trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("[::1]") {
        return true;
    }
    let host = lower
        .split(&[':', '/', '?', '#'][..])
        .next()
        .unwrap_or("");
    host == "localhost" || is_ipv4_host(host)
}

/// Resolves Omnibox input into a navigable URL (internal page, bang, direct URL, localhost, or search).
pub fn resolve_omnibox_input(raw_input: &str, default_search_engine_id: &str) -> String {
    resolve_omnibox_input_with_custom(raw_input, default_search_engine_id, &[])
}

/// Resolves Omnibox input while also honoring user-defined custom search engines and `@`/`!` keywords.
pub fn resolve_omnibox_input_with_custom(
    raw_input: &str,
    default_search_engine_id: &str,
    custom_engines: &[CustomSearchEngine],
) -> String {
    let trimmed = raw_input.trim();
    if trimmed.is_empty() {
        return INTERNAL_NEW_TAB_URL.to_string();
    }
    if trimmed.starts_with(INTERNAL_PROTOCOL) || trimmed.starts_with("about:") {
        return trimmed.to_string();
    }

    // Custom search engine keyword prefix (e.g. "crates tokio", "@crates tokio", or "!crates tokio")
    if let Some((prefix, rest)) = trimmed.split_once(char::is_whitespace) {
        let key = prefix
            .trim_start_matches(&['!', '@'][..])
            .to_ascii_lowercase();
        let query = rest.trim();
        if !query.is_empty() && !key.is_empty() {
            if let Some(custom) = custom_engines
                .iter()
                .find(|e| e.keyword.trim_start_matches(&['!', '@'][..]).eq_ignore_ascii_case(&key))
            {
                return custom.search_url.replace("{query}", &encode_query(query));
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
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return trimmed.to_string();
    }

    // Exact localhost or IPv4 (never matches "localhost-foo")
    if is_local_or_ip_input(trimmed) {
        return format!("http://{trimmed}");
    }

    // Domain-like token without whitespace (e.g. github.com/rust-lang)
    if !trimmed.chars().any(char::is_whitespace) && trimmed.contains('.') {
        let host_part = trimmed.split(&['/', '?', '#'][..]).next().unwrap_or("");
        if host_part.len() >= 3
            && !host_part.starts_with('.')
            && !host_part.ends_with('.')
            && host_part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == ':')
        {
            return format!("https://{trimmed}");
        }
    }

    if let Some(custom) = custom_engines
        .iter()
        .find(|e| e.id == default_search_engine_id)
    {
        return custom.search_url.replace("{query}", &encode_query(trimmed));
    }

    let engine = SEARCH_ENGINES
        .iter()
        .find(|e| e.id == default_search_engine_id)
        .unwrap_or(&SEARCH_ENGINES[0]);
    engine.template.replace("{query}", &encode_query(trimmed))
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
    let cleaned: String = body.chars().filter(|&c| c != ',').collect();
    if cleaned.is_empty() {
        return None;
    }
    if !cleaned
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '*' | '/' | '(' | ')' | '.' | '^' | '%' | ' '))
    {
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
        left = if op == '+' { left + right } else { left - right };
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
            score: 1000,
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
                    url: custom
                        .search_url
                        .replace("{query}", &encode_query(rest_query)),
                    favicon: None,
                    tab_id: None,
                    score: 920,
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
                    score: 900,
                });
            }
        }
    }

    let lower = q.to_ascii_lowercase();

    for tab in tabs {
        if exclude_private && tab.is_private {
            continue;
        }
        if tab.title.to_ascii_lowercase().contains(&lower)
            || tab.url.to_ascii_lowercase().contains(&lower)
        {
            out.push(OmniboxSuggestion {
                kind: "tab".into(),
                title: tab.title.clone(),
                subtitle: Some(format!("Switch to tab · {}", tab.url)),
                url: tab.url.clone(),
                favicon: if tab.favicon.is_empty() {
                    None
                } else {
                    Some(tab.favicon.clone())
                },
                tab_id: Some(tab.id.clone()),
                score: 800,
            });
        }
    }

    for bm in bookmarks {
        if bm.title.to_ascii_lowercase().contains(&lower)
            || bm.url.to_ascii_lowercase().contains(&lower)
        {
            out.push(OmniboxSuggestion {
                kind: "bookmark".into(),
                title: bm.title.clone(),
                subtitle: Some(bm.url.clone()),
                url: bm.url.clone(),
                favicon: bm.favicon.clone(),
                tab_id: None,
                score: 700,
            });
        }
    }

    for h in history.iter().take(6) {
        if h.title.to_ascii_lowercase().contains(&lower)
            || h.url.to_ascii_lowercase().contains(&lower)
        {
            out.push(OmniboxSuggestion {
                kind: "history".into(),
                title: h.title.clone(),
                subtitle: Some(h.url.clone()),
                url: h.url.clone(),
                favicon: h.favicon.clone(),
                tab_id: None,
                score: 600 + (h.visit_count.min(50) as i32),
            });
        }
    }

    let resolved = resolve_omnibox_input_with_custom(q, default_search_engine_id, custom_engines);
    let is_url = q.starts_with("http://")
        || q.starts_with("https://")
        || is_local_or_ip_input(q)
        || (!q.chars().any(char::is_whitespace) && q.contains('.'));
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
        score: 500,
    });

    out.sort_by_key(|s| Reverse(s.score));
    let mut seen = HashSet::new();
    out.retain(|s| seen.insert(format!("{}:{}", s.kind, s.url)));
    out.truncate(8);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_urls_localhost_bangs_custom_and_search() {
        assert_eq!(resolve_omnibox_input("github.com", "duckduckgo"), "https://github.com");
        assert_eq!(resolve_omnibox_input("localhost:5173", "duckduckgo"), "http://localhost:5173");
        assert_eq!(resolve_omnibox_input("localhost/api", "duckduckgo"), "http://localhost/api");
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
        assert_eq!(evaluate_safe_math("= (128 * 4) / 16").as_deref(), Some("32"));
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
        assert!(suggestions.iter().any(|s| s.tab_id.as_deref() == Some("pub")));
        assert!(!suggestions.iter().any(|s| s.tab_id.as_deref() == Some("priv")));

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
}
