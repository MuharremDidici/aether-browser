pub(super) fn contains_ascii_ci(haystack: &str, needle_lower: &str) -> bool {
    let n = needle_lower.as_bytes();
    if n.is_empty() {
        return true;
    }
    let h = haystack.as_bytes();
    if h.len() < n.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

fn split_host_path_query_fast(raw_url: &str) -> Option<(&str, &str, &str)> {
    let sep = raw_url.find("://")?;
    let rest = &raw_url[sep + 3..];
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    if authority.is_empty() || !authority.is_ascii() {
        return None;
    }
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, hp)| hp)
        .unwrap_or(authority);
    let host = if let Some(inner) = host_port.strip_prefix('[') {
        let close = inner.find(']')?;
        &host_port[..close + 2]
    } else {
        host_port.split(':').next().unwrap_or(host_port)
    };
    let after_auth = &rest[auth_end..];
    let frag_pos = after_auth.find('#').unwrap_or(after_auth.len());
    let pq = &after_auth[..frag_pos];
    let (path, query) = match pq.find('?') {
        Some(q_pos) => (&pq[..q_pos], &pq[q_pos + 1..]),
        None => (pq, ""),
    };
    Some((host, path, query))
}

/// Returns true for transient OAuth, SSO, cookie-sync, consent, and anti-bot bounce URLs
/// that should not pollute browser history or omnibox autocomplete.
pub fn is_transient_auth_or_redirect_url(raw_url: &str) -> bool {
    let (host, path, query) = match split_host_path_query_fast(raw_url) {
        Some(parts) => parts,
        None => {
            let Ok(parsed) = url::Url::parse(raw_url) else {
                return false;
            };
            let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
            let path = parsed.path().to_ascii_lowercase();
            let query = parsed.query().unwrap_or("").to_ascii_lowercase();
            return check_transient_parts(&host, &path, &query);
        }
    };
    check_transient_parts(host, path, query)
}

fn check_transient_parts(host: &str, path: &str, query: &str) -> bool {
    if host.eq_ignore_ascii_case("gds.google.com")
        || host.eq_ignore_ascii_case("consent.google.com")
        || host.eq_ignore_ascii_case("consent.youtube.com")
        || host.eq_ignore_ascii_case("accounts.youtube.com")
    {
        return true;
    }

    if host
        .get(..16)
        .map(|p| p.eq_ignore_ascii_case("accounts.google."))
        .unwrap_or(false)
        && (contains_ascii_ci(path, "/setsid")
            || contains_ascii_ci(path, "/checkcookie")
            || contains_ascii_ci(path, "/servicelogin")
            || contains_ascii_ci(path, "/passivelogin")
            || contains_ascii_ci(path, "/mergesession")
            || contains_ascii_ci(path, "/rotatecookies")
            || contains_ascii_ci(path, "/v3/signin")
            || contains_ascii_ci(path, "/o/oauth")
            || contains_ascii_ci(path, "/signin/"))
    {
        return true;
    }

    if host.eq_ignore_ascii_case("login.live.com") && contains_ascii_ci(path, "/ppsecure") {
        return true;
    }
    if host.eq_ignore_ascii_case("login.microsoftonline.com") && contains_ascii_ci(path, "/oauth2")
    {
        return true;
    }
    if host.eq_ignore_ascii_case("appleid.apple.com") && contains_ascii_ci(path, "/auth/authorize")
    {
        return true;
    }

    const PATTERNS: &[&str] = &[
        "/accounts/setsid",
        "/accounts/checkcookie",
        "action_handle_signin",
        "/oauth/authorize",
        "/oauth2/authorize",
        "/oauth/callback",
        "/oauth2/callback",
        "/auth/callback",
        "/sso/callback",
        "/saml/acs",
        "/cdn-cgi/challenge",
        "/cdn-cgi/l/chk_",
    ];

    PATTERNS
        .iter()
        .any(|pat| contains_ascii_ci(path, pat) || contains_ascii_ci(query, pat))
}

pub(super) fn is_allowed_history_url(url: &str) -> bool {
    let trimmed = url.trim();
    !trimmed.is_empty()
        && !trimmed.chars().any(char::is_control)
        && (trimmed
            .get(..7)
            .map(|p| p.eq_ignore_ascii_case("http://"))
            .unwrap_or(false)
            || trimmed
                .get(..8)
                .map(|p| p.eq_ignore_ascii_case("https://"))
                .unwrap_or(false))
}

pub(super) fn normalize_host(input: &str) -> String {
    let trimmed = input.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return String::new();
    }
    let candidate = if trimmed.contains("://") {
        trimmed.clone()
    } else {
        format!("https://{trimmed}")
    };
    if let Ok(parsed) = url::Url::parse(&candidate) {
        if let Some(host) = parsed.host_str() {
            return host.trim_end_matches('.').to_ascii_lowercase();
        }
    }
    trimmed
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .split(['/', '?', '#', ':'])
        .next()
        .unwrap_or("")
        .trim_end_matches('.')
        .to_ascii_lowercase()
}
