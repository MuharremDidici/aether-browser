//! Unit tests for forgetful domain matching, origin-burn planning, and partition wipe queues.

use super::burns::{
    complete_pending_origin_burn, consume_partition_wipe, enqueue_pending_origin_burns,
    load_pending_origin_burns, partition_profile_dir, pending_origin_burns_for_partition,
    queue_partition_wipe, safely_remove_unmounted_partition_files, sanitize_partition_dir,
    PendingOriginBurn, PendingPartitionWipe,
};
use super::domain::{
    collect_origins_to_burn_for_tabs, is_url_forgetful, select_burn_webview_tab_id,
    should_burn_domain_for_tabs,
};
use aether_core::models::Tab;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

fn dummy_tab(id: &str, ws: &str, url: &str, is_private: bool) -> Tab {
    Tab {
        id: id.to_string(),
        url: url.to_string(),
        title: id.to_string(),
        favicon: String::new(),
        is_loading: false,
        can_go_back: false,
        can_go_forward: false,
        is_pinned: false,
        is_muted: false,
        is_audible: false,
        is_hibernated: false,
        group_id: None,
        workspace_id: ws.to_string(),
        memory_kb: 0,
        cpu_percent: 0.0,
        last_active_at: 1000,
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
        last_touched_at: 1000,
    }
}

#[test]
fn should_burn_domain_on_leave_and_collect_origins_respects_other_tabs() {
    let t1 = dummy_tab("t1", "ws-default", "https://bank.example/account", false);
    let t2 = dummy_tab("t2", "ws-default", "https://bank.example/transfer", false);
    let t3 = dummy_tab(
        "t3",
        "ws-default",
        "https://sub.news.example/article",
        false,
    );
    let t4 = dummy_tab("t4-priv", "ws-private", "https://news.example/home", true);

    let tabs = vec![t1, t2, t3, t4];
    let forgetful = vec!["bank.example".to_string(), "news.example".to_string()];

    assert!(!should_burn_domain_for_tabs(
        &tabs,
        &forgetful,
        "bank.example",
        "t1"
    ));
    assert!(should_burn_domain_for_tabs(
        &tabs,
        &forgetful,
        "sub.news.example",
        "t3"
    ));
    assert!(!should_burn_domain_for_tabs(
        &tabs,
        &forgetful,
        "docs.example",
        "t1"
    ));

    let origins_partial =
        collect_origins_to_burn_for_tabs(&tabs, &forgetful, &["t1".into(), "t3".into()]);
    assert_eq!(
        origins_partial,
        vec!["https://sub.news.example".to_string()]
    );

    let origins_both =
        collect_origins_to_burn_for_tabs(&tabs, &forgetful, &["t1".into(), "t2".into()]);
    assert_eq!(origins_both, vec!["https://bank.example".to_string()]);
}

#[test]
fn registrable_domain_overlap_prevents_wiping_root_while_sibling_subdomain_open() {
    let a = dummy_tab("t-a", "ws-default", "https://a.example.com/1", false);
    let b = dummy_tab("t-b", "ws-default", "https://b.example.com/2", false);
    let gh_a = dummy_tab("t-gha", "ws-default", "https://alice.github.io/", false);
    let gh_b = dummy_tab("t-ghb", "ws-default", "https://bob.github.io/", false);

    let tabs = vec![a, b, gh_a, gh_b];
    let forgetful = vec![
        "example.com".to_string(),
        "alice.github.io".to_string(),
        "bob.github.io".to_string(),
    ];

    // Closing a.example.com while b.example.com is open MUST NOT burn!
    assert!(!should_burn_domain_for_tabs(
        &tabs,
        &forgetful,
        "a.example.com",
        "t-a"
    ));
    assert!(collect_origins_to_burn_for_tabs(&tabs, &forgetful, &["t-a".into()]).is_empty());

    // Closing BOTH a.example.com and b.example.com burns both!
    let both = collect_origins_to_burn_for_tabs(&tabs, &forgetful, &["t-a".into(), "t-b".into()]);
    assert_eq!(
        both,
        vec![
            "https://a.example.com".to_string(),
            "https://b.example.com".to_string(),
        ]
    );

    // Multi-tenant public suffix: closing alice.github.io DOES burn even while bob.github.io is open!
    assert!(should_burn_domain_for_tabs(
        &tabs,
        &forgetful,
        "alice.github.io",
        "t-gha"
    ));
    assert_eq!(
        collect_origins_to_burn_for_tabs(&tabs, &forgetful, &["t-gha".into()]),
        vec!["https://alice.github.io".to_string()]
    );
}

#[test]
fn select_burn_webview_tab_id_never_falls_back_across_workspaces() {
    let t_def = dummy_tab("t-def", "ws-default", "https://other.example/", false);
    let t_work_close = dummy_tab("t-work-1", "ws-work", "https://bank.example/", false);
    let t_work_surv = dummy_tab("t-work-2", "ws-work", "https://docs.example/", false);

    let tabs = vec![t_def, t_work_close, t_work_surv];
    let mut mounted = HashSet::new();
    mounted.insert("t-def");
    mounted.insert("t-work-1");

    let mut closing = HashSet::new();
    closing.insert("t-work-1");

    // ws-work has no surviving mounted tab (t-work-2 isn't mounted), so it picks closing t-work-1
    assert_eq!(
        select_burn_webview_tab_id(&tabs, &mounted, "ws-work", "t-work-1", &closing),
        Some(("t-work-1", true))
    );

    // When ws-work has NO mounted tabs at all, it MUST return None instead of falling back to t-def!
    mounted.remove("t-work-1");
    assert_eq!(
        select_burn_webview_tab_id(&tabs, &mounted, "ws-work", "t-work-1", &closing),
        None
    );

    // When t-work-2 IS mounted, surviving t-work-2 is preferred over closing t-work-1
    mounted.insert("t-work-1");
    mounted.insert("t-work-2");
    assert_eq!(
        select_burn_webview_tab_id(&tabs, &mounted, "ws-work", "t-work-1", &closing),
        Some(("t-work-2", false))
    );
}

#[test]
fn pending_origin_burn_queue_persists_dedups_and_completes() {
    let root = std::env::temp_dir().join(format!("aether-burn-q-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();

    let items = vec![
        PendingOriginBurn {
            partition: "persist:work".into(),
            origin: "https://bank.example".into(),
        },
        PendingOriginBurn {
            partition: "persist:work".into(),
            origin: "https://bank.example".into(),
        },
        PendingOriginBurn {
            partition: "persist:personal".into(),
            origin: "https://news.example".into(),
        },
    ];
    enqueue_pending_origin_burns(&root, &items);
    assert_eq!(load_pending_origin_burns(&root).len(), 2);
    assert_eq!(
        pending_origin_burns_for_partition(&root, "persist:work").len(),
        1
    );

    complete_pending_origin_burn(&root, "persist:work", "https://bank.example");
    assert!(pending_origin_burns_for_partition(&root, "persist:work").is_empty());
    assert_eq!(load_pending_origin_burns(&root).len(), 1);

    complete_pending_origin_burn(&root, "persist:personal", "https://news.example");
    assert!(load_pending_origin_burns(&root).is_empty());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn pending_partition_wipe_queues_merges_and_consumes_cleanly() {
    let mut pending: HashMap<String, PendingPartitionWipe> = HashMap::new();

    // Empty wipe is ignored
    queue_partition_wipe(
        &mut pending,
        "persist:ws-work",
        PendingPartitionWipe::granular(false, false, false, Some(3_600_000)),
    );
    assert!(pending.is_empty());

    // First granular wipe (cookies only, last hour)
    queue_partition_wipe(
        &mut pending,
        "persist:ws-work",
        PendingPartitionWipe::granular(true, false, false, Some(3_600_000)),
    );
    assert_eq!(
        pending.get("persist:ws-work"),
        Some(&PendingPartitionWipe {
            cookies: true,
            cache: false,
            local_storage: false,
            range_ms: Some(3_600_000),
            full_burn: false,
        })
    );

    // Second granular wipe widens flags and time range (24h)
    queue_partition_wipe(
        &mut pending,
        "persist:ws-work",
        PendingPartitionWipe::granular(false, true, true, Some(86_400_000)),
    );
    assert_eq!(
        pending.get("persist:ws-work"),
        Some(&PendingPartitionWipe {
            cookies: true,
            cache: true,
            local_storage: true,
            range_ms: Some(86_400_000),
            full_burn: false,
        })
    );

    // Third wipe with None (all time) widens range to None
    queue_partition_wipe(
        &mut pending,
        "persist:ws-work",
        PendingPartitionWipe::granular(false, true, false, None),
    );
    assert_eq!(pending.get("persist:ws-work").unwrap().range_ms, None);

    // Full burn dominates granular wipes
    queue_partition_wipe(
        &mut pending,
        "persist:ws-work",
        PendingPartitionWipe::full(),
    );
    assert_eq!(
        pending.get("persist:ws-work"),
        Some(&PendingPartitionWipe::full())
    );

    // Consume removes and returns once
    let consumed = consume_partition_wipe(&mut pending, "persist:ws-work");
    assert_eq!(consumed, Some(PendingPartitionWipe::full()));
    assert_eq!(
        consume_partition_wipe(&mut pending, "persist:ws-work"),
        None
    );
}

#[test]
fn safely_remove_unmounted_partition_files_clears_expanded_chromium_artifacts() {
    let root = std::env::temp_dir().join(format!("aether-wipe-test-{}", Uuid::new_v4()));
    let prof = partition_profile_dir(&root, "persist:ws-work");
    let default = prof.join("EBWebView").join("Default");
    let cache_dir = default.join("Cache");
    let ls_dir = default.join("Local Storage");
    let cookies_file = default.join("Cookies");
    let prefs_file = default.join("Preferences");

    let extra_dirs = [
        "WebStorage",
        "File System",
        "Databases",
        "blob_storage",
        "Sessions",
        "AutofillStrikeDatabase",
    ];
    let extra_files = [
        "SharedStorage",
        "DIPS",
        "Trust Tokens",
        "Login Data",
        "Top Sites",
        "TransportSecurity",
    ];

    std::fs::create_dir_all(&cache_dir).unwrap();
    std::fs::create_dir_all(&ls_dir).unwrap();
    std::fs::write(cache_dir.join("data_0"), b"cached").unwrap();
    std::fs::write(ls_dir.join("000003.log"), b"storage").unwrap();
    std::fs::write(&cookies_file, b"sqlite").unwrap();
    std::fs::write(&prefs_file, b"{}").unwrap();
    for d in &extra_dirs {
        let p = default.join(d);
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join("item"), b"x").unwrap();
    }
    for f in &extra_files {
        std::fs::write(default.join(f), b"x").unwrap();
    }

    let unrelated_marker = default.join("AetherKeepMarker");
    std::fs::write(&unrelated_marker, b"keep").unwrap();

    safely_remove_unmounted_partition_files(&prof);

    assert!(!cache_dir.exists());
    assert!(!ls_dir.exists());
    assert!(!cookies_file.exists());
    assert!(!prefs_file.exists());
    for d in &extra_dirs {
        assert!(!default.join(d).exists(), "expected {d} to be removed");
    }
    for f in &extra_files {
        assert!(!default.join(f).exists(), "expected {f} to be removed");
    }
    assert!(unrelated_marker.exists());

    // Collision-free partition directory encoding distinguishes ':', '/', '_', and '~'.
    let a = sanitize_partition_dir("persist:a/b");
    let b = sanitize_partition_dir("persist_a_b");
    let c = sanitize_partition_dir("persist:a_b");
    let d = sanitize_partition_dir("persist:hrome");
    assert_ne!(a, b);
    assert_ne!(a, c);
    assert_ne!(b, c);
    assert_ne!(d, "persist_chrome");
    assert_eq!(
        partition_profile_dir(&root, "persist:chrome"),
        root.join("Profiles").join("persist_chrome")
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn is_url_forgetful_matches_root_and_subdomains() {
    let domains = vec!["instagram.com".to_string(), "Bank.Example".to_string()];
    assert!(is_url_forgetful("https://instagram.com/", &domains));
    assert!(is_url_forgetful(
        "https://www.instagram.com/accounts/login/",
        &domains
    ));
    assert!(is_url_forgetful("https://l.instagram.com/?u=1", &domains));
    assert!(is_url_forgetful("http://app.bank.example/home", &domains));
    assert!(!is_url_forgetful("https://notinstagram.com/", &domains));
    assert!(!is_url_forgetful("aether://history", &domains));
    assert!(!is_url_forgetful("https://www.instagram.com/", &[]));
}
