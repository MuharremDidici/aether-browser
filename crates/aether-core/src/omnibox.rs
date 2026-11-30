use crate::models::{
    Bookmark, CustomSearchEngine, HistoryEntry, OmniboxSuggestion, Tab, INTERNAL_NEW_TAB_URL,
    INTERNAL_PROTOCOL,
};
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

/// Resolves Omnibox input into a navigable URL (internal page, bang, direct URL, localhost, or search).
pub fn resolve_omnibox_input(raw_input: &str, default_search_engine_id: &str) -> String {
    resolve_omnibox_input_with_custom(raw_input, default_search_engine_id, &[])
}

/// Resolves Omnibox input while also honoring user-defined custom search engines and keywords.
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

    // Custom search engine keyword prefix (e.g. "crates tokio" or "!crates tokio")
    if let Some((prefix, rest)) = trimmed.split_once(char::is_whitespace) {
        let key = prefix.trim_start_matches('!').to_ascii_lowercase();
        let query = rest.trim();
        if !query.is_empty() {
            if let Some(custom) = custom_engines
                .iter()
                .find(|e| e.keyword.eq_ignore_ascii_case(&key))
            {
                return custom.search_url.replace("{query}", &encode_query(query));
            }
        }
    }

    // Bang syntax: "!gh rust webview2"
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

    // Localhost or IPv4
    if lower.starts_with("localhost")
        || trimmed
            .split(&[':', '/'][..])
            .next()
            .map(|host| {
                let parts: Vec<&str> = host.split('.').collect();
                parts.len() == 4 && parts.iter().all(|p| p.parse::<u8>().is_ok())
            })
            .unwrap_or(false)
    {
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
pub fn evaluate_safe_math(expr: &str) -> Option<String> {
    let cleaned: String = expr.trim().chars().filter(|&c| c != ',').collect();
    if cleaned.is_empty() {
        return None;
    }
    if !cleaned
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '*' | '/' | '(' | ')' | '.' | '^' | '%' | ' '))
    {
        return None;
    }
    if !cleaned.chars().any(|c| matches!(c, '+' | '-' | '*' | '/' | '^' | '%')) {
        return None;
    }

    let tokens = tokenize_math(&cleaned)?;
    if tokens.len() < 3 {
        return None;
    }

    let mut pos = 0usize;
    let val = parse_expr(&tokens, &mut pos)?;
    if pos != tokens.len() || !val.is_finite() {
        return None;
    }
    if (val - val.trunc()).abs() < 1e-12 {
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

fn parse_expr(toks: &[MathTok], pos: &mut usize) -> Option<f64> {
    let mut left = parse_term(toks, pos)?;
    while let Some(MathTok::Op(op @ ('+' | '-'))) = toks.get(*pos) {
        let op = *op;
        *pos += 1;
        let right = parse_term(toks, pos)?;
        left = if op == '+' { left + right } else { left - right };
    }
    Some(left)
}

fn parse_term(toks: &[MathTok], pos: &mut usize) -> Option<f64> {
    let mut left = parse_power(toks, pos)?;
    while let Some(MathTok::Op(op @ ('*' | '/' | '%'))) = toks.get(*pos) {
        let op = *op;
        *pos += 1;
        let right = parse_power(toks, pos)?;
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
    }
    Some(left)
}

fn parse_power(toks: &[MathTok], pos: &mut usize) -> Option<f64> {
    let base = parse_unary(toks, pos)?;
    if let Some(MathTok::Op('^')) = toks.get(*pos) {
        *pos += 1;
        let exp = parse_power(toks, pos)?;
        return Some(base.powf(exp));
    }
    Some(base)
}

fn parse_unary(toks: &[MathTok], pos: &mut usize) -> Option<f64> {
    match toks.get(*pos) {
        Some(MathTok::Op('-')) => {
            *pos += 1;
            Some(-parse_unary(toks, pos)?)
        }
        Some(MathTok::Op('+')) => {
            *pos += 1;
            parse_unary(toks, pos)
        }
        Some(MathTok::Op('(')) => {
            *pos += 1;
            let v = parse_expr(toks, pos)?;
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
            url: resolve_omnibox_input(q, default_search_engine_id),
            favicon: None,
            tab_id: None,
            score: 1000,
        });
    }

    if q.starts_with('!') {
        let prefix = q.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
        for bang in BANG_DEFINITIONS {
            if bang.bang.starts_with(&prefix) {
                let rest = q.strip_prefix(bang.bang).unwrap_or("").trim();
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
        if tab.title.to_ascii_lowercase().contains(&lower)
            || tab.url.to_ascii_lowercase().contains(&lower)
        {
            out.push(OmniboxSuggestion {
                kind: "tab".into(),
                title: tab.title.clone(),
                subtitle: Some(format!("Switch to tab · {}", tab.url)),
                url: tab.url.clone(),
                favicon: if tab.favicon.is_empty() { None } else { Some(tab.favicon.clone()) },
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

    let resolved = resolve_omnibox_input(q, default_search_engine_id);
    let is_url = q.starts_with("http://")
        || q.starts_with("https://")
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

    out.sort_by(|a, b| b.score.cmp(&a.score));
    let mut seen = HashSet::new();
    out.retain(|s| seen.insert(format!("{}:{}", s.kind, s.url)));
    out.truncate(8);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_urls_localhost_bangs_and_search() {
        assert_eq!(resolve_omnibox_input("github.com", "duckduckgo"), "https://github.com");
        assert_eq!(resolve_omnibox_input("localhost:5173", "duckduckgo"), "http://localhost:5173");
        assert_eq!(
            resolve_omnibox_input("!gh rust wry", "duckduckgo"),
            "https://github.com/search?q=rust+wry"
        );
        assert_eq!(
            resolve_omnibox_input("best rust browser", "google"),
            "https://www.google.com/search?q=best+rust+browser"
        );
    }

    #[test]
    fn evaluates_safe_math_and_rejects_injection() {
        assert_eq!(evaluate_safe_math("2 + 2 * 10").as_deref(), Some("22"));
        assert_eq!(evaluate_safe_math("(3 + 5) ^ 2 / 4").as_deref(), Some("16"));
        assert_eq!(evaluate_safe_math("process.exit(1)"), None);
        assert_eq!(evaluate_safe_math("1 / 0"), None);
    }
}
