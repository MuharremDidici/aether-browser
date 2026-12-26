//! Privacy-gated local Hybrid RAG index manager persisting `<data_dir>/pilot_rag_index.json`.

use super::forgetful::is_url_forgetful;
use super::BrowserEngine;
use aether_core::models::now_millis;
use aether_core::storage::{harden_sensitive_file, write_bytes_atomic};
use aether_pilot::{HybridRagIndex, RagDocKind, RagDocument, RagQueryResult, TabPrivacyContext};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const RAG_INDEX_FILE_NAME: &str = "pilot_rag_index.json";
const MAX_RAG_INDEX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const DEFAULT_SEARCH_LIMIT: usize = 10;
const MAX_SEARCH_LIMIT: usize = 50;
const MAX_NOTE_CHUNKS: usize = 64;
const MAX_NOTE_TITLE_CHARS: usize = 100;
const MAX_NOTE_SNIPPET_CHARS: usize = 1_000;

fn pilot_rag_index_path(data_dir: &Path) -> PathBuf {
    data_dir.join(RAG_INDEX_FILE_NAME)
}

fn truncate_chars(raw: &str, max_chars: usize) -> String {
    if raw.chars().count() <= max_chars {
        raw.to_string()
    } else {
        raw.chars().take(max_chars).collect()
    }
}

fn rag_result_to_ipc_json(r: &RagQueryResult) -> Value {
    json!({
        "docId": r.doc_id,
        "bm25Score": r.bm25_score,
        "vectorScore": r.vector_score,
        "rrfScore": r.rrf_score,
        "kind": r.kind,
        "workspaceId": r.workspace_id,
        "updatedAtUnix": r.updated_at_unix,
        "citation": {
            "tabId": r.citation.tab_id,
            "url": r.citation.url,
            "title": r.citation.title,
            "quote": r.citation.excerpt,
        },
    })
}

fn load_rag_index_from_disk(
    data_dir: &Path,
    index: &mut HybridRagIndex,
    private_ws: &HashSet<String>,
    strict_ws: &HashSet<String>,
    forgetful_domains: &[String],
) -> Result<usize, String> {
    let path = pilot_rag_index_path(data_dir);
    let Some(raw) =
        super::ipc_v4::read_bounded_regular_file(&path, MAX_RAG_INDEX_FILE_BYTES, "RAG index")?
    else {
        return Ok(0);
    };
    if raw.trim().is_empty() {
        return Ok(0);
    }
    let docs: Vec<RagDocument> =
        serde_json::from_str(&raw).map_err(|e| format!("Failed to parse RAG index JSON: {e}"))?;
    let filtered: Vec<RagDocument> = docs
        .into_iter()
        .filter(|doc| {
            let ws = doc.workspace_id.trim();
            if ws.eq_ignore_ascii_case("ws-private")
                || private_ws.contains(ws)
                || strict_ws.contains(ws)
            {
                return false;
            }
            if doc.kind != RagDocKind::Note && is_url_forgetful(&doc.url, forgetful_domains) {
                return false;
            }
            true
        })
        .collect();
    if filtered.is_empty() {
        return Ok(0);
    }
    let filtered_json = serde_json::to_string(&filtered)
        .map_err(|e| format!("Failed to re-serialize filtered RAG index: {e}"))?;
    index.import_json(&filtered_json)
}

fn save_rag_index_to_disk(data_dir: &Path, index: &HybridRagIndex) -> Result<(), String> {
    let path = pilot_rag_index_path(data_dir);
    let payload = index.export_json()?;
    write_bytes_atomic(&path, payload.as_bytes())
        .map_err(|e| format!("Failed to save RAG index: {e}"))?;
    harden_sensitive_file(&path).map_err(|err| {
        let _ = std::fs::remove_file(&path);
        format!(
            "Refusing to persist RAG index without hardened ACL on {}: {err}",
            path.display()
        )
    })?;
    Ok(())
}

impl BrowserEngine {
    fn collect_excluded_rag_workspaces(&self) -> (HashSet<String>, HashSet<String>) {
        let mut private_ws = HashSet::new();
        let mut strict_ws = HashSet::new();
        private_ws.insert("ws-private".to_string());

        for ws in &self.tab_state.workspaces {
            if ws.is_private || ws.id.eq_ignore_ascii_case("ws-private") {
                private_ws.insert(ws.id.clone());
            }
            if ws.strict_isolation {
                strict_ws.insert(ws.id.clone());
            }
        }
        let stored_ws = self.storage_lock().workspaces();
        for ws in stored_ws {
            if ws.is_private || ws.id.eq_ignore_ascii_case("ws-private") {
                private_ws.insert(ws.id.clone());
            }
            if ws.strict_isolation {
                strict_ws.insert(ws.id);
            }
        }
        (private_ws, strict_ws)
    }

    /// Rebuilds the local hybrid RAG index from non-private bookmarks, reading list, quick notes,
    /// and browsing history, strictly skipping private/strict workspaces and forgetful domains.
    pub(crate) fn handle_rag_reindex(&mut self) -> Value {
        if self.pilot_is_dormant() {
            return json!({ "ok": false, "error": "Local RAG is disabled in Pure mode" });
        }
        let now_unix = now_millis() / 1000;
        let data_dir = self.runtime.data_dir.clone();
        let (private_ws, strict_ws) = self.collect_excluded_rag_workspaces();

        let (bookmarks, reading_list, notes, history, forgetful_domains) = {
            let storage = self.storage_lock();
            (
                storage.bookmarks_ref().to_vec(),
                storage.list_reading_list(),
                storage.get_notes(),
                storage.all_history().to_vec(),
                storage.settings_ref().shield.forgetful_domains.clone(),
            )
        };

        let mut next_index = HybridRagIndex::new();
        let mut skipped_private_count = 0usize;

        for bm in bookmarks {
            let is_forgetful = is_url_forgetful(&bm.url, &forgetful_domains);
            let privacy = TabPrivacyContext {
                is_private: false,
                is_forgetful,
                strict_isolation: false,
            };
            let doc = RagDocument {
                id: format!("bm:{}", bm.id),
                kind: RagDocKind::Bookmark,
                url: bm.url,
                title: bm.title,
                snippet: bm.folder,
                workspace_id: "ws-default".to_string(),
                updated_at_unix: bm.created_at / 1000,
            };
            if !next_index.upsert_document(doc, privacy) {
                skipped_private_count += 1;
            }
        }

        for item in reading_list {
            let is_forgetful = is_url_forgetful(&item.url, &forgetful_domains);
            let privacy = TabPrivacyContext {
                is_private: false,
                is_forgetful,
                strict_isolation: false,
            };
            let doc = RagDocument {
                id: format!("rl:{}", item.id),
                kind: RagDocKind::Bookmark,
                url: item.url,
                title: item.title,
                snippet: if item.is_read {
                    "reading-list (read)".to_string()
                } else {
                    "reading-list (unread)".to_string()
                },
                workspace_id: "ws-default".to_string(),
                updated_at_unix: item.added_at / 1000,
            };
            if !next_index.upsert_document(doc, privacy) {
                skipped_private_count += 1;
            }
        }

        let trimmed_notes = notes.trim();
        if !trimmed_notes.is_empty() {
            let public_privacy = TabPrivacyContext {
                is_private: false,
                is_forgetful: false,
                strict_isolation: false,
            };
            for (idx, chunk) in trimmed_notes
                .split("\n\n")
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .take(MAX_NOTE_CHUNKS)
                .enumerate()
            {
                let first_line = chunk.lines().next().unwrap_or("Quick Note").trim();
                let title = if first_line.is_empty() {
                    format!("Quick Note {}", idx + 1)
                } else {
                    truncate_chars(first_line, MAX_NOTE_TITLE_CHARS)
                };
                let doc = RagDocument {
                    id: format!("note:{idx}"),
                    kind: RagDocKind::Note,
                    url: "aether://notes".to_string(),
                    title,
                    snippet: truncate_chars(chunk, MAX_NOTE_SNIPPET_CHARS),
                    workspace_id: "ws-default".to_string(),
                    updated_at_unix: now_unix,
                };
                if !next_index.upsert_document(doc, public_privacy) {
                    skipped_private_count += 1;
                }
            }
        }

        for entry in history {
            let ws_id = entry
                .workspace_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("ws-default");
            let is_private = ws_id.eq_ignore_ascii_case("ws-private") || private_ws.contains(ws_id);
            let is_strict = strict_ws.contains(ws_id);
            let is_forgetful = is_url_forgetful(&entry.url, &forgetful_domains);
            let privacy = TabPrivacyContext {
                is_private,
                is_forgetful,
                strict_isolation: is_strict,
            };
            let doc = RagDocument {
                id: format!("hist:{}", entry.id),
                kind: RagDocKind::History,
                url: entry.url,
                title: entry.title,
                snippet: format!("Visited {} times", entry.visit_count),
                workspace_id: ws_id.to_string(),
                updated_at_unix: entry.last_visited_at / 1000,
            };
            if !next_index.upsert_document(doc, privacy) {
                skipped_private_count += 1;
            }
        }

        if let Err(err) = save_rag_index_to_disk(&data_dir, &next_index) {
            return json!({ "ok": false, "error": err });
        }
        let indexed_count = next_index.len();
        if let Some(rt) = self.pilot_lock().runtime_mut() {
            rt.rag = next_index;
        }
        json!({
            "ok": true,
            "indexedCount": indexed_count,
            "skippedPrivateCount": skipped_private_count,
            "updatedAtUnix": now_unix,
        })
    }

    /// Searches the local hybrid RAG index, lazy-loading from disk or reindexing when empty.
    pub(crate) fn handle_rag_search(&mut self, args: &[Value]) -> Value {
        if self.pilot_is_dormant() {
            return json!({ "ok": false, "error": "Local RAG is disabled in Pure mode" });
        }
        let (query, limit, workspace_filter) = match args.first() {
            Some(Value::String(s)) => (s.trim().to_string(), DEFAULT_SEARCH_LIMIT, None),
            Some(Value::Object(map)) => {
                let q = map
                    .get("query")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
                let lim = map
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .map(|n| (n as usize).clamp(1, MAX_SEARCH_LIMIT))
                    .unwrap_or(DEFAULT_SEARCH_LIMIT);
                let ws = map
                    .get("workspaceId")
                    .or_else(|| map.get("workspace_id"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                (q, lim, ws)
            }
            _ => (String::new(), DEFAULT_SEARCH_LIMIT, None),
        };

        let (private_ws, strict_ws) = self.collect_excluded_rag_workspaces();
        if let Some(ref ws) = workspace_filter {
            if ws.eq_ignore_ascii_case("ws-private")
                || private_ws.contains(ws)
                || strict_ws.contains(ws)
            {
                let indexed_count = self
                    .pilot_lock()
                    .runtime()
                    .map(|rt| rt.rag.len())
                    .unwrap_or(0);
                return json!({
                    "ok": true,
                    "query": query,
                    "results": [],
                    "indexedCount": indexed_count,
                });
            }
        }

        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();
        let data_dir = self.runtime.data_dir.clone();
        let needs_load = self
            .pilot_lock()
            .runtime()
            .is_some_and(|rt| rt.rag.is_empty());
        if needs_load {
            let loaded_any = {
                let mut slot = self.pilot_lock();
                if let Some(rt) = slot.runtime_mut() {
                    match load_rag_index_from_disk(
                        &data_dir,
                        &mut rt.rag,
                        &private_ws,
                        &strict_ws,
                        &forgetful_domains,
                    ) {
                        Ok(count) => count > 0,
                        Err(err) => {
                            eprintln!("[aether-pilot] warning: failed to load RAG index: {err}");
                            false
                        }
                    }
                } else {
                    false
                }
            };
            if !loaded_any {
                let _ = self.handle_rag_reindex();
            }
        }

        let Some((raw_results, indexed_count)) = self.pilot_lock().runtime().map(|rt| {
            (
                rt.rag.search(&query, limit, workspace_filter.as_deref()),
                rt.rag.len(),
            )
        }) else {
            return json!({ "ok": false, "error": "Local RAG is disabled in Pure mode" });
        };
        // Re-filter against live forgetful_domains and private/strict workspaces so policy updates
        // take effect immediately even before an explicit reindex.
        let results_json: Vec<Value> = raw_results
            .iter()
            .filter(|r| {
                let ws = r.workspace_id.trim();
                if ws.eq_ignore_ascii_case("ws-private")
                    || ws.to_ascii_lowercase().starts_with("private:")
                    || private_ws.contains(ws)
                    || strict_ws.contains(ws)
                {
                    return false;
                }
                if r.kind != RagDocKind::Note
                    && is_url_forgetful(&r.citation.url, &forgetful_domains)
                {
                    return false;
                }
                true
            })
            .map(rag_result_to_ipc_json)
            .collect();

        json!({
            "ok": true,
            "query": query,
            "results": results_json,
            "indexedCount": indexed_count,
        })
    }

    /// Clears the in-memory RAG index and deletes `<data_dir>/pilot_rag_index.json` if present.
    pub(crate) fn handle_rag_clear(&mut self) -> Value {
        if let Some(rt) = self.pilot_lock().runtime_mut() {
            rt.rag.clear();
        }
        let path = pilot_rag_index_path(&self.runtime.data_dir);
        if path.exists() {
            if let Err(err) = std::fs::remove_file(&path) {
                if err.kind() != std::io::ErrorKind::NotFound {
                    return json!({
                        "ok": false,
                        "error": format!("Failed to delete RAG index file: {err}")
                    });
                }
            }
        }
        json!({ "ok": true, "cleared": true })
    }

    /// Clears any in-memory RAG index state so zero RAG RAM is held in `Pure` mode.
    pub(crate) fn clear_in_memory_rag_on_pure(&mut self) {
        if let Some(rt) = self.pilot_lock().runtime_mut() {
            rt.rag.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_runtime::AppRuntime;
    use aether_core::models::Workspace;
    use aether_pilot::PilotPosture;
    use std::sync::Arc;
    use uuid::Uuid;

    fn make_rag_test_engine() -> (
        PathBuf,
        tao::event_loop::EventLoop<crate::events::UserEvent>,
        BrowserEngine,
    ) {
        let dir = std::env::temp_dir().join(format!("aether-rag-mgr-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut builder =
            tao::event_loop::EventLoopBuilder::<crate::events::UserEvent>::with_user_event();
        #[cfg(target_os = "windows")]
        {
            use tao::platform::windows::EventLoopBuilderExtWindows;
            builder.with_any_thread(true);
        }
        let event_loop = builder.build();
        let proxy = event_loop.create_proxy();
        let runtime = AppRuntime::initialize(dir.clone(), proxy.clone(), false);
        let engine = BrowserEngine::new_with_runtime(Arc::clone(&runtime), proxy, false, None);
        engine.pilot_lock().transition(PilotPosture::Pilot);
        (dir, event_loop, engine)
    }

    #[test]
    fn rag_manager_excludes_private_strict_and_forgetful_records_with_zero_leakage() {
        let (dir, _el, mut engine) = make_rag_test_engine();
        {
            let mut storage = engine.storage_lock();
            let mut settings = storage.settings();
            settings.shield.forgetful_domains = vec!["ephemeral.test".to_string()];
            storage.update_settings(settings);

            let mut workspaces = storage.workspaces();
            workspaces.push(Workspace {
                id: "ws-strict-lab".to_string(),
                name: "Strict".to_string(),
                icon: "lock".to_string(),
                color: "#000000".to_string(),
                partition: "strict-lab".to_string(),
                is_private: false,
                strict_isolation: true,
                theme_override: None,
                accent_override: None,
                route_mode: "direct".to_string(),
                locked_by_biometric: false,
                biometric_auto_lock_minutes: 0,
                biometric_lock_on_blur: false,
                external_agent_policy: "blocked".to_string(),
                routing_rules: Vec::new(),
            });
            storage.save_workspaces(workspaces).unwrap();

            storage.add_bookmark(
                "Public Rust Handbook".into(),
                "https://rust-lang.org/learn".into(),
                "Dev".into(),
                None,
            );
            storage.add_bookmark(
                "Secret Forgetful Bookmark".into(),
                "https://sub.ephemeral.test/secret".into(),
                "Hidden".into(),
                None,
            );
            storage.record_history(
                "https://public.example/notes",
                "Public Browser Notes",
                None,
                Some("ws-default".to_string()),
            );
            storage.record_history(
                "https://secret-private.example/token",
                "Incognito Secret",
                None,
                Some("ws-private".to_string()),
            );
            storage.record_history(
                "https://strict-only.example/vault",
                "Strict Vault Secret",
                None,
                Some("ws-strict-lab".to_string()),
            );
            storage.record_history(
                "https://ephemeral.test/banking",
                "Forgetful Banking Secret",
                None,
                Some("ws-default".to_string()),
            );
            storage
                .save_notes("Alpha architecture memo\n\nSecond note paragraph".into())
                .unwrap();
        }

        let reindex = engine.handle_rag_reindex();
        assert_eq!(reindex["ok"], json!(true));
        assert_eq!(reindex["indexedCount"], json!(4)); // 1 bookmark + 1 history + 2 note chunks
        assert_eq!(reindex["skippedPrivateCount"], json!(4));

        // Persisted file must never contain private, strict, or forgetful entries.
        let persisted = std::fs::read_to_string(pilot_rag_index_path(&dir)).unwrap();
        assert!(persisted.contains("rust-lang.org"));
        assert!(!persisted.contains("ephemeral.test"));
        assert!(!persisted.contains("ws-private"));
        assert!(!persisted.contains("secret-private.example"));
        assert!(!persisted.contains("strict-only.example"));

        let hits = engine.handle_rag_search(&[json!({ "query": "secret" })]);
        assert_eq!(hits["ok"], json!(true));
        assert_eq!(hits["results"].as_array().unwrap().len(), 0);

        let rust_hits = engine.handle_rag_search(&[json!({ "query": "rust handbook" })]);
        assert_eq!(rust_hits["ok"], json!(true));
        let first = &rust_hits["results"].as_array().unwrap()[0];
        let citation = first["citation"].as_object().expect("citation object");
        assert!(citation.contains_key("tabId"));
        assert!(citation.contains_key("url"));
        assert!(citation.contains_key("title"));
        assert!(citation.contains_key("quote"));
        assert!(!citation.contains_key("tab_id"));
        assert!(!citation.contains_key("excerpt"));

        // Persisted index reload must also strip custom private/strict/forgetful docs.
        let seeded_docs = json!([
            {
                "id": "bm:keep",
                "kind": "bookmark",
                "url": "https://public.example/guide",
                "title": "Public Guide",
                "snippet": "Safe content",
                "workspaceId": "ws-default",
                "updatedAtUnix": 1700000000
            },
            {
                "id": "hist:strict",
                "kind": "history",
                "url": "https://strict.example/doc",
                "title": "Strict Doc",
                "snippet": "Should drop",
                "workspaceId": "ws-strict-lab",
                "updatedAtUnix": 1700000001
            },
            {
                "id": "hist:forget",
                "kind": "history",
                "url": "https://sub.ephemeral.test/page",
                "title": "Forgetful Doc",
                "snippet": "Should drop",
                "workspaceId": "ws-default",
                "updatedAtUnix": 1700000002
            }
        ]);
        std::fs::write(pilot_rag_index_path(&dir), seeded_docs.to_string()).unwrap();
        let (private_ws, strict_ws) = engine.collect_excluded_rag_workspaces();
        let mut reloaded = HybridRagIndex::new();
        let count = load_rag_index_from_disk(
            &dir,
            &mut reloaded,
            &private_ws,
            &strict_ws,
            &["ephemeral.test".to_string()],
        )
        .unwrap();
        assert_eq!(count, 1);
        assert_eq!(reloaded.len(), 1);
        let reloaded_hits = reloaded.search("guide", 5, None);
        assert_eq!(reloaded_hits.len(), 1);
        assert_eq!(reloaded_hits[0].doc_id, "bm:keep");

        // Clear removes memory & file; Pure mode fails closed.
        let cleared = engine.handle_rag_clear();
        assert_eq!(cleared["ok"], json!(true));
        assert!(!pilot_rag_index_path(&dir).exists());

        engine.clear_in_memory_rag_on_pure();
        engine.pilot_lock().transition(PilotPosture::Pure);
        assert_eq!(engine.handle_rag_reindex()["ok"], json!(false));
        assert_eq!(
            engine.handle_rag_search(&[json!("rust")])["ok"],
            json!(false)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
