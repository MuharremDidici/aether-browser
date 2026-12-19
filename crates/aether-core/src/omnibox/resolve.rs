use super::matching::starts_with_ascii_ci;
use crate::models::{CustomSearchEngine, INTERNAL_NEW_TAB_URL};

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

pub(super) fn encode_query(q: &str) -> String {
    url::form_urlencoded::byte_serialize(q.as_bytes()).collect()
}

fn is_ipv4_host(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| p.parse::<u8>().is_ok())
}

pub(super) fn is_safe_http_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some_and(|h| !h.is_empty())
}

pub(super) fn is_local_or_ip_input(trimmed: &str) -> bool {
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

pub(super) fn is_domain_like_input(trimmed: &str) -> bool {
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
pub(super) fn format_custom_search_url(search_url: &str, query: &str) -> String {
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
