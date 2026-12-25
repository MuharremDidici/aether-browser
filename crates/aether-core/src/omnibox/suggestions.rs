use super::matching::{
    capitalize_site_label, contains_ci, extract_clean_host, fold_case_query, normalize_dedupe_url,
    score_candidate, starts_with_ascii_ci, starts_with_ci, strip_common_subdomains, CandidateMeta,
    ParsedCandidateUrl,
};
use super::math::evaluate_safe_math;
use super::resolve::{
    encode_query, format_custom_search_url, is_domain_like_input, is_local_or_ip_input,
    is_safe_http_url, resolve_omnibox_input_with_custom, BANG_DEFINITIONS,
};
use crate::models::{
    now_millis, Bookmark, CustomSearchEngine, HistoryEntry, OmniboxSuggestion, Tab,
    INTERNAL_PROTOCOL,
};
use crate::storage::is_transient_auth_or_redirect_url;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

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

pub(crate) fn build_omnibox_suggestions_with_options(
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
        || starts_with_ascii_ci(q, "aether://")
        || q.eq_ignore_ascii_case("about:blank")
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
