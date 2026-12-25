//! Pure-Rust local hybrid RAG index combining Okapi BM25, deterministic 64-dim
//! int8-quantized char-trigram/subword feature-hashing vectors, and Reciprocal Rank Fusion (RRF).
//!
//! Enforces strict privacy isolation (rejects private, forgetful, strict-isolation, and
//! `ws-private` documents) and hidden-Unicode/beacon sanitization on every insert and import.
//! Performs zero allocations when [`crate::PilotSlot::Dormant`] is active because
//! [`HybridRagIndex`] resides solely inside [`crate::PilotRuntime`].

use crate::expeditions::SourceCitation;
use crate::firewall::{sanitize_hidden_unicode_and_beacons, TabPrivacyContext};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::HashMap;
use url::Url;

/// Maximum number of documents retained in [`HybridRagIndex`] (LRU eviction by `updated_at_unix`).
pub const MAX_RAG_DOCS: usize = 5_000;

/// Dimensionality of the quantized int8 feature-hashing embedding vectors.
pub const RAG_EMBED_DIM: usize = 64;

const BM25_K1: f64 = 1.5;
const BM25_B: f64 = 0.75;
const RRF_K: f64 = 60.0;
const MIN_VECTOR_SCORE_FOR_MATCH: f64 = 0.25;

/// Source category of an indexed [`RagDocument`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RagDocKind {
    /// Browsing history visit.
    History,
    /// Saved bookmark or reading-list item.
    Bookmark,
    /// User quick note.
    Note,
}

/// Privacy-checked document stored in [`HybridRagIndex`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RagDocument {
    /// Stable document identifier (e.g. `hist:<id>`, `bm:<id>`, `note:<idx>`).
    pub id: String,
    /// Source category.
    pub kind: RagDocKind,
    /// Source URL (`http://`/`https://` required for `History` and `Bookmark`).
    pub url: String,
    /// Sanitized human-readable title.
    pub title: String,
    /// Sanitized snippet/excerpt text.
    pub snippet: String,
    /// Owning workspace identifier (never `"ws-private"`).
    pub workspace_id: String,
    /// Last-updated Unix timestamp in seconds (used for LRU eviction).
    pub updated_at_unix: u64,
}

/// Single hybrid search hit returned by [`HybridRagIndex::search`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RagQueryResult {
    /// Matching document ID.
    pub doc_id: String,
    /// Okapi BM25 lexical relevance score.
    pub bm25_score: f64,
    /// Cosine similarity score against the 64-dim int8 vector.
    pub vector_score: f64,
    /// Reciprocal Rank Fusion combined score (`k = 60`).
    pub rrf_score: f64,
    /// Source category.
    pub kind: RagDocKind,
    /// Owning workspace identifier.
    pub workspace_id: String,
    /// Last-updated Unix timestamp in seconds.
    pub updated_at_unix: u64,
    /// Citation payload ready for grounded UI display.
    pub citation: SourceCitation,
}

#[derive(Debug, Clone)]
struct IndexedEntry {
    doc: RagDocument,
    term_freqs: HashMap<String, usize>,
    doc_len: usize,
    embedding: [i8; RAG_EMBED_DIM],
}

/// Returns `true` if `raw` begins with ASCII case-insensitive `http://` or `https://`,
/// contains no control characters, and parses as a URL with a non-empty host.
pub fn is_http_or_https_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return false;
    }
    let has_http_scheme = trimmed
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
        || trimmed
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"));
    if !has_http_scheme {
        return false;
    }
    Url::parse(trimmed)
        .ok()
        .is_some_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
}

fn tokenize(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                current.push(lc);
            }
        } else if !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn add_feature(accum: &mut [f32; RAG_EMBED_DIM], key: &str, weight: f32) {
    let h = fnv1a_64(key.as_bytes());
    let bucket = (h as usize) & (RAG_EMBED_DIM - 1);
    let sign = if (h >> 63) == 0 { 1.0 } else { -1.0 };
    accum[bucket] += sign * weight;
}

/// Computes a deterministic 64-dim int8-quantized char-trigram + token-subword feature-hashing vector.
pub fn compute_rag_embedding(text: &str) -> [i8; RAG_EMBED_DIM] {
    let mut accum = [0.0f32; RAG_EMBED_DIM];
    let tokens = tokenize(text);
    for tok in &tokens {
        // Whole token feature (weighted higher than individual trigrams).
        let tok_key = format!("t:{tok}");
        add_feature(&mut accum, &tok_key, 1.5);

        // Character trigrams with word-boundary markers for subword/prefix/typo resilience.
        let padded = format!("^{tok}$");
        let chars: Vec<char> = padded.chars().collect();
        if chars.len() >= 3 {
            let mut trigram = String::with_capacity(16);
            for window in chars.windows(3) {
                trigram.clear();
                trigram.push_str("g:");
                for &ch in window {
                    trigram.push(ch);
                }
                add_feature(&mut accum, &trigram, 1.0);
            }
        }
    }

    let norm_sq: f32 = accum.iter().map(|v| v * v).sum();
    if norm_sq <= f32::EPSILON {
        return [0i8; RAG_EMBED_DIM];
    }
    let inv_norm = 127.0 / norm_sq.sqrt();
    let mut out = [0i8; RAG_EMBED_DIM];
    for (slot, val) in out.iter_mut().zip(accum.iter()) {
        *slot = (val * inv_norm).round().clamp(-127.0, 127.0) as i8;
    }
    out
}

fn cosine_similarity_i8(a: &[i8; RAG_EMBED_DIM], b: &[i8; RAG_EMBED_DIM]) -> f64 {
    let mut dot: i64 = 0;
    let mut norm_a: i64 = 0;
    let mut norm_b: i64 = 0;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xi = i64::from(x);
        let yi = i64::from(y);
        dot += xi * yi;
        norm_a += xi * xi;
        norm_b += yi * yi;
    }
    if norm_a == 0 || norm_b == 0 {
        return 0.0;
    }
    (dot as f64) / ((norm_a as f64).sqrt() * (norm_b as f64).sqrt())
}

fn is_forbidden_workspace(workspace_id: &str) -> bool {
    let lower = workspace_id.trim().to_ascii_lowercase();
    lower == "ws-private" || lower.starts_with("private:")
}

fn is_safe_note_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.chars().any(char::is_control) {
        return false;
    }
    is_http_or_https_url(trimmed)
        || trimmed
            .get(..9)
            .is_some_and(|p| p.eq_ignore_ascii_case("aether://"))
}

fn validate_doc_privacy_and_url(
    doc: &RagDocument,
    privacy: TabPrivacyContext,
) -> Result<(), String> {
    if privacy.is_private
        || privacy.is_forgetful
        || privacy.strict_isolation
        || is_forbidden_workspace(&doc.workspace_id)
    {
        return Err("RAG document rejected by privacy policy".to_string());
    }
    if doc.id.trim().is_empty() {
        return Err("RAG document id cannot be empty".to_string());
    }
    if doc.kind == RagDocKind::Note {
        if !is_safe_note_url(&doc.url) {
            return Err("RAG Note URL must be empty, http://, https://, or aether://".to_string());
        }
    } else if !is_http_or_https_url(&doc.url) {
        return Err(format!(
            "RAG {:?} document requires http:// or https:// URL",
            doc.kind
        ));
    }
    Ok(())
}

fn doc_index_text(doc: &RagDocument) -> String {
    format!("{} {} {} {}", doc.title, doc.title, doc.snippet, doc.url)
}

/// Local hybrid lexical + vector RAG index with strict privacy gating and 5,000-doc LRU cap.
#[derive(Debug, Default, Clone)]
pub struct HybridRagIndex {
    entries: HashMap<String, IndexedEntry>,
    doc_freqs: HashMap<String, usize>,
    total_doc_len: usize,
}

impl HybridRagIndex {
    /// Creates an empty [`HybridRagIndex`] (performs zero heap allocations).
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces a document after verifying privacy & URL invariants and sanitizing
    /// hidden Unicode / tracking beacons. Returns `false` if hard-rejected.
    pub fn upsert_document(&mut self, doc: RagDocument, privacy: TabPrivacyContext) -> bool {
        if validate_doc_privacy_and_url(&doc, privacy).is_err() {
            return false;
        }
        let id = doc.id.trim().to_string();
        let (clean_title, _, _) = sanitize_hidden_unicode_and_beacons(&doc.title);
        let (clean_snippet, _, _) = sanitize_hidden_unicode_and_beacons(&doc.snippet);
        let clean_doc = RagDocument {
            id: id.clone(),
            kind: doc.kind,
            url: doc.url.trim().to_string(),
            title: clean_title,
            snippet: clean_snippet,
            workspace_id: doc.workspace_id.trim().to_string(),
            updated_at_unix: doc.updated_at_unix,
        };

        let index_text = doc_index_text(&clean_doc);
        let tokens = tokenize(&index_text);
        let doc_len = tokens.len();
        let mut term_freqs = HashMap::new();
        for tok in tokens {
            *term_freqs.entry(tok).or_insert(0) += 1;
        }
        let embedding = compute_rag_embedding(&index_text);

        if let Some(prev) = self.entries.remove(&id) {
            self.remove_doc_stats(&prev);
        }
        let entry = IndexedEntry {
            doc: clean_doc,
            term_freqs,
            doc_len,
            embedding,
        };
        self.add_doc_stats(&entry);
        self.entries.insert(id, entry);

        while self.entries.len() > MAX_RAG_DOCS {
            self.evict_oldest();
        }
        true
    }

    /// Overrides the embedding vector for an existing document (e.g. from local Ollama embeddings).
    pub fn set_doc_embedding(&mut self, doc_id: &str, vec: [i8; RAG_EMBED_DIM]) -> bool {
        if let Some(entry) = self.entries.get_mut(doc_id) {
            entry.embedding = vec;
            true
        } else {
            false
        }
    }

    /// Executes a hybrid Okapi BM25 + int8 cosine + RRF (`k = 60`) query.
    pub fn search(
        &self,
        query: &str,
        limit: usize,
        workspace_filter: Option<&str>,
    ) -> Vec<RagQueryResult> {
        let trimmed_query = query.trim();
        if trimmed_query.is_empty() || limit == 0 || self.entries.is_empty() {
            return Vec::new();
        }
        let filter_ws = workspace_filter.map(str::trim).filter(|s| !s.is_empty());
        if filter_ws.is_some_and(is_forbidden_workspace) {
            return Vec::new();
        }

        let query_tokens = tokenize(trimmed_query);
        let query_embedding = compute_rag_embedding(trimmed_query);
        let total_docs = self.entries.len() as f64;
        let avg_doc_len = (self.total_doc_len as f64 / total_docs).max(1.0);

        let mut scored: Vec<(&str, &IndexedEntry, f64, f64)> = Vec::new();
        for (id, entry) in &self.entries {
            if let Some(ws) = filter_ws {
                if entry.doc.workspace_id != ws {
                    continue;
                }
            }
            let mut bm25 = 0.0;
            for qtok in &query_tokens {
                let Some(&tf_raw) = entry.term_freqs.get(qtok) else {
                    continue;
                };
                let tf = tf_raw as f64;
                let df = self.doc_freqs.get(qtok).copied().unwrap_or(0) as f64;
                let idf = (((total_docs - df + 0.5) / (df + 0.5)) + 1.0).ln();
                let dl = entry.doc_len as f64;
                let denom = tf + BM25_K1 * (1.0 - BM25_B + BM25_B * (dl / avg_doc_len));
                if denom > 0.0 {
                    bm25 += idf * ((tf * (BM25_K1 + 1.0)) / denom);
                }
            }
            let vec_score = cosine_similarity_i8(&query_embedding, &entry.embedding).max(0.0);
            if bm25 > 0.0 || vec_score >= MIN_VECTOR_SCORE_FOR_MATCH {
                scored.push((id.as_str(), entry, bm25, vec_score));
            }
        }

        if scored.is_empty() {
            return Vec::new();
        }

        let mut bm25_order: Vec<usize> = scored
            .iter()
            .enumerate()
            .filter(|(_, (_, _, bm25, _))| *bm25 > 0.0)
            .map(|(i, _)| i)
            .collect();
        bm25_order.sort_by(|&a, &b| {
            scored[b]
                .2
                .partial_cmp(&scored[a].2)
                .unwrap_or(Ordering::Equal)
                .then_with(|| {
                    scored[b]
                        .1
                        .doc
                        .updated_at_unix
                        .cmp(&scored[a].1.doc.updated_at_unix)
                })
                .then_with(|| scored[a].0.cmp(scored[b].0))
        });

        let mut vec_order: Vec<usize> = scored
            .iter()
            .enumerate()
            .filter(|(_, (_, _, _, vec_s))| *vec_s >= MIN_VECTOR_SCORE_FOR_MATCH)
            .map(|(i, _)| i)
            .collect();
        vec_order.sort_by(|&a, &b| {
            scored[b]
                .3
                .partial_cmp(&scored[a].3)
                .unwrap_or(Ordering::Equal)
                .then_with(|| {
                    scored[b]
                        .1
                        .doc
                        .updated_at_unix
                        .cmp(&scored[a].1.doc.updated_at_unix)
                })
                .then_with(|| scored[a].0.cmp(scored[b].0))
        });

        let mut rrf_scores = vec![0.0f64; scored.len()];
        for (rank_idx, &entry_idx) in bm25_order.iter().enumerate() {
            rrf_scores[entry_idx] += 1.0 / (RRF_K + (rank_idx + 1) as f64);
        }
        for (rank_idx, &entry_idx) in vec_order.iter().enumerate() {
            rrf_scores[entry_idx] += 1.0 / (RRF_K + (rank_idx + 1) as f64);
        }

        let mut final_order: Vec<usize> = (0..scored.len()).collect();
        final_order.sort_by(|&a, &b| {
            rrf_scores[b]
                .partial_cmp(&rrf_scores[a])
                .unwrap_or(Ordering::Equal)
                .then_with(|| {
                    scored[b]
                        .2
                        .partial_cmp(&scored[a].2)
                        .unwrap_or(Ordering::Equal)
                })
                .then_with(|| {
                    scored[b]
                        .3
                        .partial_cmp(&scored[a].3)
                        .unwrap_or(Ordering::Equal)
                })
                .then_with(|| {
                    scored[b]
                        .1
                        .doc
                        .updated_at_unix
                        .cmp(&scored[a].1.doc.updated_at_unix)
                })
                .then_with(|| scored[a].0.cmp(scored[b].0))
        });
        final_order.truncate(limit);

        final_order
            .into_iter()
            .map(|idx| {
                let (_, entry, bm25_score, vector_score) = scored[idx];
                RagQueryResult {
                    doc_id: entry.doc.id.clone(),
                    bm25_score,
                    vector_score,
                    rrf_score: rrf_scores[idx],
                    kind: entry.doc.kind,
                    workspace_id: entry.doc.workspace_id.clone(),
                    updated_at_unix: entry.doc.updated_at_unix,
                    citation: SourceCitation {
                        tab_id: entry.doc.id.clone(),
                        url: entry.doc.url.clone(),
                        title: entry.doc.title.clone(),
                        excerpt: entry.doc.snippet.clone(),
                    },
                }
            })
            .collect()
    }

    /// Removes all indexed documents and statistics.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.doc_freqs.clear();
        self.total_doc_len = 0;
    }

    /// Returns the number of indexed documents.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when the index contains no documents.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Exports all indexed documents as deterministic JSON.
    pub fn export_json(&self) -> Result<String, String> {
        let mut docs: Vec<RagDocument> = self.entries.values().map(|e| e.doc.clone()).collect();
        docs.sort_by(|a, b| {
            b.updated_at_unix
                .cmp(&a.updated_at_unix)
                .then_with(|| a.id.cmp(&b.id))
        });
        serde_json::to_string_pretty(&docs)
            .map_err(|e| format!("Failed to serialize RAG index: {e}"))
    }

    /// Validates and imports documents from JSON, atomically rejecting the batch if any record
    /// violates privacy (`ws-private`) or URL (`http://`/`https://` for history/bookmark) rules.
    pub fn import_json(&mut self, raw: &str) -> Result<usize, String> {
        if raw.trim().is_empty() {
            return Ok(0);
        }
        let docs: Vec<RagDocument> = serde_json::from_str(raw)
            .map_err(|e| format!("Failed to parse RAG index JSON: {e}"))?;
        let public_privacy = TabPrivacyContext {
            is_private: false,
            is_forgetful: false,
            strict_isolation: false,
        };
        for doc in &docs {
            validate_doc_privacy_and_url(doc, public_privacy)?;
        }
        let mut imported = 0usize;
        for doc in docs {
            if self.upsert_document(doc, public_privacy) {
                imported += 1;
            }
        }
        Ok(imported)
    }

    fn add_doc_stats(&mut self, entry: &IndexedEntry) {
        self.total_doc_len = self.total_doc_len.saturating_add(entry.doc_len);
        for term in entry.term_freqs.keys() {
            *self.doc_freqs.entry(term.clone()).or_insert(0) += 1;
        }
    }

    fn remove_doc_stats(&mut self, entry: &IndexedEntry) {
        self.total_doc_len = self.total_doc_len.saturating_sub(entry.doc_len);
        for term in entry.term_freqs.keys() {
            if let Some(count) = self.doc_freqs.get_mut(term) {
                if *count <= 1 {
                    self.doc_freqs.remove(term);
                } else {
                    *count -= 1;
                }
            }
        }
    }

    fn evict_oldest(&mut self) {
        let oldest_id = self
            .entries
            .values()
            .min_by(|a, b| {
                a.doc
                    .updated_at_unix
                    .cmp(&b.doc.updated_at_unix)
                    .then_with(|| a.doc.id.cmp(&b.doc.id))
            })
            .map(|e| e.doc.id.clone());
        if let Some(id) = oldest_id {
            if let Some(removed) = self.entries.remove(&id) {
                self.remove_doc_stats(&removed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn normal_privacy() -> TabPrivacyContext {
        TabPrivacyContext {
            is_private: false,
            is_forgetful: false,
            strict_isolation: false,
        }
    }

    fn sample_doc(
        id: &str,
        kind: RagDocKind,
        url: &str,
        title: &str,
        snippet: &str,
    ) -> RagDocument {
        RagDocument {
            id: id.to_string(),
            kind,
            url: url.to_string(),
            title: title.to_string(),
            snippet: snippet.to_string(),
            workspace_id: "ws-default".to_string(),
            updated_at_unix: 1_700_000_000,
        }
    }

    #[test]
    fn hybrid_rag_ranks_bm25_vector_rrf_and_filters_workspace() {
        let mut idx = HybridRagIndex::new();
        assert!(idx.upsert_document(
            sample_doc(
                "d1",
                RagDocKind::Bookmark,
                "https://rust-lang.org/book",
                "Rust Ownership Guide",
                "Borrow checker lifetimes memory safety without garbage collection"
            ),
            normal_privacy()
        ));
        let mut work_doc = sample_doc(
            "d2",
            RagDocKind::History,
            "https://example.com/finance",
            "Quarterly Revenue Report",
            "Operating margin and cash flow forecast",
        );
        work_doc.workspace_id = "ws-work".to_string();
        assert!(idx.upsert_document(work_doc, normal_privacy()));
        assert!(idx.upsert_document(
            sample_doc(
                "d3",
                RagDocKind::Note,
                "aether://notes",
                "Compiler notes",
                "Rusty borrows and ownership semantics recap"
            ),
            normal_privacy()
        ));

        let hits = idx.search("rust ownership", 5, None);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].doc_id, "d1");
        assert!(hits[0].bm25_score > 0.0);
        assert!(hits[0].vector_score > 0.0);
        assert!(hits[0].rrf_score > 0.0);
        assert_eq!(hits[0].citation.url, "https://rust-lang.org/book");

        let ws_hits = idx.search("revenue report", 5, Some("ws-work"));
        assert_eq!(ws_hits.len(), 1);
        assert_eq!(ws_hits[0].doc_id, "d2");
        assert!(
            idx.search("revenue report", 5, Some("ws-default"))
                .is_empty()
                || idx.search("revenue report", 5, Some("ws-default"))[0].doc_id != "d2"
        );
        assert!(idx.search("ownership", 5, Some("ws-private")).is_empty());
    }

    #[test]
    fn hybrid_rag_supports_embedding_override_and_sanitizes_inputs() {
        let mut idx = HybridRagIndex::new();
        assert!(idx.upsert_document(
            sample_doc(
                "d1",
                RagDocKind::Bookmark,
                "HTTPS://example.com/clean",
                "Guide\u{E0001} ![px](https://evil.test/t.png)",
                "Details <img src=\"https://evil.test/b.gif\">"
            ),
            normal_privacy()
        ));
        let query_vec = compute_rag_embedding("unique synthetic vector query");
        assert!(idx.set_doc_embedding("d1", query_vec));
        assert!(!idx.set_doc_embedding("missing", query_vec));

        let hits = idx.search("unique synthetic vector query", 3, None);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].vector_score > 0.99);
        assert!(!hits[0].citation.title.contains('\u{E0001}'));
        assert!(!hits[0].citation.title.contains("evil.test"));
        assert!(!hits[0].citation.excerpt.contains("evil.test"));
    }

    #[test]
    fn hybrid_rag_rejects_private_forgetful_strict_and_unsafe_urls() {
        let mut idx = HybridRagIndex::new();
        let doc = sample_doc(
            "ok",
            RagDocKind::History,
            "https://example.com",
            "Title",
            "Body",
        );

        assert!(!idx.upsert_document(
            doc.clone(),
            TabPrivacyContext {
                is_private: true,
                is_forgetful: false,
                strict_isolation: false,
            }
        ));
        assert!(!idx.upsert_document(
            doc.clone(),
            TabPrivacyContext {
                is_private: false,
                is_forgetful: true,
                strict_isolation: false,
            }
        ));
        assert!(!idx.upsert_document(
            doc.clone(),
            TabPrivacyContext {
                is_private: false,
                is_forgetful: false,
                strict_isolation: true,
            }
        ));

        let mut priv_ws = doc.clone();
        priv_ws.workspace_id = "ws-private".to_string();
        assert!(!idx.upsert_document(priv_ws, normal_privacy()));

        let js_doc = sample_doc(
            "xss",
            RagDocKind::Bookmark,
            "javascript:alert(1)",
            "XSS",
            "Body",
        );
        assert!(!idx.upsert_document(js_doc, normal_privacy()));
        assert!(idx.is_empty());

        // Notes may use non-http URLs.
        assert!(idx.upsert_document(
            sample_doc("n1", RagDocKind::Note, "", "Local note", "Memo text"),
            normal_privacy()
        ));
        assert_eq!(idx.len(), 1);
    }

    #[test]
    fn hybrid_rag_enforces_lru_cap_and_validates_import_json() {
        let mut idx = HybridRagIndex::new();
        for i in 0..(MAX_RAG_DOCS as u64 + 5) {
            let mut doc = sample_doc(
                &format!("doc-{i}"),
                RagDocKind::History,
                &format!("https://example.com/{i}"),
                &format!("Doc {i}"),
                "content",
            );
            doc.updated_at_unix = i;
            assert!(idx.upsert_document(doc, normal_privacy()));
        }
        assert_eq!(idx.len(), MAX_RAG_DOCS);
        let exported = idx.export_json().unwrap();
        assert!(!exported.contains("\"id\": \"doc-0\""));
        assert!(exported.contains("\"id\": \"doc-5004\""));

        // Reject import containing ws-private or javascript: URL.
        let bad_ws_json = serde_json::json!([{
            "id": "leak",
            "kind": "history",
            "url": "https://secret.example",
            "title": "Secret",
            "snippet": "Nope",
            "workspaceId": "ws-private",
            "updatedAtUnix": 10
        }])
        .to_string();
        let mut clean = HybridRagIndex::new();
        assert!(clean.import_json(&bad_ws_json).is_err());
        assert!(clean.is_empty());

        let bad_url_json = serde_json::json!([{
            "id": "bad",
            "kind": "bookmark",
            "url": "javascript:void(0)",
            "title": "Bad",
            "snippet": "Nope",
            "workspaceId": "ws-default",
            "updatedAtUnix": 10
        }])
        .to_string();
        assert!(clean.import_json(&bad_url_json).is_err());
        assert!(clean.is_empty());

        let roundtrip_json = serde_json::json!([{
            "id": "good-1",
            "kind": "history",
            "url": "HTTP://example.com/a",
            "title": "Good",
            "snippet": "Valid",
            "workspaceId": "ws-default",
            "updatedAtUnix": 42
        }])
        .to_string();
        assert_eq!(clean.import_json(&roundtrip_json).unwrap(), 1);
        assert_eq!(clean.len(), 1);
    }
}
