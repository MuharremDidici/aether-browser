use super::matching::{
    capitalize_site_label, extract_clean_host, normalize_dedupe_url, starts_with_ci,
    strip_common_subdomains, ParsedCandidateUrl,
};
use super::math::evaluate_safe_math;
use super::resolve::{
    encode_query, format_custom_search_url, is_domain_like_input, is_local_or_ip_input,
    is_safe_http_url, resolve_omnibox_input_with_custom, BANG_DEFINITIONS,
};
use super::suggestions::OmniboxWorkspaceContext;
use crate::models::{CustomSearchEngine, HistoryEntry, OmniboxSuggestion};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Default)]
pub(super) struct DomainAgg {
    origin_url: String,
    clean_host: String,
    total_visits: u32,
    latest_at: u64,
    favicon: Option<String>,
    in_active_ws: bool,
    workspace_id: Option<String>,
}

pub(super) struct DomainObservation<'a> {
    pub parsed: &'a ParsedCandidateUrl<'a>,
    pub is_transient: bool,
    pub visits: u32,
    pub visited_at: u64,
    pub favicon: Option<&'a String>,
    pub source_ws: Option<&'a str>,
}

pub(super) fn push_calculator_suggestion(
    out: &mut Vec<OmniboxSuggestion>,
    q: &str,
    default_search_engine_id: &str,
    custom_engines: &[CustomSearchEngine],
) {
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
}

pub(super) fn push_bang_suggestions(
    out: &mut Vec<OmniboxSuggestion>,
    q: &str,
    custom_engines: &[CustomSearchEngine],
) {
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
}

pub(super) fn consider_domain_candidate(
    domain_aggs: &mut HashMap<String, DomainAgg>,
    single_domain_query: bool,
    first_token: &str,
    ws_ctx: &OmniboxWorkspaceContext<'_>,
    obs: DomainObservation<'_>,
) {
    if !single_domain_query || obs.is_transient {
        return;
    }
    let scheme = obs.parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return;
    }
    let host = obs.parsed.host_raw();
    if host.is_empty() {
        return;
    }
    let clean_slice = strip_common_subdomains(host);
    if clean_slice.is_empty() || !starts_with_ci(clean_slice, first_token) {
        return;
    }
    let host_low = host.to_ascii_lowercase();
    let clean = strip_common_subdomains(&host_low).to_string();
    let origin_url = if let Some(port) = obs.parsed.port() {
        format!("{scheme}://{host_low}:{port}/")
    } else {
        format!("{scheme}://{host_low}/")
    };
    let in_active = ws_ctx
        .active_workspace_id
        .map(|active| obs.source_ws.unwrap_or("ws-default") == active)
        .unwrap_or(false);
    let entry = domain_aggs
        .entry(clean.clone())
        .or_insert_with(|| DomainAgg {
            origin_url: origin_url.clone(),
            clean_host: clean,
            total_visits: 0,
            latest_at: 0,
            favicon: None,
            in_active_ws: in_active,
            workspace_id: obs.source_ws.map(str::to_string),
        });
    if in_active {
        entry.in_active_ws = true;
        entry.workspace_id = ws_ctx
            .active_workspace_id
            .map(str::to_string)
            .or_else(|| obs.source_ws.map(str::to_string));
    } else if entry.workspace_id.is_none() {
        entry.workspace_id = obs.source_ws.map(str::to_string);
    }
    if scheme == "https" && entry.origin_url.starts_with("http://") {
        entry.origin_url = origin_url;
    }
    entry.total_visits = entry.total_visits.saturating_add(obs.visits.max(1));
    if obs.visited_at > entry.latest_at {
        entry.latest_at = obs.visited_at;
    }
    if entry.favicon.is_none() {
        if let Some(fav) = obs.favicon {
            if !fav.is_empty() {
                entry.favicon = Some(fav.clone());
            }
        }
    }
}

pub(super) fn push_ranked_history_hits(
    out: &mut Vec<OmniboxSuggestion>,
    history: &[HistoryEntry],
    mut hist_hits: Vec<(i32, usize)>,
) {
    if hist_hits.is_empty() {
        return;
    }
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

pub(super) fn push_synthesized_domain_entries(
    out: &mut Vec<OmniboxSuggestion>,
    domain_aggs: HashMap<String, DomainAgg>,
    lower: &str,
    ws_ctx: &OmniboxWorkspaceContext<'_>,
) {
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
}

pub(super) fn push_fallback_and_finalize(
    mut out: Vec<OmniboxSuggestion>,
    q: &str,
    default_search_engine_id: &str,
    custom_engines: &[CustomSearchEngine],
) -> Vec<OmniboxSuggestion> {
    let resolved = resolve_omnibox_input_with_custom(q, default_search_engine_id, custom_engines);
    let is_url = super::matching::starts_with_ascii_ci(q, "http://")
        || super::matching::starts_with_ascii_ci(q, "https://")
        || super::matching::starts_with_ascii_ci(q, "aether://")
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
