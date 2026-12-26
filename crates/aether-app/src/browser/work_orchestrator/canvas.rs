//! Aether Work LLM JSON parsing, truncated-row recovery, Turkish-aware entity/link binding,
//! and citation-preserving `WorkCanvas` construction.

use super::{
    sanitize_single_line, truncate_chars, WorkSourceMeta, MAX_CANVAS_COLUMNS, MAX_CANVAS_ROWS,
    MAX_CELL_CHARS, MAX_QUOTE_CHARS,
};
use crate::browser::work_json_recovery::parse_or_recover_work_json;
use crate::webview2_hooks::WorkExtractedLink;
use aether_pilot::{ComparisonCell, SourceCitation, WorkCanvas, WorkCanvasBuilder};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use url::Url;

/// Validates that a citation URL uses strictly `http://` or `https://` with a non-empty host.
pub(super) fn sanitize_citation_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return None;
    }
    Some(parsed.to_string())
}

fn collect_allowed_citation_urls(sources: &[WorkSourceMeta]) -> HashSet<String> {
    let mut allowed = HashSet::new();
    for src in sources {
        if let Some(u) = sanitize_citation_url(&src.url) {
            allowed.insert(u);
        }
        for link in &src.links {
            if let Some(u) = sanitize_citation_url(&link.url) {
                allowed.insert(u);
            }
        }
    }
    allowed
}

fn parse_citations_array(val: Option<&Value>, sources: &[WorkSourceMeta]) -> Vec<SourceCitation> {
    let Some(arr) = val.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let allowed_urls = collect_allowed_citation_urls(sources);
    let mut out = Vec::new();
    for item in arr.iter().take(4) {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let raw_url = obj.get("url").and_then(|v| v.as_str()).unwrap_or("");
        let Some(url) = sanitize_citation_url(raw_url) else {
            continue;
        };
        // Disallow ungrounded LLM-emitted http(s) citations not backed by extracted source tabs/links.
        if !allowed_urls.contains(&url) {
            continue;
        }
        let matched = sources.iter().find(|s| s.url == url);
        let tab_id = obj
            .get("tabId")
            .or_else(|| obj.get("tab_id"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| sanitize_single_line(s, 80))
            .or_else(|| matched.map(|s| s.tab_id.clone()))
            .unwrap_or_default();
        let raw_title = obj
            .get("title")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| matched.map(|s| s.title.as_str()))
            .unwrap_or(url.as_str());
        let title = sanitize_single_line(raw_title, 120);
        let raw_quote = obj
            .get("quote")
            .or_else(|| obj.get("excerpt"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let excerpt = sanitize_single_line(raw_quote, MAX_QUOTE_CHARS);
        out.push(SourceCitation {
            tab_id,
            url,
            title,
            excerpt,
        });
    }
    out
}

fn looks_like_raw_json(raw: &str) -> bool {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    trimmed.starts_with('{')
        || lower.starts_with("```json")
        || trimmed.contains("\"rows\":")
        || trimmed.contains("\"columns\":")
}

fn parse_cell_value(raw_cell: &Value, sources: &[WorkSourceMeta]) -> ComparisonCell {
    if let Some(cell_obj) = raw_cell.as_object() {
        let raw_val = cell_obj.get("value").and_then(|v| v.as_str()).unwrap_or("");
        let citations = parse_citations_array(cell_obj.get("citations"), sources);
        ComparisonCell {
            value: strip_link_id_markers(&sanitize_single_line(raw_val, MAX_CELL_CHARS)),
            citations,
        }
    } else if let Some(s) = raw_cell.as_str() {
        ComparisonCell {
            value: strip_link_id_markers(&sanitize_single_line(s, MAX_CELL_CHARS)),
            citations: Vec::new(),
        }
    } else {
        ComparisonCell {
            value: strip_link_id_markers(&sanitize_single_line(
                &raw_cell.to_string(),
                MAX_CELL_CHARS,
            )),
            citations: Vec::new(),
        }
    }
}

fn build_fallback_work_canvas(
    goal: &str,
    raw_reply: &str,
    sources: &[WorkSourceMeta],
) -> WorkCanvas {
    let title = sanitize_single_line(goal, 120);
    let safe_title = if title.is_empty() {
        "Comparison Synthesis".to_string()
    } else {
        title
    };
    let mut builder = WorkCanvasBuilder::new(safe_title).expect("non-empty fallback title");
    let _ = builder.add_column("Source");
    let _ = builder.add_column("Summary");

    let clean_summary = if looks_like_raw_json(raw_reply) {
        "Model response was incomplete JSON and could not be parsed into a table. Try re-running with a more specific goal or fewer tabs."
            .to_string()
    } else {
        sanitize_single_line(raw_reply, MAX_CELL_CHARS)
    };
    if sources.is_empty() {
        let _ = builder.add_row(
            "Synthesis",
            vec![
                ComparisonCell {
                    value: "Aether Work".to_string(),
                    citations: Vec::new(),
                },
                ComparisonCell {
                    value: if clean_summary.is_empty() {
                        "No comparison output returned.".to_string()
                    } else {
                        clean_summary
                    },
                    citations: Vec::new(),
                },
            ],
        );
    } else {
        for (idx, src) in sources.iter().enumerate() {
            let safe_src_title = sanitize_single_line(&src.title, 120);
            let display_title = if safe_src_title.is_empty() {
                format!("Tab {}", idx + 1)
            } else {
                safe_src_title
            };
            let citations = sanitize_citation_url(&src.url)
                .into_iter()
                .map(|url| SourceCitation {
                    tab_id: src.tab_id.clone(),
                    url,
                    title: display_title.clone(),
                    excerpt: if idx == 0 {
                        truncate_chars(&clean_summary, MAX_QUOTE_CHARS)
                    } else {
                        String::new()
                    },
                })
                .collect();
            let summary_val = if idx == 0 && !clean_summary.is_empty() {
                clean_summary.clone()
            } else {
                format!("Reviewed {display_title}")
            };
            let _ = builder.add_row(
                display_title.clone(),
                vec![
                    ComparisonCell {
                        value: display_title,
                        citations,
                    },
                    ComparisonCell {
                        value: summary_val,
                        citations: Vec::new(),
                    },
                ],
            );
        }
    }
    builder.build().expect("fallback canvas has 2 columns")
}

fn extract_spilled_row_quote(raw_cells: &[Value], start_idx: usize) -> Option<String> {
    let mut i = start_idx;
    while i < raw_cells.len() {
        if let Some(key) = raw_cells[i].as_str() {
            if key.eq_ignore_ascii_case("quote") || key.eq_ignore_ascii_case("excerpt") {
                if let Some(val) = raw_cells.get(i + 1).and_then(|v| v.as_str()) {
                    let clean = sanitize_single_line(val, MAX_QUOTE_CHARS);
                    if !clean.is_empty() {
                        return Some(clean);
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn extract_spilled_source_tab_index(raw_cells: &[Value], start_idx: usize) -> Option<usize> {
    let mut i = start_idx;
    while i < raw_cells.len() {
        if let Some(key) = raw_cells[i].as_str() {
            if key.eq_ignore_ascii_case("sourceTabIndex")
                || key.eq_ignore_ascii_case("source_tab_index")
            {
                if let Some(idx) = raw_cells.get(i + 1).and_then(|v| v.as_u64()) {
                    return Some(idx as usize);
                }
            }
        }
        i += 1;
    }
    None
}

pub(super) fn normalize_link_id(raw: &str) -> Option<String> {
    let trimmed = raw
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim();
    if trimmed.is_empty() {
        return None;
    }
    let digits = trimmed
        .strip_prefix('L')
        .or_else(|| trimmed.strip_prefix('l'))
        .unwrap_or(trimmed);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let num = digits.parse::<usize>().ok()?;
    (num > 0).then(|| format!("L{num}"))
}

fn extract_embedded_link_id(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i + 3 < bytes.len() {
        if bytes[i] == b'[' && matches!(bytes[i + 1], b'L' | b'l') {
            let mut j = i + 2;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 2 && bytes.get(j) == Some(&b']') {
                if let Ok(num) = raw[i + 2..j].parse::<usize>() {
                    if num > 0 {
                        return Some(format!("L{num}"));
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn strip_link_id_markers(raw: &str) -> String {
    if !raw.contains("[L") && !raw.contains("[l") {
        return raw.to_string();
    }
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'[' && matches!(bytes.get(i + 1), Some(b'L' | b'l')) {
            let mut j = i + 2;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 2 && bytes.get(j) == Some(&b']') {
                i = j + 1;
                out.push(' ');
                continue;
            }
        }
        let Some(ch) = raw[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn extract_spilled_link_id(raw_cells: &[Value], start_idx: usize) -> Option<String> {
    let mut i = start_idx;
    while i < raw_cells.len() {
        if let Some(key) = raw_cells[i].as_str() {
            if key.eq_ignore_ascii_case("linkId")
                || key.eq_ignore_ascii_case("link_id")
                || key.eq_ignore_ascii_case("itemLinkId")
            {
                if let Some(val) = raw_cells.get(i + 1) {
                    if let Some(s) = val.as_str() {
                        if let Some(id) = normalize_link_id(s) {
                            return Some(id);
                        }
                    } else if let Some(n) = val.as_u64().filter(|&n| n > 0) {
                        return Some(format!("L{n}"));
                    }
                }
            }
        }
        i += 1;
    }
    None
}

pub(super) fn reindex_link_markers(text: &str, id_map: &HashMap<String, String>) -> String {
    if id_map.is_empty() || (!text.contains("[L") && !text.contains("[l")) {
        return text.to_string();
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'[' && matches!(bytes.get(i + 1), Some(b'L' | b'l')) {
            let mut j = i + 2;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 2 && bytes.get(j) == Some(&b']') {
                if let Ok(num) = text[i + 2..j].parse::<usize>() {
                    let old_id = format!("L{num}");
                    if let Some(new_id) = id_map.get(&old_id) {
                        out.push('[');
                        out.push_str(new_id);
                        out.push(']');
                        i = j + 1;
                        continue;
                    }
                }
            }
        }
        let Some(ch) = text[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn fold_turkish_ascii(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            'ç' | 'Ç' => out.push('c'),
            'ğ' | 'Ğ' => out.push('g'),
            'ı' | 'I' | 'İ' => out.push('i'),
            'ö' | 'Ö' => out.push('o'),
            'ş' | 'Ş' => out.push('s'),
            'ü' | 'Ü' => out.push('u'),
            other => {
                for lc in other.to_lowercase() {
                    out.push(lc);
                }
            }
        }
    }
    out
}

fn tokenize_match_terms(raw: &str) -> HashSet<String> {
    const STOPWORDS: &[&str] = &["ve", "ile", "icin", "bir", "the", "and", "for", "with"];
    fold_turkish_ascii(raw)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|tok| tok.len() >= 2 && !STOPWORDS.contains(tok))
        .map(String::from)
        .collect()
}

fn extract_numeric_tokens(raw: &str) -> HashSet<String> {
    let folded = fold_turkish_ascii(raw);
    folded
        .split(|c: char| !c.is_ascii_digit())
        .filter(|tok| tok.len() >= 2)
        .map(String::from)
        .collect()
}

fn extract_url_slug_text(raw_url: &str) -> String {
    Url::parse(raw_url)
        .map(|u| {
            u.path()
                .chars()
                .map(|c| match c {
                    '-' | '_' | '/' | '.' => ' ',
                    other => other,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn match_link_by_entity_text<'a>(
    entity: &str,
    quote: Option<&str>,
    cell_values: &[String],
    candidates: &[(&'a WorkSourceMeta, &'a WorkExtractedLink)],
) -> Option<(&'a WorkSourceMeta, &'a WorkExtractedLink)> {
    let entity_tokens = tokenize_match_terms(entity);
    if entity_tokens.is_empty() || candidates.is_empty() {
        return None;
    }
    let mut numeric_ctx = String::new();
    if let Some(q) = quote {
        numeric_ctx.push_str(q);
        numeric_ctx.push(' ');
    }
    for v in cell_values {
        numeric_ctx.push_str(v);
        numeric_ctx.push(' ');
    }
    let num_tokens = extract_numeric_tokens(&numeric_ctx);

    let mut best: Option<(
        (usize, usize, usize),
        &'a WorkSourceMeta,
        &'a WorkExtractedLink,
    )> = None;
    for &(src, link) in candidates {
        let combined = format!("{} {}", link.label, extract_url_slug_text(&link.url));
        let folded_combined = fold_turkish_ascii(&combined);
        let cand_tokens = tokenize_match_terms(&combined);
        let label_tokens = tokenize_match_terms(&link.label);
        let overlap = entity_tokens.intersection(&cand_tokens).count();
        if overlap == 0 {
            continue;
        }
        let coverage = overlap as f64 / entity_tokens.len() as f64;
        let is_strong = (overlap >= 2 && coverage >= 0.55)
            || (entity_tokens.len() == 1 && overlap == 1 && label_tokens.len() <= 6);
        if !is_strong {
            continue;
        }
        let num_hits = num_tokens
            .iter()
            .filter(|tok| folded_combined.contains(tok.as_str()))
            .count();
        let score = (
            overlap * 100 + (coverage * 50.0) as usize + num_hits * 15,
            num_hits,
            usize::MAX - label_tokens.len().min(100),
        );
        if best.is_none_or(|(best_score, _, _)| score > best_score) {
            best = Some((score, src, link));
        }
    }
    best.map(|(_, src, link)| (src, link))
}

/// Parses an LLM reply into a sanitized [`WorkCanvas`], recovering complete rows from
/// truncated JSON, binding verified item URLs via `linkId` / allow-listed URL / deterministic
/// Turkish-aware entity fallback, binding row-level `sourceTabIndex` + `quote` citations cleanly,
/// and falling back to a readable `["Source", "Summary"]` matrix (never exposing raw JSON syntax)
/// when unrecoverable.
pub(super) fn build_work_canvas_from_llm_reply(
    goal: &str,
    raw_reply: &str,
    sources: &[WorkSourceMeta],
) -> WorkCanvas {
    let Some(parsed) = parse_or_recover_work_json(raw_reply) else {
        return build_fallback_work_canvas(goal, raw_reply, sources);
    };
    let Some(obj) = parsed.as_object() else {
        return build_fallback_work_canvas(goal, raw_reply, sources);
    };

    let mut link_lookup: HashMap<String, (&WorkSourceMeta, &WorkExtractedLink)> = HashMap::new();
    let mut allowed_urls: HashSet<String> = HashSet::new();
    let mut all_link_candidates: Vec<(&WorkSourceMeta, &WorkExtractedLink)> = Vec::new();
    for src in sources {
        if let Some(u) = sanitize_citation_url(&src.url) {
            allowed_urls.insert(u);
        }
        for link in &src.links {
            if let Some(norm_id) = normalize_link_id(&link.id) {
                link_lookup.insert(norm_id, (src, link));
            }
            if let Some(u) = sanitize_citation_url(&link.url) {
                allowed_urls.insert(u);
            }
            all_link_candidates.push((src, link));
        }
    }

    let raw_title = obj.get("title").and_then(|v| v.as_str()).unwrap_or(goal);
    let title = strip_link_id_markers(&sanitize_single_line(raw_title, 120));
    let Ok(mut builder) = WorkCanvasBuilder::new(if title.is_empty() {
        "Comparison Synthesis".to_string()
    } else {
        title
    }) else {
        return build_fallback_work_canvas(goal, raw_reply, sources);
    };

    let mut col_names = Vec::new();
    if let Some(cols) = obj.get("columns").and_then(|v| v.as_array()) {
        for raw_col in cols.iter().take(MAX_CANVAS_COLUMNS) {
            let Some(col_str) = raw_col.as_str() else {
                continue;
            };
            let clean_col = sanitize_single_line(col_str, 80);
            if !clean_col.is_empty() && builder.add_column(clean_col.clone()).is_ok() {
                col_names.push(clean_col);
            }
        }
    }
    let col_count = col_names.len();
    if col_count == 0 {
        return build_fallback_work_canvas(goal, raw_reply, sources);
    }

    let mut added_rows = 0usize;
    if let Some(rows) = obj.get("rows").and_then(|v| v.as_array()) {
        for raw_row in rows.iter().take(MAX_CANVAS_ROWS) {
            let Some(row_obj) = raw_row.as_object() else {
                continue;
            };
            let raw_entity = row_obj
                .get("entity")
                .or_else(|| row_obj.get("criterion"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let embedded_from_entity = extract_embedded_link_id(raw_entity);
            let entity = strip_link_id_markers(&sanitize_single_line(raw_entity, 120));
            let row_label = if entity.is_empty() {
                format!("Item {}", added_rows + 1)
            } else {
                entity
            };

            let mut row_source_idx = row_obj
                .get("sourceTabIndex")
                .or_else(|| row_obj.get("source_tab_index"))
                .and_then(|v| v.as_u64())
                .map(|n| n as usize);
            let raw_quote_str = row_obj
                .get("quote")
                .or_else(|| row_obj.get("excerpt"))
                .and_then(|v| v.as_str());
            let embedded_from_quote = raw_quote_str.and_then(extract_embedded_link_id);
            let mut row_quote = raw_quote_str
                .map(|s| strip_link_id_markers(&sanitize_single_line(s, MAX_QUOTE_CHARS)))
                .filter(|s| !s.is_empty());

            let mut row_link_id = row_obj
                .get("linkId")
                .or_else(|| row_obj.get("link_id"))
                .or_else(|| row_obj.get("itemLinkId"))
                .and_then(|v| {
                    v.as_str()
                        .and_then(normalize_link_id)
                        .or_else(|| v.as_u64().filter(|&n| n > 0).map(|n| format!("L{n}")))
                });
            let direct_row_url = row_obj
                .get("url")
                .or_else(|| row_obj.get("itemUrl"))
                .or_else(|| row_obj.get("href"))
                .and_then(|v| v.as_str())
                .and_then(sanitize_citation_url);

            let mut embedded_from_first_cell = None;
            let mut cells = Vec::with_capacity(col_count);
            if let Some(raw_cells) = row_obj.get("cells").and_then(|v| v.as_array()) {
                if let Some(first_raw) = raw_cells.first() {
                    embedded_from_first_cell = first_raw
                        .as_str()
                        .or_else(|| first_raw.get("value").and_then(|v| v.as_str()))
                        .and_then(extract_embedded_link_id);
                }
                for raw_cell in raw_cells.iter().take(col_count) {
                    cells.push(parse_cell_value(raw_cell, sources));
                }
                if raw_cells.len() > col_count {
                    if row_source_idx.is_none() {
                        row_source_idx = extract_spilled_source_tab_index(raw_cells, col_count);
                    }
                    if row_quote.is_none() {
                        row_quote = extract_spilled_row_quote(raw_cells, col_count)
                            .map(|q| strip_link_id_markers(&q))
                            .filter(|q| !q.is_empty());
                    }
                    if row_link_id.is_none() {
                        row_link_id = extract_spilled_link_id(raw_cells, col_count);
                    }
                }
            } else if let Some(cell_map) = row_obj.get("cells").and_then(|v| v.as_object()) {
                for (col_idx, col_name) in col_names.iter().enumerate() {
                    let matched = cell_map.get(col_name).or_else(|| {
                        let target_lower = col_name.to_lowercase();
                        cell_map
                            .iter()
                            .find(|(k, _)| k.to_lowercase() == target_lower)
                            .map(|(_, v)| v)
                    });
                    if let Some(val) = matched {
                        if col_idx == 0 {
                            embedded_from_first_cell = val
                                .as_str()
                                .or_else(|| val.get("value").and_then(|v| v.as_str()))
                                .and_then(extract_embedded_link_id);
                        }
                        cells.push(parse_cell_value(val, sources));
                    } else {
                        cells.push(ComparisonCell {
                            value: String::new(),
                            citations: Vec::new(),
                        });
                    }
                }
            }
            while cells.len() < col_count {
                cells.push(ComparisonCell {
                    value: String::new(),
                    citations: Vec::new(),
                });
            }

            let effective_link_id = row_link_id
                .or(embedded_from_entity)
                .or(embedded_from_quote)
                .or(embedded_from_first_cell);

            let mut resolved_source: Option<&WorkSourceMeta> =
                row_source_idx.and_then(|idx| sources.get(idx));
            let mut resolved_row_url: Option<String> = None;

            if let Some(ref lid) = effective_link_id {
                if let Some(&(src, link)) = link_lookup.get(lid) {
                    if let Some(safe_url) = sanitize_citation_url(&link.url) {
                        resolved_row_url = Some(safe_url);
                        if resolved_source.is_none() {
                            resolved_source = Some(src);
                        }
                    }
                }
            }
            if resolved_row_url.is_none() {
                if let Some(ref direct) = direct_row_url {
                    if allowed_urls.contains(direct) {
                        resolved_row_url = Some(direct.clone());
                    }
                }
            }
            if resolved_row_url.is_none() {
                resolved_row_url = cells.iter().flat_map(|c| c.citations.iter()).find_map(|c| {
                    let safe = sanitize_citation_url(&c.url)?;
                    allowed_urls.contains(&safe).then_some(safe)
                });
            }
            if resolved_row_url.is_none() && !all_link_candidates.is_empty() {
                let cell_values: Vec<String> = cells.iter().map(|c| c.value.clone()).collect();
                let scoped_candidates: Vec<(&WorkSourceMeta, &WorkExtractedLink)> =
                    if let Some(src) = resolved_source {
                        src.links.iter().map(|l| (src, l)).collect()
                    } else {
                        all_link_candidates.clone()
                    };
                if let Some((matched_src, matched_link)) = match_link_by_entity_text(
                    &row_label,
                    row_quote.as_deref(),
                    &cell_values,
                    &scoped_candidates,
                ) {
                    if let Some(safe_url) = sanitize_citation_url(&matched_link.url) {
                        resolved_row_url = Some(safe_url);
                        if resolved_source.is_none() {
                            resolved_source = Some(matched_src);
                        }
                    }
                }
            }
            if resolved_source.is_none() && sources.len() == 1 {
                resolved_source = Some(&sources[0]);
            }
            if resolved_row_url.is_none() {
                if let Some(src) = resolved_source {
                    resolved_row_url = sanitize_citation_url(&src.url);
                }
            }

            let has_cell_citation = cells.iter().any(|c| !c.citations.is_empty());
            if !has_cell_citation {
                if let (Some(src), Some(ref url)) = (resolved_source, &resolved_row_url) {
                    let tab_url_norm = sanitize_citation_url(&src.url);
                    let cite_title = if tab_url_norm.as_deref() != Some(url.as_str()) {
                        row_label.clone()
                    } else {
                        let t = sanitize_single_line(&src.title, 120);
                        if t.is_empty() {
                            "Source".to_string()
                        } else {
                            t
                        }
                    };
                    cells[0].citations.push(SourceCitation {
                        tab_id: src.tab_id.clone(),
                        url: url.clone(),
                        title: cite_title,
                        excerpt: row_quote.unwrap_or_default(),
                    });
                }
            }

            if builder
                .add_row_with_url(row_label, resolved_row_url, cells)
                .is_ok()
            {
                added_rows += 1;
            }
        }
    }
    if added_rows == 0 {
        return build_fallback_work_canvas(goal, raw_reply, sources);
    }
    builder
        .build()
        .unwrap_or_else(|_| build_fallback_work_canvas(goal, raw_reply, sources))
}
