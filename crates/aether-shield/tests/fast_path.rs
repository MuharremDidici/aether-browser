use std::time::Instant;

use aether_core::models::{ShieldConfig, SiteShieldOverride};
use aether_shield::ShieldEngine;

#[test]
fn single_pass_fast_path_matches_standard_decisions_across_all_categories() {
    let mut cfg = ShieldConfig::default();
    cfg.custom_whitelist.push("whitelisted.example".to_string());
    let mut engine = ShieldEngine::new(cfg);

    let mut strict = SiteShieldOverride::for_host("strict.example");
    strict.block_scripts = true;
    engine.set_site_override(strict);

    let cases = [
        // Ads
        (
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "script",
            "https://news.example.org/article",
            false,
            true,
            Some("ad"),
        ),
        // Subframe ad (`resource_type = "document"` with `is_main_frame = false`)
        (
            "https://googleads.g.doubleclick.net/pagead/ads?client=ca-pub-123",
            "document",
            "https://news.example.org/",
            false,
            true,
            Some("ad"),
        ),
        // Trackers
        (
            "https://www.google-analytics.com/g/collect?v=2",
            "ping",
            "https://news.example.org/",
            false,
            true,
            Some("tracker"),
        ),
        // WebSocket ad/tracker
        (
            "wss://doubleclick.net/ws",
            "websocket",
            "https://news.example.org/",
            false,
            true,
            Some("ad"),
        ),
        // Cookie CMP
        (
            "https://cdn.cookielaw.org/scripttemplates/otSDKStub.js",
            "script",
            "https://news.example.org/",
            false,
            true,
            Some("cookie"),
        ),
        // Cryptominer even on whitelisted site
        (
            "https://coinhive.com/lib/coinhive.min.js",
            "script",
            "https://whitelisted.example/page",
            false,
            true,
            Some("cryptominer"),
        ),
        // Malware main frame
        (
            "https://malware-test.aether.invalid/",
            "document",
            "https://malware-test.aether.invalid/",
            true,
            true,
            Some("malware"),
        ),
        // Ad allowed on whitelisted site
        (
            "https://doubleclick.net/ad.js",
            "script",
            "https://sub.whitelisted.example/page",
            false,
            false,
            None,
        ),
        // First-party .well-known allowed
        (
            "https://example.org/.well-known/openid-configuration",
            "xhr",
            "https://example.org/",
            false,
            false,
            None,
        ),
        // Per-site block_scripts override
        (
            "https://strict.example/app.js",
            "script",
            "https://strict.example/",
            false,
            true,
            Some("script"),
        ),
        // Uppercase scheme + mixed case host fallback
        (
            "HTTPS://DoubleClick.NET/ad.js",
            "script",
            "HTTPS://News.Example.ORG/",
            false,
            true,
            Some("ad"),
        ),
        // Trailing dot host
        (
            "https://doubleclick.net./ad.js",
            "script",
            "https://news.example.org/",
            false,
            true,
            Some("ad"),
        ),
        // Localhost / obfuscated loopback allowed
        (
            "http://0177.0.0.1:8080/ad.js",
            "script",
            "https://news.example.org/",
            false,
            false,
            None,
        ),
        (
            "http://[::1]:3000/ad.js",
            "script",
            "https://news.example.org/",
            false,
            false,
            None,
        ),
        // Non-network scheme allowed
        (
            "aether://newtab",
            "document",
            "about:blank",
            true,
            false,
            None,
        ),
        // Legitimate same-site subresource allowed
        (
            "https://cdn.example.org/assets/app.js",
            "script",
            "https://www.example.org/index.html",
            false,
            false,
            None,
        ),
        // Legitimate same-registrable-domain multi-level ccTLD (.co.uk)
        (
            "https://static.bbc.co.uk/app.js",
            "script",
            "https://www.bbc.co.uk/news",
            false,
            false,
            None,
        ),
    ];

    for (url, rtype, source, is_main_frame, expected_blocked, expected_cat) in cases {
        let fast = engine.evaluate_network_request_fast(
            url,
            rtype,
            source,
            Some("tab-fast"),
            is_main_frame,
        );
        let compat =
            engine.check_request_with_frame(url, rtype, source, Some("tab-compat"), is_main_frame);
        assert_eq!(
            fast.blocked, expected_blocked,
            "unexpected block result for {url}"
        );
        assert_eq!(
            fast.category.as_deref(),
            expected_cat,
            "unexpected category for {url}"
        );
        assert_eq!(fast.blocked, compat.blocked);
        assert_eq!(fast.category, compat.category);
        assert_eq!(fast.rule, compat.rule);
    }
}

#[test]
fn single_pass_fast_path_throughput_benchmark() {
    let engine = ShieldEngine::new(ShieldConfig::default());
    let samples = [
        (
            "https://cdn.example.com/static/bundle.js",
            "script",
            "https://www.example.com/home",
        ),
        (
            "https://images.example.co.uk/hero.webp",
            "image",
            "https://www.example.co.uk/article",
        ),
        (
            "https://api.github.com/repos/rust-lang/rust",
            "xhr",
            "https://github.com/rust-lang/rust",
        ),
        (
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "script",
            "https://news.example.org/",
        ),
        (
            "https://www.google-analytics.com/analytics.js",
            "script",
            "https://news.example.org/",
        ),
    ];

    let iterations = 1_000;
    let start = Instant::now();
    let mut blocked_hits = 0usize;
    for _ in 0..iterations {
        for (url, rtype, src) in samples {
            if engine
                .evaluate_network_request_fast(url, rtype, src, None, false)
                .blocked
            {
                blocked_hits += 1;
            }
        }
    }
    let elapsed = start.elapsed();
    assert_eq!(blocked_hits, iterations * 2);
    // 5,000 full single-pass evaluations should comfortably complete well within 5s even on debug builds.
    assert!(
        elapsed.as_secs_f64() < 5.0,
        "fast-path benchmark too slow: 5,000 requests took {elapsed:?}"
    );
}
