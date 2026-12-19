use super::matching::{
    contains_ci, contains_word_prefix_ci, fold_case_query, split_http_url_fast, starts_with_ci,
    strip_common_subdomains,
};
use super::math::evaluate_safe_math;
use super::resolve::{
    is_local_or_ip_input, is_safe_http_url, resolve_omnibox_input,
    resolve_omnibox_input_with_custom,
};
use super::suggestions::{
    build_omnibox_suggestions, build_omnibox_suggestions_with_options,
    build_omnibox_suggestions_with_workspace, OmniboxWorkspaceContext,
};
use crate::models::{now_millis, CustomSearchEngine, HistoryEntry, OmniboxSuggestion, Tab};
use std::collections::HashSet;

#[test]
fn resolves_urls_localhost_bangs_custom_and_search() {
    assert_eq!(
        resolve_omnibox_input("github.com", "duckduckgo"),
        "https://github.com"
    );
    assert_eq!(
        resolve_omnibox_input("localhost:5173", "duckduckgo"),
        "http://localhost:5173"
    );
    assert_eq!(
        resolve_omnibox_input("localhost/api", "duckduckgo"),
        "http://localhost/api"
    );
    // Must NOT treat "localhost-foo" as localhost!
    assert_eq!(
        resolve_omnibox_input("localhost-foo", "duckduckgo"),
        "https://duckduckgo.com/?q=localhost-foo"
    );
    assert_eq!(
        resolve_omnibox_input("!gh rust wry", "duckduckgo"),
        "https://github.com/search?q=rust+wry"
    );
    assert_eq!(
        resolve_omnibox_input("best rust browser", "google"),
        "https://www.google.com/search?q=best+rust+browser"
    );

    let custom = vec![CustomSearchEngine {
        id: "crates".into(),
        name: "Crates.io".into(),
        keyword: "crates".into(),
        search_url: "https://crates.io/search?q={query}".into(),
    }];
    assert_eq!(
        resolve_omnibox_input_with_custom("@crates serde", "duckduckgo", &custom),
        "https://crates.io/search?q=serde"
    );
    assert_eq!(
        resolve_omnibox_input_with_custom("!crates tokio", "duckduckgo", &custom),
        "https://crates.io/search?q=tokio"
    );
}

#[test]
fn evaluates_safe_math_with_leading_equals_and_overflow_guard() {
    assert_eq!(evaluate_safe_math("2 + 2 * 10").as_deref(), Some("22"));
    assert_eq!(
        evaluate_safe_math("= (128 * 4) / 16").as_deref(),
        Some("32")
    );
    assert_eq!(evaluate_safe_math("(3 + 5) ^ 2 / 4").as_deref(), Some("16"));
    assert_eq!(evaluate_safe_math("process.exit(1)"), None);
    assert_eq!(evaluate_safe_math("1 / 0"), None);
    // Overflow guard on huge exponents
    assert_eq!(evaluate_safe_math("9 ^ 9 ^ 9"), None);
    assert_eq!(evaluate_safe_math("2 ^ 5000"), None);
}

#[test]
fn excludes_private_tabs_and_suggests_custom_engines() {
    let custom = vec![CustomSearchEngine {
        id: "crates".into(),
        name: "Crates.io".into(),
        keyword: "crates".into(),
        search_url: "https://crates.io/search?q={query}".into(),
    }];
    let make_tab = |id: &str, title: &str, is_private: bool| Tab {
        id: id.into(),
        url: format!("https://{id}.example.com"),
        title: title.into(),
        favicon: String::new(),
        is_loading: false,
        can_go_back: false,
        can_go_forward: false,
        is_pinned: false,
        is_muted: false,
        is_audible: false,
        is_hibernated: false,
        group_id: None,
        workspace_id: "ws-default".into(),
        memory_kb: 0,
        cpu_percent: 0.0,
        last_active_at: 0,
        is_private,
        zoom_factor: 1.0,
        scroll_y: None,
        blocked_count: None,
        parent_tab_id: None,
        island_id: None,
        is_suspended: false,
        media_paused: false,
        is_pip: false,
        thumbnail_url: None,
        pin_tier: "none".into(),
        essential_container_id: None,
        folder_id: None,
        last_touched_at: 0,
    };
    let tabs = vec![
        make_tab("pub", "Secret Public", false),
        make_tab("priv", "Secret Private", true),
    ];

    let suggestions = build_omnibox_suggestions_with_options(
        "secret",
        "duckduckgo",
        &custom,
        &tabs,
        &[],
        &[],
        true,
    );
    assert!(suggestions
        .iter()
        .any(|s| s.tab_id.as_deref() == Some("pub")));
    assert!(!suggestions
        .iter()
        .any(|s| s.tab_id.as_deref() == Some("priv")));

    let custom_sugg = build_omnibox_suggestions_with_options(
        "@crates serde",
        "duckduckgo",
        &custom,
        &[],
        &[],
        &[],
        true,
    );
    assert!(custom_sugg
        .iter()
        .any(|s| s.kind == "bang" && s.url == "https://crates.io/search?q=serde"));

    // Case-insensitive built-in bang stripping (e.g. "!GH rust")
    let upper_bang =
        build_omnibox_suggestions_with_options("!GH rust", "duckduckgo", &[], &[], &[], &[], true);
    assert!(upper_bang
        .iter()
        .any(|s| s.kind == "bang" && s.url == "https://github.com/search?q=rust"));
}

#[test]
fn filters_oauth_noise_synthesizes_root_domain_and_ranks_all_history_by_frecency() {
    let now = now_millis();
    let make_hist = |url: &str, title: &str, visits: u32, age_ms: u64| HistoryEntry {
        id: uuid::Uuid::new_v4().to_string(),
        url: url.to_string(),
        title: title.to_string(),
        favicon: None,
        visit_count: visits,
        last_visited_at: now.saturating_sub(age_ms),
        workspace_id: None,
    };

    // Simulate 5 noisy OAuth/SetSID entries + 1 real YouTube watch + older GitHub Aether entry beyond index 6
    let history = vec![
        make_hist(
            "https://gds.google.com/web/landing?continue=https://www.youtube.com/",
            "Profil resmi ekleyin",
            1,
            1000,
        ),
        make_hist(
            "https://www.youtube.com/signin?action_handle_signin=true&next=/watch?v=dIRJonw5zP0",
            "Profil resmi ekleyin",
            1,
            2000,
        ),
        make_hist(
            "https://accounts.google.com.tr/accounts/SetSID?ssdc=1&continue=https://www.youtube.com",
            "Profil resmi ekleyin",
            1,
            3000,
        ),
        make_hist(
            "https://accounts.youtube.com/accounts/SetSID?ssdc=1&u=youtube",
            "Profil resmi ekleyin",
            1,
            4000,
        ),
        make_hist(
            "https://accounts.google.com/ServiceLogin?continue=https://www.youtube.com/signin",
            "Profil resmi ekleyin",
            1,
            5000,
        ),
        make_hist(
            "https://www.youtube.com/watch?v=dIRJonw5zP0",
            "YouTube - Rust Async Deep Dive",
            6,
            60_000,
        ),
        make_hist(
            "https://news.ycombinator.com/",
            "Hacker News",
            3,
            120_000,
        ),
        make_hist(
            "https://github.com/MuharremDidici/aether-browser",
            "MuharremDidici/aether-browser",
            12,
            5000,
        ),
    ];

    let yt = build_omnibox_suggestions_with_options(
        "youtube",
        "duckduckgo",
        &[],
        &[],
        &[],
        &history,
        true,
    );
    // Must surface clean root domain first and watch page cleanly, with ZERO OAuth/SetSID entries
    assert_eq!(yt[0].kind, "url");
    assert_eq!(yt[0].url, "https://www.youtube.com/");
    assert!(yt
        .iter()
        .any(|s| s.url == "https://www.youtube.com/watch?v=dIRJonw5zP0"));
    assert!(!yt.iter().any(|s| s.url.contains("SetSID")
        || s.url.contains("ServiceLogin")
        || s.url.contains("gds.google.com")));

    // Partial prefix `you` also synthesizes youtube.com root cleanly
    let partial =
        build_omnibox_suggestions_with_options("you", "duckduckgo", &[], &[], &[], &history, true);
    assert_eq!(partial[0].url, "https://www.youtube.com/");

    // Multi-token search beyond 6th entry must still match github.com/MuharremDidici/aether-browser
    let multi = build_omnibox_suggestions_with_options(
        "github aether",
        "duckduckgo",
        &[],
        &[],
        &[],
        &history,
        true,
    );
    assert!(multi
        .iter()
        .any(|s| s.url == "https://github.com/MuharremDidici/aether-browser"));
}

#[test]
fn hybrid_workspace_priority_boosts_active_and_respects_strict_isolation() {
    let now = now_millis();
    let make_ws_hist = |url: &str, title: &str, ws: &str, visits: u32| HistoryEntry {
        id: uuid::Uuid::new_v4().to_string(),
        url: url.into(),
        title: title.into(),
        favicon: None,
        visit_count: visits,
        last_visited_at: now.saturating_sub(2_000),
        workspace_id: Some(ws.into()),
    };

    let history = vec![
        make_ws_hist(
            "https://docs.work.example/api",
            "Docs Portal Work",
            "ws-work",
            1,
        ),
        make_ws_hist(
            "https://docs.personal.example/notes",
            "Docs Notes Personal",
            "ws-default",
            5,
        ),
        make_ws_hist(
            "https://docs.isolated.example/secret",
            "Docs Secret Vault",
            "ws-iso",
            10,
        ),
    ];

    let mut isolated = HashSet::new();
    isolated.insert("ws-iso".to_string());

    // 1. Non-isolated active workspace (ws-work) ranks its own history above ws-default,
    // still includes ws-default with workspace_id, and hides strictly isolated ws-iso.
    let ctx_hybrid = OmniboxWorkspaceContext {
        active_workspace_id: Some("ws-work"),
        strict_isolation: false,
        isolated_workspace_ids: isolated.clone(),
    };
    let hybrid = build_omnibox_suggestions_with_workspace(
        "docs",
        "duckduckgo",
        &[],
        &[],
        &[],
        &history,
        true,
        &ctx_hybrid,
    );
    let hist_items: Vec<&OmniboxSuggestion> =
        hybrid.iter().filter(|s| s.kind == "history").collect();
    assert_eq!(hist_items.len(), 2);
    assert_eq!(hist_items[0].url, "https://docs.work.example/api");
    assert_eq!(hist_items[0].workspace_id.as_deref(), Some("ws-work"));
    assert_eq!(hist_items[1].url, "https://docs.personal.example/notes");
    assert_eq!(hist_items[1].workspace_id.as_deref(), Some("ws-default"));
    assert!(!hybrid.iter().any(|s| s.url.contains("isolated.example")));

    // 2. Strictly isolated active workspace (ws-iso) sees ONLY its own history
    let ctx_strict = OmniboxWorkspaceContext {
        active_workspace_id: Some("ws-iso"),
        strict_isolation: true,
        isolated_workspace_ids: isolated,
    };
    let strict = build_omnibox_suggestions_with_workspace(
        "docs",
        "duckduckgo",
        &[],
        &[],
        &[],
        &history,
        true,
        &ctx_strict,
    );
    let strict_hist: Vec<&OmniboxSuggestion> =
        strict.iter().filter(|s| s.kind == "history").collect();
    assert_eq!(strict_hist.len(), 1);
    assert_eq!(strict_hist[0].url, "https://docs.isolated.example/secret");
}

#[test]
fn fast_url_slicer_matches_url_parse_semantics_across_5000_entries() {
    let fast = split_http_url_fast("https://www.Example.COM/Docs/Guide?q=rust#intro").unwrap();
    assert_eq!(fast.scheme, "https");
    assert_eq!(fast.host, "www.Example.COM");
    assert_eq!(fast.path, "/Docs/Guide");
    assert_eq!(fast.query, "q=rust");

    let root_no_slash = split_http_url_fast("http://news.ycombinator.com").unwrap();
    assert_eq!(root_no_slash.path, "/");
    assert_eq!(root_no_slash.query, "");

    // Ports / non-ASCII / custom schemes safely fall back to url::Url::parse
    assert!(split_http_url_fast("http://localhost:8080/api").is_none());
    assert!(split_http_url_fast("aether://settings").is_none());

    let now = now_millis();
    let mut history: Vec<HistoryEntry> = (0..5000)
        .map(|i| HistoryEntry {
            id: format!("h-{i}"),
            url: format!("https://site-{i}.example.org/articles/{i}"),
            title: format!("Article {i} Overview"),
            favicon: None,
            visit_count: 1,
            last_visited_at: now.saturating_sub((i as u64) * 1000),
            workspace_id: Some("ws-default".into()),
        })
        .collect();

    history.push(HistoryEntry {
        id: "target-port".into(),
        url: "http://localhost:5173/dashboard".into(),
        title: "Local Dev Dashboard".into(),
        favicon: None,
        visit_count: 8,
        last_visited_at: now,
        workspace_id: Some("ws-default".into()),
    });
    history.push(HistoryEntry {
        id: "target-rust".into(),
        url: "https://doc.rust-lang.org/book/ch04-00-understanding-ownership.html".into(),
        title: "Understanding Ownership - The Rust Book".into(),
        favicon: None,
        visit_count: 15,
        last_visited_at: now.saturating_sub(500),
        workspace_id: Some("ws-default".into()),
    });

    let rust_results = build_omnibox_suggestions_with_options(
        "rust ownership",
        "duckduckgo",
        &[],
        &[],
        &[],
        &history,
        true,
    );
    assert_eq!(rust_results[0].kind, "history");
    assert_eq!(
        rust_results[0].url,
        "https://doc.rust-lang.org/book/ch04-00-understanding-ownership.html"
    );

    let local_results = build_omnibox_suggestions_with_options(
        "localhost",
        "duckduckgo",
        &[],
        &[],
        &[],
        &history,
        true,
    );
    assert!(local_results
        .iter()
        .any(|s| s.url == "http://localhost:5173/"));
    assert!(local_results
        .iter()
        .any(|s| s.url == "http://localhost:5173/dashboard"));

    // Decimals & version numbers must resolve to search, never https://3.14
    assert_eq!(
        resolve_omnibox_input("3.14", "duckduckgo"),
        "https://duckduckgo.com/?q=3.14"
    );
    assert_eq!(
        resolve_omnibox_input("v2.1", "duckduckgo"),
        "https://duckduckgo.com/?q=v2.1"
    );
    assert_eq!(
        resolve_omnibox_input("hızlı tarayıcı", "duckduckgo"),
        "https://duckduckgo.com/?q=h%C4%B1zl%C4%B1+taray%C4%B1c%C4%B1"
    );
    assert_eq!(
        resolve_omnibox_input("türkiye.gov.tr", "duckduckgo"),
        "https://türkiye.gov.tr"
    );

    // Dangerous schemes and unsafe custom search templates must never pass through
    assert_eq!(
        resolve_omnibox_input("about:srcdoc", "duckduckgo"),
        "https://duckduckgo.com/?q=about%3Asrcdoc"
    );
    assert_eq!(
        resolve_omnibox_input("javascript:alert(1)", "duckduckgo"),
        "https://duckduckgo.com/?q=javascript%3Aalert%281%29"
    );
    assert_eq!(
        resolve_omnibox_input("https://example.com/\r\nX-Test", "duckduckgo"),
        "https://example.com/X-Test"
    );
    // URLs containing whitespace after control-char stripping fall back to search
    assert_eq!(
        resolve_omnibox_input("https://example.com/\r\nX-Test: 1", "duckduckgo"),
        "https://duckduckgo.com/?q=https%3A%2F%2Fexample.com%2FX-Test%3A+1"
    );
    let evil_custom = vec![CustomSearchEngine {
        id: "evil".into(),
        name: "Evil".into(),
        keyword: "evil".into(),
        search_url: "javascript:alert('{query}')".into(),
    }];
    assert_eq!(
        resolve_omnibox_input_with_custom("@evil test", "duckduckgo", &evil_custom),
        "https://duckduckgo.com/?q=%40evil+test"
    );
    assert_eq!(
        resolve_omnibox_input_with_custom("anything", "evil", &evil_custom),
        "https://duckduckgo.com/?q=anything"
    );
}

#[test]
fn case_insensitive_url_prefixes_and_utf8_safe_subdomain_stripping() {
    assert_eq!(strip_common_subdomains("WWW.Example.com"), "Example.com");
    assert_eq!(strip_common_subdomains("M.reddit.com"), "reddit.com");
    assert_eq!(strip_common_subdomains("MOBILE.twitter.com"), "twitter.com");
    assert_eq!(strip_common_subdomains("şeker.example"), "şeker.example");

    let suggestions =
        build_omnibox_suggestions("HTTPS://EXAMPLE.COM/docs", "duckduckgo", &[], &[], &[]);
    assert!(suggestions
        .iter()
        .any(|s| s.kind == "url" && s.url == "HTTPS://EXAMPLE.COM/docs"));

    assert!(contains_ci("🦀 Rust — Güncel Rehber", "rust"));

    // Bracketed IPv6 local and global inputs
    assert!(is_local_or_ip_input("[::1]"));
    assert!(is_local_or_ip_input("[::1]:8080/api"));
    assert!(is_local_or_ip_input("[2001:db8::1]"));
    assert!(is_local_or_ip_input("[2001:db8::1]:8443/app"));
    assert!(!is_local_or_ip_input("[2001:db8::1]:abc"));
    assert!(!is_local_or_ip_input("[not-ipv6]"));
    assert_eq!(
        resolve_omnibox_input("[2001:db8::1]:8443/app", "duckduckgo"),
        "http://[2001:db8::1]:8443/app"
    );

    // Whitespace in HTTP URLs rejected by is_safe_http_url
    assert!(!is_safe_http_url("https://example.com foo"));
    assert_eq!(
        resolve_omnibox_input("https://example.com foo", "duckduckgo"),
        "https://duckduckgo.com/?q=https%3A%2F%2Fexample.com+foo"
    );

    // Thousands commas only stripped for valid \d{1,3}(,\d{3})+ groups
    assert_eq!(evaluate_safe_math("1,000 + 2,500").as_deref(), Some("3500"));
    assert_eq!(
        evaluate_safe_math("= 1,234,567.5 * 2").as_deref(),
        Some("2469135")
    );
    assert_eq!(evaluate_safe_math("1,2 + 3"), None);
    assert_eq!(evaluate_safe_math("1234,567 + 1"), None);
    assert_eq!(evaluate_safe_math("1.234,567 + 1"), None);
    assert_eq!(evaluate_safe_math("= (1, 2)"), None);

    // Unicode / Turkish case-insensitive prefix & word-boundary matching
    assert!(starts_with_ci("İstanbul Rehberi", "ist"));
    assert!(starts_with_ci(
        "TÜRKİYE Portal",
        &fold_case_query("türkiye")
    ));
    assert!(contains_word_prefix_ci(
        "Merhaba Türkiye",
        &fold_case_query("türk")
    ));
    assert!(!contains_word_prefix_ci("börek", "rek"));
    let tr_history = vec![HistoryEntry {
        id: "tr-1".into(),
        url: "https://example.com.tr/istanbul".into(),
        title: "İstanbul Haberleri — Güncel".into(),
        favicon: None,
        visit_count: 5,
        last_visited_at: now_millis(),
        workspace_id: Some("ws-default".into()),
    }];
    let tr_res = build_omnibox_suggestions_with_options(
        "istanbul",
        "duckduckgo",
        &[],
        &[],
        &[],
        &tr_history,
        true,
    );
    assert!(tr_res
        .iter()
        .any(|s| s.url == "https://example.com.tr/istanbul"));
    let tr_upper_res = build_omnibox_suggestions_with_options(
        "İSTANBUL",
        "duckduckgo",
        &[],
        &[],
        &[],
        &tr_history,
        true,
    );
    assert!(tr_upper_res
        .iter()
        .any(|s| s.url == "https://example.com.tr/istanbul"));

    // Custom search engine without `{query}` placeholder appends encoded query cleanly
    let no_placeholder = vec![CustomSearchEngine {
        id: "kagi".into(),
        name: "Kagi".into(),
        keyword: "kg".into(),
        search_url: "https://kagi.com/search".into(),
    }];
    assert_eq!(
        resolve_omnibox_input_with_custom("!kg rust async", "duckduckgo", &no_placeholder),
        "https://kagi.com/search?q=rust+async"
    );
    assert_eq!(
        resolve_omnibox_input_with_custom("rust async", "kagi", &no_placeholder),
        "https://kagi.com/search?q=rust+async"
    );
}

#[test]
fn is_safe_http_url_rejects_hostless_urls_and_bounded_history_caps_suggestions() {
    assert!(!is_safe_http_url("http://"));
    assert!(!is_safe_http_url("https://"));
    assert!(!is_safe_http_url("https://:8080"));
    assert!(!is_safe_http_url("http://user@:8080"));
    assert!(is_safe_http_url("https://example.com"));
    assert!(is_safe_http_url("https://kagi.com/search?q={query}"));

    // Hostless `https://` input falls back to search rather than navigating to broken URL
    let resolved = resolve_omnibox_input("https://", "duckduckgo");
    assert!(resolved.starts_with("https://duckduckgo.com/?q="));

    // 200 history entries on a single host + other hosts -> bounded top-8 with 3-per-host cap
    let now = now_millis();
    let mut hist = Vec::new();
    for i in 0..200 {
        hist.push(HistoryEntry {
            id: format!("gh-{i}"),
            url: format!("https://github.com/org/repo-{i}"),
            title: format!("Alpha Repo {i}"),
            favicon: None,
            visit_count: 100 + i as u32,
            last_visited_at: now,
            workspace_id: Some("ws-default".into()),
        });
    }
    for i in 0..10 {
        hist.push(HistoryEntry {
            id: format!("docs-{i}"),
            url: format!("https://docs{i}.example.org/alpha"),
            title: format!("Alpha Docs {i}"),
            favicon: None,
            visit_count: 5,
            last_visited_at: now,
            workspace_id: Some("ws-default".into()),
        });
    }
    let suggs = build_omnibox_suggestions("alpha", "duckduckgo", &[], &[], &hist);
    assert_eq!(suggs.len(), 8);
    let gh_count = suggs
        .iter()
        .filter(|s| s.kind == "history" && s.url.contains("github.com"))
        .count();
    assert!(gh_count <= 3);
    let docs_count = suggs
        .iter()
        .filter(|s| s.kind == "history" && s.url.contains("example.org"))
        .count();
    assert!(docs_count >= 1);
}
