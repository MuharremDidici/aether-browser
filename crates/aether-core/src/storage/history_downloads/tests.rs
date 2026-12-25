use super::super::StorageManager;
use super::{HISTORY_PERSIST_INTERVAL, MAX_HISTORY_ENTRIES};
use crate::models::{DownloadItem, HistoryEntry};
use std::collections::HashSet;
use std::fs;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use uuid::Uuid;

#[test]
fn history_move_to_front_and_clear_work() {
    let dir = std::env::temp_dir().join(format!("aether-hist-test-{}", Uuid::new_v4()));
    let mut store = StorageManager::new(dir.clone());

    store.record_history("https://a.example", "A", None, None);
    store.record_history("https://b.example", "B", None, None);
    store.record_history("https://a.example", "A2", None, None);
    let hist = store.query_history("", 10);
    assert_eq!(hist.len(), 2);
    assert_eq!(hist[0].url, "https://a.example");
    assert_eq!(hist[0].visit_count, 2);
    assert_eq!(hist[0].title, "A2");

    store.clear_history_since(None);
    assert!(store.query_history("", 10).is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn per_workspace_history_tracks_visits_filters_and_clears_independently() {
    let dir = std::env::temp_dir().join(format!("aether-ws-hist-{}", Uuid::new_v4()));
    let mut store = StorageManager::new(dir.clone());

    store.record_history("https://github.com/org/repo", "Repo (Personal)", None, None);
    store.record_history(
        "https://github.com/org/repo",
        "Repo (Work)",
        None,
        Some("ws-work".into()),
    );
    store.record_history(
        "https://github.com/org/repo",
        "Repo (Work)",
        None,
        Some("ws-work".into()),
    );
    store.record_history(
        "https://vault.internal/",
        "Secret Vault",
        None,
        Some("ws-isolated".into()),
    );

    let personal = store.query_history_for_workspace("", 10, Some("ws-default"), &HashSet::new());
    assert_eq!(personal.len(), 1);
    assert_eq!(personal[0].visit_count, 1);

    let work = store.query_history_for_workspace("", 10, Some("ws-work"), &HashSet::new());
    assert_eq!(work.len(), 1);
    assert_eq!(work[0].visit_count, 2);

    let mut excluded = HashSet::new();
    excluded.insert("ws-isolated".to_string());
    let visible_all = store.query_history_for_workspace("", 10, None, &excluded);
    assert_eq!(visible_all.len(), 2);
    assert!(!visible_all
        .iter()
        .any(|h| h.url == "https://vault.internal/"));

    store.clear_history_for_workspace("all", Some("ws-work"));
    assert!(store
        .query_history_for_workspace("", 10, Some("ws-work"), &HashSet::new())
        .is_empty());
    assert_eq!(
        store
            .query_history_for_workspace("", 10, Some("ws-default"), &HashSet::new())
            .len(),
        1
    );
    assert_eq!(
        store
            .query_history_for_workspace("", 10, Some("ws-isolated"), &HashSet::new())
            .len(),
        1
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn record_history_title_update_deduplicates_and_updates_in_place_without_shifting() {
    let dir = std::env::temp_dir().join(format!("aether-hist-dedup-{}", Uuid::new_v4()));
    let mut store = StorageManager::new(dir.clone());

    store.record_history("https://first.example", "First", None, None);
    store.record_history("https://second.example", "Second", None, None);

    assert!(store.record_history_title_update(
        "https://first.example",
        "First Updated",
        None,
        None
    ));
    let hist = store.all_history();
    assert_eq!(hist[0].url, "https://second.example");
    assert_eq!(hist[1].url, "https://first.example");
    assert_eq!(hist[1].title, "First Updated");
    assert_eq!(hist[1].visit_count, 1);

    assert!(!store.record_history_title_update("https://second.example", "Second", None, None));
    assert_eq!(store.all_history()[0].visit_count, 1);

    assert!(store.record_history_title_update("https://second.example", "Second Live", None, None));
    assert_eq!(store.all_history()[0].title, "Second Live");
    assert_eq!(store.all_history()[0].visit_count, 1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn delete_history_by_domain_batch_and_delete_download() {
    let dir = std::env::temp_dir().join(format!("aether-del-apis-{}", Uuid::new_v4()));
    let mut store = StorageManager::new(dir.clone());

    store.record_history("https://Example.COM/a", "Ex A", None, None);
    store.record_history("http://example.com.:8080/b", "Ex B", None, None);
    store.record_history("https://sub.example.com/c", "Sub", None, None);
    store.record_history("https://rust-lang.org/", "Rust", None, None);
    store.record_history("https://docs.rs/", "Docs", None, None);

    let removed_domain = store.delete_history_by_domain("HTTPS://EXAMPLE.com./path");
    assert_eq!(removed_domain, 2);
    let remaining: Vec<String> = store.all_history().iter().map(|h| h.url.clone()).collect();
    assert_eq!(
        remaining,
        vec![
            "https://docs.rs/".to_string(),
            "https://rust-lang.org/".to_string(),
            "https://sub.example.com/c".to_string(),
        ]
    );
    assert_eq!(store.delete_history_by_domain("   "), 0);
    assert_eq!(store.delete_history_by_domain("missing.example"), 0);

    let ids_to_delete: Vec<String> = store
        .all_history()
        .iter()
        .filter(|h| h.url.contains("docs.rs") || h.url.contains("sub.example.com"))
        .map(|h| h.id.clone())
        .collect();
    assert_eq!(store.delete_history_batch(&ids_to_delete), 2);
    assert_eq!(store.all_history().len(), 1);
    assert_eq!(store.all_history()[0].url, "https://rust-lang.org/");
    assert_eq!(store.delete_history_batch(&[]), 0);

    store.upsert_download(DownloadItem {
        id: "dl-1".into(),
        filename: "a.zip".into(),
        url: "https://example.com/a.zip".into(),
        save_path: "a.zip".into(),
        mime_type: "application/zip".into(),
        total_bytes: 100,
        received_bytes: 100,
        speed_bytes_per_sec: 0,
        state: "completed".into(),
        started_at: 1,
        completed_at: Some(2),
        sha256: None,
        is_dangerous: false,
        danger_reason: None,
    });
    store.upsert_download(DownloadItem {
        id: "dl-2".into(),
        filename: "b.zip".into(),
        url: "https://example.com/b.zip".into(),
        save_path: "b.zip".into(),
        mime_type: "application/zip".into(),
        total_bytes: 200,
        received_bytes: 200,
        speed_bytes_per_sec: 0,
        state: "completed".into(),
        started_at: 3,
        completed_at: Some(4),
        sha256: None,
        is_dangerous: false,
        danger_reason: None,
    });

    assert!(store.delete_download("dl-1"));
    assert!(!store.delete_download("dl-1"));
    assert_eq!(store.list_downloads().len(), 1);
    assert_eq!(store.list_downloads()[0].id, "dl-2");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn import_history_batch_deduplicates_and_filters_urls() {
    let dir = std::env::temp_dir().join(format!("aether-imp-hist-{}", Uuid::new_v4()));
    let mut store = StorageManager::new(dir.clone());

    let count = store.import_history_batch(vec![
        HistoryEntry {
            id: String::new(),
            url: "https://rust-lang.org/".into(),
            title: "Rust".into(),
            favicon: None,
            visit_count: 3,
            last_visited_at: 2000,
            workspace_id: None,
        },
        HistoryEntry {
            id: String::new(),
            url: "https://rust-lang.org/".into(),
            title: "Rust Updated".into(),
            favicon: None,
            visit_count: 2,
            last_visited_at: 3000,
            workspace_id: None,
        },
        HistoryEntry {
            id: String::new(),
            url: "chrome://settings".into(),
            title: "Settings".into(),
            favicon: None,
            visit_count: 1,
            last_visited_at: 4000,
            workspace_id: None,
        },
    ]);

    assert_eq!(count, 1);
    assert_eq!(store.all_history().len(), 1);
    assert_eq!(store.all_history()[0].visit_count, 5);
    assert_eq!(store.all_history()[0].title, "Rust Updated");

    // Merging ONLY into existing entries (imported == 0) MUST still persist!
    store.flush();
    let merge_only = store.import_history_batch(vec![HistoryEntry {
        id: String::new(),
        url: "https://rust-lang.org/".into(),
        title: "Rust Merged".into(),
        favicon: None,
        visit_count: 4,
        last_visited_at: 9000,
        workspace_id: None,
    }]);
    assert_eq!(merge_only, 0);
    store.flush();

    let reloaded = StorageManager::new(dir.clone());
    assert_eq!(reloaded.all_history().len(), 1);
    assert_eq!(reloaded.all_history()[0].visit_count, 9);
    assert_eq!(reloaded.all_history()[0].title, "Rust Merged");
    assert_eq!(reloaded.all_history()[0].last_visited_at, 9000);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn delete_history_matching_domain_removes_root_and_subdomains() {
    let dir = std::env::temp_dir().join(format!("aether-del-match-{}", Uuid::new_v4()));
    let mut store = StorageManager::new(dir.clone());

    store.record_history("https://instagram.com/", "IG Root", None, None);
    store.record_history(
        "https://www.instagram.com/accounts/login/",
        "IG Login",
        None,
        None,
    );
    store.record_history("https://l.instagram.com/?u=x", "IG Link", None, None);
    store.record_history("https://notinstagram.com/", "Other", None, None);
    store.record_history("https://rust-lang.org/", "Rust", None, None);

    let removed = store.delete_history_matching_domain("instagram.com");
    assert_eq!(removed, 3);
    let remaining: Vec<String> = store.all_history().iter().map(|h| h.url.clone()).collect();
    assert_eq!(
        remaining,
        vec![
            "https://rust-lang.org/".to_string(),
            "https://notinstagram.com/".to_string(),
        ]
    );
    assert_eq!(store.delete_history_matching_domain("   "), 0);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn record_history_rejects_dangerous_schemes_and_control_chars() {
    let dir = std::env::temp_dir().join(format!("aether-hist-scheme-{}", Uuid::new_v4()));
    let mut store = StorageManager::new(dir.clone());

    store.record_history("javascript:alert(1)", "XSS", None, None);
    store.record_history(
        "data:text/html,<script>alert(1)</script>",
        "Data",
        None,
        None,
    );
    store.record_history("file:///C:/Windows/win.ini", "File", None, None);
    store.record_history("https://evil.example/\r\nX-Injected: 1", "Ctrl", None, None);
    store.record_history("https://safe.example/", "Safe", None, None);

    assert_eq!(store.all_history().len(), 1);
    assert_eq!(store.all_history()[0].url, "https://safe.example/");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn delete_history_by_domain_in_workspace_scopes_deletions_cleanly() {
    let dir = std::env::temp_dir().join(format!("aether-hist-ws-dom-{}", Uuid::new_v4()));
    let mut store = StorageManager::new(dir.clone());

    store.record_history("https://example.com/p1", "Default", None, None);
    store.record_history(
        "https://example.com/w1",
        "Work",
        None,
        Some("ws-work".into()),
    );
    store.record_history(
        "https://example.com/r1",
        "Research",
        None,
        Some("ws-research".into()),
    );
    store.record_history(
        "https://other.org/w2",
        "Other Work",
        None,
        Some("ws-work".into()),
    );

    let removed_work =
        store.delete_history_by_domain_in_workspace("https://example.com", Some("ws-work"));
    assert_eq!(removed_work, 1);

    let work_left = store.query_history_for_workspace("", 10, Some("ws-work"), &HashSet::new());
    assert_eq!(work_left.len(), 1);
    assert_eq!(work_left[0].url, "https://other.org/w2");

    // Default and Research entries for example.com remain intact
    assert_eq!(
        store
            .query_history_for_workspace("", 10, Some("ws-default"), &HashSet::new())
            .len(),
        1
    );
    assert_eq!(
        store
            .query_history_for_workspace("", 10, Some("ws-research"), &HashSet::new())
            .len(),
        1
    );

    // None deletes globally across all remaining workspaces
    let removed_global = store.delete_history_by_domain_in_workspace("example.com", None);
    assert_eq!(removed_global, 2);
    assert_eq!(store.all_history().len(), 1);
    assert_eq!(store.all_history()[0].url, "https://other.org/w2");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn upsert_download_throttles_progress_ticks_and_flushes_on_state_change() {
    let dir = std::env::temp_dir().join(format!("aether-dl-throttle-{}", Uuid::new_v4()));
    let mut store = StorageManager::new(dir.clone());

    let make_dl = |received: u64, state: &str| DownloadItem {
        id: "dl-throttle".into(),
        filename: "large.iso".into(),
        url: "https://example.com/large.iso".into(),
        save_path: "large.iso".into(),
        mime_type: "application/octet-stream".into(),
        total_bytes: 1000,
        received_bytes: received,
        speed_bytes_per_sec: 100,
        state: state.into(),
        started_at: 1,
        completed_at: None,
        sha256: None,
        is_dangerous: false,
        danger_reason: None,
    };

    store.upsert_download(make_dl(10, "progressing"));
    assert!(!store.downloads_dirty.load(Ordering::Acquire));

    // Rapid progress tick within <500ms updates in-memory state and marks dirty without rescheduling
    store.upsert_download(make_dl(200, "progressing"));
    assert!(store.downloads_dirty.load(Ordering::Acquire));
    assert_eq!(store.list_downloads()[0].received_bytes, 200);

    // State transition immediately schedules persistence
    store.upsert_download(make_dl(1000, "completed"));
    assert!(!store.downloads_dirty.load(Ordering::Acquire));
    store.flush();

    let reloaded = StorageManager::new(dir.clone());
    assert_eq!(reloaded.list_downloads()[0].received_bytes, 1000);
    assert_eq!(reloaded.list_downloads()[0].state, "completed");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn import_history_batch_accepts_case_insensitive_http_and_rejects_control_chars() {
    let dir = std::env::temp_dir().join(format!("aether-imp-hist-ci-{}", Uuid::new_v4()));
    let mut store = StorageManager::new(dir.clone());
    let count = store.import_history_batch(vec![
        HistoryEntry {
            id: String::new(),
            url: "HTTP://example.com/1".into(),
            title: "Upper".into(),
            favicon: None,
            visit_count: 1,
            last_visited_at: 100,
            workspace_id: None,
        },
        HistoryEntry {
            id: String::new(),
            url: "  HtTpS://example.org/2  ".into(),
            title: "Mixed".into(),
            favicon: None,
            visit_count: 1,
            last_visited_at: 200,
            workspace_id: None,
        },
        HistoryEntry {
            id: String::new(),
            url: "https://example.org/2".into(),
            title: "Work Copy".into(),
            favicon: None,
            visit_count: 1,
            last_visited_at: 250,
            workspace_id: Some("ws-work".into()),
        },
        HistoryEntry {
            id: String::new(),
            url: "https://evil.example/\r\nX-Hdr: 1".into(),
            title: "Ctrl".into(),
            favicon: None,
            visit_count: 1,
            last_visited_at: 300,
            workspace_id: None,
        },
    ]);
    assert_eq!(count, 3);
    assert_eq!(store.all_history().len(), 3);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn record_history_throttles_writes_and_flush_persists_dirty_entries() {
    let dir = std::env::temp_dir().join(format!("aether-hist-dirty-{}", Uuid::new_v4()));
    {
        let mut store = StorageManager::new(dir.clone());
        store.record_history("https://one.example", "One", None, None);
        assert!(!store.history_dirty.load(Ordering::Acquire));

        store.record_history("https://two.example", "Two", None, None);
        assert!(store.history_dirty.load(Ordering::Acquire));

        // Revisiting index 0 updates in-place without shifting
        store.record_history("https://two.example", "Two v2", None, None);
        assert_eq!(store.all_history()[0].title, "Two v2");
        assert_eq!(store.all_history()[0].visit_count, 2);

        // Revisit index 1 rotates into index 0
        store.record_history("https://one.example", "One v2", None, None);
        assert_eq!(store.all_history()[0].url, "https://one.example");
        assert_eq!(store.all_history()[1].url, "https://two.example");

        store.flush();
        assert!(!store.history_dirty.load(Ordering::Acquire));
    }

    let reloaded = StorageManager::new(dir.clone());
    assert_eq!(reloaded.all_history().len(), 2);
    assert_eq!(reloaded.all_history()[0].url, "https://one.example");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn record_history_index_map_maintains_order_at_capacity_and_revisits() {
    let dir = std::env::temp_dir().join(format!("aether-hist-cap-{}", Uuid::new_v4()));
    let mut store = StorageManager::new(dir.clone());

    // Fill up to MAX_HISTORY_ENTRIES + 5 to exercise eviction + index map consistency
    for i in 0..(MAX_HISTORY_ENTRIES + 5) {
        store.record_history(
            &format!("https://site-{i}.example/"),
            &format!("Site {i}"),
            None,
            None,
        );
    }
    assert_eq!(store.all_history().len(), MAX_HISTORY_ENTRIES);
    assert_eq!(
        store.all_history()[0].url,
        format!("https://site-{}.example/", MAX_HISTORY_ENTRIES + 4)
    );
    // Oldest 5 entries (0..5) were evicted
    assert!(store
        .find_history_pos("ws-default", "https://site-0.example/")
        .is_none());

    // Revisit a deep entry near the tail -> moves cleanly to index 0 with visit_count == 2
    let deep_url = "https://site-100.example/";
    let prev_pos = store.find_history_pos("ws-default", deep_url).unwrap();
    assert!(prev_pos > 100);
    store.record_history(deep_url, "Deep Revisited", None, None);
    assert_eq!(store.all_history()[0].url, deep_url);
    assert_eq!(store.all_history()[0].visit_count, 2);
    assert_eq!(store.all_history()[0].title, "Deep Revisited");
    assert_eq!(store.find_history_pos("ws-default", deep_url), Some(0));

    // Title update on another deep entry updates in-place without moving
    let mid_url = "https://site-250.example/";
    let mid_pos = store.find_history_pos("ws-default", mid_url).unwrap();
    assert!(store.record_history_title_update(mid_url, "Mid Updated", None, None));
    assert_eq!(store.find_history_pos("ws-default", mid_url), Some(mid_pos));
    assert_eq!(store.all_history()[mid_pos].title, "Mid Updated");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn record_history_title_update_honors_persist_interval_and_flushes_cleanly() {
    let dir = std::env::temp_dir().join(format!("aether-hist-title-throt-{}", Uuid::new_v4()));
    {
        let mut store = StorageManager::new(dir.clone());
        // Initial record triggers immediate persist and sets `last_history_persist_at`.
        store.record_history("https://throttle.example/page", "Initial", None, None);
        assert!(!store.history_dirty.load(Ordering::Acquire));

        // Title & favicon updates arriving within HISTORY_PERSIST_INTERVAL must be throttled
        // (marking dirty rather than scheduling an immediate write on every title mutation).
        assert!(store.record_history_title_update(
            "https://throttle.example/page",
            "Loaded Title",
            Some("https://throttle.example/favicon.ico".into()),
            None,
        ));
        assert!(
            store.history_dirty.load(Ordering::Acquire),
            "title update within HISTORY_PERSIST_INTERVAL must defer persistence"
        );

        // Once the persist interval has elapsed, the next title update schedules persistence.
        store.last_history_persist_at =
            Some(Instant::now() - HISTORY_PERSIST_INTERVAL - Duration::from_millis(50));
        assert!(store.record_history_title_update(
            "https://throttle.example/page",
            "Final Title",
            None,
            None,
        ));
        assert!(
            !store.history_dirty.load(Ordering::Acquire),
            "title update after HISTORY_PERSIST_INTERVAL must schedule persistence"
        );

        // Another rapid title update marks dirty again, and Drop/flush persists it cleanly.
        assert!(store.record_history_title_update(
            "https://throttle.example/page",
            "Flushed Title",
            None,
            None,
        ));
        assert!(store.history_dirty.load(Ordering::Acquire));
        store.flush();
        assert!(!store.history_dirty.load(Ordering::Acquire));
    }

    let reloaded = StorageManager::new(dir.clone());
    assert_eq!(reloaded.all_history().len(), 1);
    assert_eq!(reloaded.all_history()[0].title, "Flushed Title");
    assert_eq!(
        reloaded.all_history()[0].favicon.as_deref(),
        Some("https://throttle.example/favicon.ico")
    );

    let _ = fs::remove_dir_all(&dir);
}
