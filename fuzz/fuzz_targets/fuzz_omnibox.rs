#![no_main]

use std::collections::HashSet;

use aether_core::models::{Bookmark, CustomSearchEngine, HistoryEntry, Tab};
use aether_core::omnibox::{
    build_omnibox_suggestions_with_workspace, evaluate_safe_math, resolve_omnibox_input,
    resolve_omnibox_input_with_custom, OmniboxWorkspaceContext,
};
use libfuzzer_sys::fuzz_target;

fn is_dangerous_resolved_url(url: &str) -> bool {
    let trimmed = url.trim_start();
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("javascript:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("file:")
        || lower.starts_with("data:text/html")
        || lower.starts_with("data:image/svg+xml")
}

fuzz_target!(|data: &[u8]| {
    let input = String::from_utf8_lossy(data);

    let resolved = resolve_omnibox_input(&input, "duckduckgo");
    assert!(
        !is_dangerous_resolved_url(&resolved),
        "resolve_omnibox_input emitted dangerous URL: {resolved}"
    );

    let custom_engines = vec![
        CustomSearchEngine {
            id: "docs".to_string(),
            name: "Docs".to_string(),
            keyword: "docs".to_string(),
            search_url: "https://docs.example.com/search?q={query}".to_string(),
        },
        CustomSearchEngine {
            id: "evil".to_string(),
            name: "Evil".to_string(),
            keyword: "evil".to_string(),
            search_url: "javascript:alert({query})".to_string(),
        },
    ];
    let resolved_custom = resolve_omnibox_input_with_custom(&input, "evil", &custom_engines);
    assert!(
        !is_dangerous_resolved_url(&resolved_custom),
        "resolve_omnibox_input_with_custom emitted dangerous URL: {resolved_custom}"
    );

    if let Some(val_str) = evaluate_safe_math(&input) {
        let parsed: f64 = val_str
            .parse()
            .expect("evaluate_safe_math output must parse as finite f64");
        assert!(parsed.is_finite(), "evaluate_safe_math produced non-finite");
        assert!(
            parsed.abs() <= 1e15 + 1.0,
            "evaluate_safe_math exceeded bound: {parsed}"
        );
    }

    let tabs = vec![
        Tab {
            id: "tab-pub".to_string(),
            url: "https://example.com/docs".to_string(),
            title: "Example Docs".to_string(),
            favicon: String::new(),
            is_loading: false,
            can_go_back: false,
            can_go_forward: false,
            is_pinned: false,
            is_muted: false,
            is_audible: false,
            is_hibernated: false,
            group_id: None,
            workspace_id: "ws-default".to_string(),
            memory_kb: 1024,
            cpu_percent: 0.5,
            last_active_at: 1_700_000_000_000,
            is_private: false,
            zoom_factor: 1.0,
            scroll_y: None,
            blocked_count: None,
            parent_tab_id: None,
            island_id: None,
            is_suspended: false,
            media_paused: false,
            is_pip: false,
            thumbnail_url: None,
            pin_tier: "none".to_string(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: 0,
        },
        Tab {
            id: "tab-priv".to_string(),
            url: "https://private-secret.example/login".to_string(),
            title: "Private Secret".to_string(),
            favicon: String::new(),
            is_loading: false,
            can_go_back: false,
            can_go_forward: false,
            is_pinned: false,
            is_muted: false,
            is_audible: false,
            is_hibernated: false,
            group_id: None,
            workspace_id: "ws-private".to_string(),
            memory_kb: 1024,
            cpu_percent: 0.5,
            last_active_at: 1_700_000_000_000,
            is_private: true,
            zoom_factor: 1.0,
            scroll_y: None,
            blocked_count: None,
            parent_tab_id: None,
            island_id: None,
            is_suspended: false,
            media_paused: false,
            is_pip: false,
            thumbnail_url: None,
            pin_tier: "none".to_string(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: 0,
        },
    ];
    let bookmarks = vec![Bookmark {
        id: "bm-1".to_string(),
        title: "Rust Lang".to_string(),
        url: "https://www.rust-lang.org/".to_string(),
        favicon: None,
        folder: "Dev".to_string(),
        created_at: 1_700_000_000_000,
    }];
    let history = vec![HistoryEntry {
        id: "h-1".to_string(),
        url: "https://github.com/rust-lang/rust".to_string(),
        title: "Rust GitHub".to_string(),
        favicon: None,
        visit_count: 5,
        last_visited_at: 1_700_000_000_000,
        workspace_id: Some("ws-default".to_string()),
    }];
    let mut isolated = HashSet::new();
    isolated.insert("ws-work".to_string());
    let ws_ctx = OmniboxWorkspaceContext {
        active_workspace_id: Some("ws-default"),
        strict_isolation: false,
        isolated_workspace_ids: isolated,
    };

    let suggestions = build_omnibox_suggestions_with_workspace(
        &input,
        "duckduckgo",
        &custom_engines,
        &tabs,
        &bookmarks,
        &history,
        true,
        &ws_ctx,
    );
    for s in suggestions {
        assert_ne!(
            s.tab_id.as_deref(),
            Some("tab-priv"),
            "private tab leaked into omnibox suggestions"
        );
        assert!(
            !is_dangerous_resolved_url(&s.url),
            "suggestion emitted dangerous URL: {}",
            s.url
        );
    }
});
