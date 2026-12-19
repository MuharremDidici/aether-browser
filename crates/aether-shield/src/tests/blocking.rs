use std::time::Instant;

use aether_core::models::{ShieldConfig, SiteShieldOverride};

use crate::engine::MAX_PER_ORIGIN_BLOCKED_ENTRIES;
use crate::snapshot::SNAPSHOT_MAGIC;
use crate::ShieldEngine;

#[test]
fn multi_category_toggles_and_iframe_blocking() {
    let mut shield = ShieldEngine::new(ShieldConfig::default());

    // Third-party ad iframe (`is_main_frame = false`, resource_type = "document") MUST be blocked!
    let iframe_ad = shield.check_request_with_frame(
        "https://googleads.g.doubleclick.net/pagead/ads?client=ca-pub-123",
        "document",
        "https://news.example.org/",
        Some("t1"),
        false,
    );
    assert!(iframe_ad.blocked);
    assert_eq!(iframe_ad.category.as_deref(), Some("ad"));
    assert_eq!(
        iframe_ad.redirect_mime.as_deref(),
        Some("text/html; charset=utf-8")
    );

    // Main-frame navigation to tracker/ad host is NOT blocked (only malware blocks main_frame)
    let main_tracker = shield.check_request_with_frame(
        "https://analytics.google.com/analytics/web/",
        "document",
        "https://analytics.google.com/",
        None,
        true,
    );
    assert!(!main_tracker.blocked);

    // Main-frame malware IS blocked without surrogate
    let main_malware = shield.check_request_with_frame(
        "https://malware-test.aether.invalid/",
        "document",
        "https://malware-test.aether.invalid/",
        None,
        true,
    );
    assert!(main_malware.blocked);
    assert_eq!(main_malware.category.as_deref(), Some("malware"));
    assert!(main_malware.redirect_body.is_none());

    // Cookie consent CMP blocked and counted in cookie_banners_blocked
    let cmp = shield.check_request_with_frame(
        "https://cdn.cookielaw.org/scripttemplates/otSDKStub.js",
        "script",
        "https://news.example.org/",
        Some("t1"),
        false,
    );
    assert!(cmp.blocked);
    assert_eq!(cmp.category.as_deref(), Some("cookie"));
    assert!(shield.stats().cookie_banners_blocked >= 1);

    // Disabling block_trackers allows trackers while still blocking ads
    let mut cfg = shield.config().clone();
    cfg.block_trackers = false;
    shield.update_config(cfg);
    assert!(
        !shield
            .should_block(
                "https://www.google-analytics.com/g/collect?v=2",
                "ping",
                "https://news.example.org/",
                None,
            )
            .blocked
    );
    assert!(
        shield
            .should_block(
                "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
                "script",
                "https://news.example.org/",
                None,
            )
            .blocked
    );
}

#[test]
fn redirect_surrogates_prevent_breakage_on_blocked_scripts_and_images() {
    let shield = ShieldEngine::new(ShieldConfig::default());

    let adsby = shield.should_block(
        "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
        "script",
        "https://publisher.example.org/",
        None,
    );
    assert!(adsby.blocked);
    assert_eq!(
        adsby.redirect_mime.as_deref(),
        Some("application/javascript; charset=utf-8")
    );
    assert!(adsby
        .redirect_body
        .as_deref()
        .unwrap_or("")
        .contains("adsbygoogle"));

    let pixel = shield.should_block(
        "https://doubleclick.net/pixel.gif",
        "image",
        "https://publisher.example.org/",
        None,
    );
    assert!(pixel.blocked);
    assert_eq!(pixel.redirect_mime.as_deref(), Some("image/gif"));
    assert!(pixel.redirect_is_base64);
    let gif_bytes = pixel.redirect_bytes().unwrap();
    assert!(gif_bytes.starts_with(b"GIF89a"));
}

#[test]
fn path_only_well_known_exemption_blocks_query_string_bypass() {
    let shield = ShieldEngine::new(ShieldConfig::default());

    // Legitimate path-prefix .well-known allowed
    assert!(
        !shield
            .should_block(
                "https://example.org/.well-known/openid-configuration",
                "xhr",
                "https://example.org/",
                None,
            )
            .blocked
    );
    // Legitimate Turnstile challenge path allowed
    assert!(
        !shield
            .should_block(
                "https://example.org/cdn-cgi/challenge-platform/h/b/orchestrate/chl_page/v1",
                "script",
                "https://example.org/",
                None,
            )
            .blocked
    );

    // Query-string bypass attempt MUST still be blocked!
    assert!(
        shield
            .should_block(
                "https://doubleclick.net/ad.js?bypass=/.well-known/",
                "script",
                "https://publisher.example.org/",
                None,
            )
            .blocked
    );
    assert!(
        shield
            .should_block(
                "https://doubleclick.net/ad.js?x=/cdn-cgi/",
                "script",
                "https://publisher.example.org/",
                None,
            )
            .blocked
    );
}

#[test]
fn binary_engine_snapshot_roundtrip_is_fast_and_preserves_blocking() {
    let shield = ShieldEngine::new(ShieldConfig::default());
    let snapshot = shield.serialize_engine_snapshot();
    assert!(snapshot.starts_with(SNAPSHOT_MAGIC));

    let mut restored = ShieldEngine::new(ShieldConfig::default());
    let start = Instant::now();
    restored.load_engine_snapshot(&snapshot).unwrap();
    let elapsed = start.elapsed();
    assert!(elapsed.as_millis() < 250, "Snapshot load took {elapsed:?}");

    assert!(
        restored
            .should_block(
                "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
                "script",
                "https://example.org/",
                None,
            )
            .blocked
    );
    assert!(restored
        .check_main_frame_threat("https://malware-test.aether.invalid/")
        .is_some());
}

#[test]
fn site_overrides_and_normalized_whitelist_work_accurately() {
    let mut shield = ShieldEngine::new(ShieldConfig::default());

    // Normalized whitelist prevents duplicates
    assert!(shield.toggle_whitelist("https://Example.COM/page"));
    assert!(shield.is_whitelisted("example.com"));
    assert!(!shield.toggle_whitelist("example.com"));
    assert!(!shield.is_whitelisted("https://example.com"));

    // Per-site override: disable ads blocking on one host, block all scripts on another
    let mut relaxed = SiteShieldOverride::for_host("https://relaxed.example.org");
    relaxed.block_ads = false;
    shield.set_site_override(relaxed);
    assert!(
        !shield
            .should_block(
                "https://doubleclick.net/ad.js",
                "script",
                "https://relaxed.example.org/article",
                None,
            )
            .blocked
    );

    let mut strict = SiteShieldOverride::for_host("strict.example.org");
    strict.block_scripts = true;
    shield.set_site_override(strict);
    let script_dec = shield.should_block(
        "https://strict.example.org/app.js",
        "script",
        "https://strict.example.org/",
        None,
    );
    assert!(script_dec.blocked);
    assert_eq!(script_dec.category.as_deref(), Some("script"));
}

#[test]
fn prune_tab_removes_closed_tab_and_per_origin_blocked_is_bounded() {
    let mut shield = ShieldEngine::new(ShieldConfig::default());

    shield.record_block("ad", Some("tab-1"), "alpha.example", false);
    shield.record_block("ad", Some("tab-2"), "beta.example", false);
    assert_eq!(shield.stats().per_tab_blocked.get("tab-1"), Some(&1));
    assert_eq!(shield.stats().per_tab_blocked.get("tab-2"), Some(&1));

    shield.prune_tab("tab-1");
    assert!(!shield.stats().per_tab_blocked.contains_key("tab-1"));
    assert_eq!(shield.stats().per_tab_blocked.get("tab-2"), Some(&1));
    // Pruning an already-absent tab is a no-op
    shield.prune_tab("tab-missing");

    // Record a hot origin with many hits, then exceed MAX_PER_ORIGIN_BLOCKED_ENTRIES
    for _ in 0..25 {
        shield.record_block("ad", None, "frequent.example", false);
    }
    for i in 0..(MAX_PER_ORIGIN_BLOCKED_ENTRIES + 450) {
        let origin = format!("origin-{i}.example");
        shield.record_block("tracker", None, &origin, false);
    }

    let detail = shield.detail_stats.lock().unwrap();
    assert!(detail.per_origin_blocked.len() <= MAX_PER_ORIGIN_BLOCKED_ENTRIES);
    assert_eq!(
        detail
            .per_origin_blocked
            .get("frequent.example")
            .map(|e| e.count),
        Some(25),
        "High-hit origin should be retained over 1-hit entries"
    );
    assert!(
        detail.per_origin_blocked.contains_key(&format!(
            "origin-{}.example",
            MAX_PER_ORIGIN_BLOCKED_ENTRIES + 449
        )),
        "Most recent origin should be present"
    );
}

#[test]
fn shared_read_only_check_request_is_thread_safe_and_updates_atomic_stats() {
    let shield = ShieldEngine::new(ShieldConfig::default());
    std::thread::scope(|s| {
        for idx in 0..4 {
            let sh = &shield;
            s.spawn(move || {
                for _ in 0..10 {
                    let allowed = sh.should_block(
                        "https://example.com/app.js",
                        "script",
                        "https://example.com/",
                        Some("tab-allow"),
                    );
                    assert!(!allowed.blocked);
                    let blocked = sh.check_request_with_frame(
                        "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
                        "script",
                        "https://news.example.com/",
                        Some(&format!("tab-{idx}")),
                        false,
                    );
                    assert!(blocked.blocked);
                }
            });
        }
    });
    let stats = shield.stats();
    assert_eq!(stats.total_blocked, 40);
    assert_eq!(stats.ad_block_count, 40);
    assert_eq!(stats.per_tab_blocked.len(), 4);
}

#[test]
fn update_config_skips_rebuilds_when_blocklist_and_scripts_are_unchanged() {
    let mut shield = ShieldEngine::new(ShieldConfig::default());
    let initial_ptr = shield.cached_wildcard_cosmetic_script.as_ptr();
    let initial_len = shield.cached_wildcard_cosmetic_script.len();
    assert!(
        shield
            .check_request_with_frame(
                "https://www.google-analytics.com/analytics.js",
                "script",
                "https://news.example/",
                None,
                false,
            )
            .blocked
    );

    // Toggle only tracker blocking: neither custom_blocklist nor script flags changed.
    let mut next = shield.config().clone();
    next.block_trackers = false;
    shield.update_config(next.clone());
    assert_eq!(shield.cached_wildcard_cosmetic_script.as_ptr(), initial_ptr);
    assert_eq!(shield.cached_wildcard_cosmetic_script.len(), initial_len);
    assert!(
        !shield
            .check_request_with_frame(
                "https://www.google-analytics.com/analytics.js",
                "script",
                "https://news.example/",
                None,
                false,
            )
            .blocked
    );

    // Adding a custom blocklist rule triggers engine recompilation and takes effect.
    next.custom_blocklist = vec!["||custom-blocked-only.example^".to_string()];
    shield.update_config(next);
    assert!(
        shield
            .check_request_with_frame(
                "https://custom-blocked-only.example/banner.js",
                "script",
                "https://news.example/",
                None,
                false,
            )
            .blocked
    );
}

#[test]
fn new_empty_restores_snapshot_without_precompile() {
    let source = ShieldEngine::new(ShieldConfig::default());
    let expected_rules = source.filter_lists_status().0;
    let snapshot_bytes = source.serialize_engine_snapshot();

    let mut restored = ShieldEngine::new_empty(ShieldConfig::default());
    assert_eq!(restored.filter_lists_status().0, 0);
    restored
        .load_engine_snapshot(&snapshot_bytes)
        .expect("snapshot loads into new_empty engine");

    assert_eq!(restored.filter_lists_status().0, expected_rules);
    assert!(
        restored
            .check_request_with_frame(
                "https://doubleclick.net/ad.js",
                "script",
                "https://news.example/",
                None,
                false,
            )
            .blocked
    );
    assert!(restored
        .cosmetic_script("*")
        .contains("globalPrivacyControl"));
    assert!(!restored.cached_anti_fp_script.contains("__aether"));
}
