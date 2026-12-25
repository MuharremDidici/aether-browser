use super::matching::{
    contains_ci, fold_case_query, score_candidate, CandidateMeta, ParsedCandidateUrl,
};
use super::suggestions_builders::{
    consider_domain_candidate, push_bang_suggestions, push_calculator_suggestion,
    push_fallback_and_finalize, push_ranked_history_hits, push_synthesized_domain_entries,
    DomainAgg, DomainObservation,
};
use crate::models::{
    now_millis, Bookmark, CustomSearchEngine, HistoryEntry, OmniboxSuggestion, Tab,
    INTERNAL_PROTOCOL,
};
use crate::storage::is_transient_auth_or_redirect_url;
use std::collections::{HashMap, HashSet};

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
    push_calculator_suggestion(&mut out, q, default_search_engine_id, custom_engines);
    push_bang_suggestions(&mut out, q, custom_engines);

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

    for tab in tabs {
        if (exclude_private && tab.is_private)
            || !is_ws_allowed(Some(&tab.workspace_id))
            || quick_miss(&tab.url, &tab.title)
        {
            continue;
        }
        let is_transient = (!explicit_auth_query || single_domain_query)
            && is_transient_auth_or_redirect_url(&tab.url);
        let parsed = ParsedCandidateUrl::parse(&tab.url);
        if !tab.url.starts_with(INTERNAL_PROTOCOL) {
            consider_domain_candidate(
                &mut domain_aggs,
                single_domain_query,
                tokens[0],
                ws_ctx,
                DomainObservation {
                    parsed: &parsed,
                    is_transient,
                    visits: 2,
                    visited_at: tab.last_active_at,
                    favicon: (!tab.favicon.is_empty()).then_some(&tab.favicon),
                    source_ws: Some(&tab.workspace_id),
                },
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
                favicon: (!tab.favicon.is_empty()).then(|| tab.favicon.clone()),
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
        consider_domain_candidate(
            &mut domain_aggs,
            single_domain_query,
            tokens[0],
            ws_ctx,
            DomainObservation {
                parsed: &parsed,
                is_transient,
                visits: 3,
                visited_at: bm.created_at,
                favicon: bm.favicon.as_ref(),
                source_ws: None,
            },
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
        if !exclude_private
            || !is_ws_allowed(h.workspace_id.as_deref())
            || quick_miss(&h.url, &h.title)
        {
            continue;
        }
        let is_transient = (!explicit_auth_query || single_domain_query)
            && is_transient_auth_or_redirect_url(&h.url);
        if !explicit_auth_query && is_transient {
            continue;
        }
        let eff_ws = h.workspace_id.as_deref().unwrap_or("ws-default");
        let parsed = ParsedCandidateUrl::parse(&h.url);
        consider_domain_candidate(
            &mut domain_aggs,
            single_domain_query,
            tokens[0],
            ws_ctx,
            DomainObservation {
                parsed: &parsed,
                is_transient,
                visits: h.visit_count,
                visited_at: h.last_visited_at,
                favicon: h.favicon.as_ref(),
                source_ws: Some(eff_ws),
            },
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

    push_ranked_history_hits(&mut out, history, hist_hits);
    push_synthesized_domain_entries(&mut out, domain_aggs, &lower, ws_ctx);
    push_fallback_and_finalize(out, q, default_search_engine_id, custom_engines)
}
