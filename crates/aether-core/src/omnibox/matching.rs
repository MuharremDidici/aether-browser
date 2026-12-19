pub(super) fn strip_common_subdomains(host: &str) -> &str {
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

pub(super) fn fold_case_query(q: &str) -> String {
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

pub(super) fn contains_ci(haystack: &str, needle_folded: &str) -> bool {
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

pub(super) fn starts_with_ci(haystack: &str, prefix_folded: &str) -> bool {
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

pub(super) fn starts_with_ascii_ci(haystack: &str, prefix_lower: &str) -> bool {
    let p = prefix_lower.as_bytes();
    haystack
        .as_bytes()
        .get(..p.len())
        .map(|head| head.eq_ignore_ascii_case(p))
        .unwrap_or(false)
}

pub(super) fn contains_word_prefix_ci(text: &str, token_folded: &str) -> bool {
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

pub(super) struct FastUrlParts<'a> {
    pub(super) scheme: &'a str,
    pub(super) host: &'a str,
    pub(super) path: &'a str,
    pub(super) query: &'a str,
}

/// Fast single-pass ASCII URL slicer for standard `http://` and `https://` URLs without ports
/// or percent-encoded/non-ASCII hosts. Returns `None` for unusual URLs so callers fall back
/// to `url::Url::parse` only when strictly needed.
pub(super) fn split_http_url_fast(raw: &str) -> Option<FastUrlParts<'_>> {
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

pub(super) enum ParsedCandidateUrl<'a> {
    Fast(FastUrlParts<'a>),
    Full(Option<url::Url>),
}

impl<'a> ParsedCandidateUrl<'a> {
    pub(super) fn parse(raw_url: &'a str) -> Self {
        if let Some(fast) = split_http_url_fast(raw_url) {
            Self::Fast(fast)
        } else {
            Self::Full(url::Url::parse(raw_url).ok())
        }
    }

    pub(super) fn scheme(&self) -> &str {
        match self {
            Self::Fast(f) => f.scheme,
            Self::Full(Some(u)) => u.scheme(),
            Self::Full(None) => "",
        }
    }

    pub(super) fn host_raw(&self) -> &str {
        match self {
            Self::Fast(f) => f.host,
            Self::Full(Some(u)) => u.host_str().unwrap_or(""),
            Self::Full(None) => "",
        }
    }

    pub(super) fn port(&self) -> Option<u16> {
        match self {
            Self::Fast(_) => None,
            Self::Full(Some(u)) => u.port(),
            Self::Full(None) => None,
        }
    }

    pub(super) fn path(&self) -> &str {
        match self {
            Self::Fast(f) => f.path,
            Self::Full(Some(u)) => u.path(),
            Self::Full(None) => "",
        }
    }

    pub(super) fn query(&self) -> &str {
        match self {
            Self::Fast(f) => f.query,
            Self::Full(Some(u)) => u.query().unwrap_or(""),
            Self::Full(None) => "",
        }
    }
}

pub(super) fn normalize_dedupe_url(raw: &str) -> String {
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

pub(super) fn extract_clean_host(raw_url: &str) -> String {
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

pub(super) fn capitalize_site_label(clean_host: &str) -> String {
    let primary = clean_host.split('.').next().unwrap_or(clean_host);
    let mut chars = primary.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
        None => clean_host.to_string(),
    }
}

pub(super) struct CandidateMeta<'a> {
    pub(super) url: &'a str,
    pub(super) parsed: &'a ParsedCandidateUrl<'a>,
    pub(super) title: &'a str,
    pub(super) visit_count: u32,
    pub(super) last_visited_at: u64,
}

pub(super) fn score_candidate(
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
