use std::fs;

use aether_core::models::ShieldConfig;

use crate::threat::{is_safe_local_file_url, is_valid_view_source_url};
use crate::updater::{self, FilterListStatus};
use crate::ShieldEngine;

#[test]
fn safe_browsing_and_idn_homograph_detection() {
    let shield = ShieldEngine::new(ShieldConfig::default());

    // Curated malware domain
    let malware = shield.check_main_frame_threat("https://paypal-account-limited-verify.xyz/");
    assert!(malware.is_some());

    // Cyrillic 'а' (U+0430) spoofing "apple.com" -> xn--pple-43d.com
    let mixed_script = shield.check_main_frame_threat("https://xn--pple-43d.com/login");
    assert!(mixed_script.is_some());
    assert_eq!(mixed_script.unwrap().kind, "homograph");

    // Pure Cyrillic "аррӏе.com" (xn--80ak6aa92e.com) detected via confusable skeleton
    let cyrillic_apple = shield.check_main_frame_threat("https://xn--80ak6aa92e.com/login");
    assert!(cyrillic_apple.is_some());
    assert_eq!(cyrillic_apple.unwrap().kind, "homograph");

    // Userinfo credential phishing
    let userinfo = shield.check_main_frame_threat("https://google.com@evil.example/login");
    assert!(userinfo.is_some());
    assert_eq!(userinfo.unwrap().kind, "phishing");

    // Normal legitimate domain passes cleanly
    assert!(shield
        .check_main_frame_threat("https://www.github.com/rust-lang")
        .is_none());
}

#[test]
fn strict_url_validation_and_tracking_param_stripping() {
    let mut shield = ShieldEngine::new(ShieldConfig::default());

    // Allowed protocols
    assert!(shield.is_url_allowed("https://example.com"));
    assert!(shield.is_url_allowed("http://localhost:8080"));
    assert!(shield.is_url_allowed("aether://newtab"));
    assert!(shield.is_url_allowed("about:blank"));
    assert!(shield.is_url_allowed("blob:https://example.com/uuid"));
    assert!(shield.is_url_allowed("BLOB:HTTPS://example.com/uuid"));

    // Blocked dangerous protocols
    assert!(!shield.is_url_allowed("javascript:alert(1)"));
    assert_eq!(shield.sanitize_url("tel:12345"), "about:blank");
    assert_eq!(shield.sanitize_url("jscript:80/evil"), "about:blank");
    assert!(!shield.is_url_allowed("file:///C:/Windows/win.ini"));
    assert!(!shield.is_url_allowed("vbscript:msgbox(1)"));
    assert!(!shield.is_url_allowed("ms-msdt:/id"));
    assert!(!shield.is_url_allowed("search-ms:query=test"));
    assert!(!shield.is_url_allowed("data:text/html,<script>alert(1)</script>"));
    assert!(!shield.is_url_allowed("data:image/svg+xml,<svg onload=alert(1)>"));
    assert!(!shield.is_url_allowed("about:srcdoc"));

    // view-source: only allowed when wrapping a valid single http(s):// URL
    assert!(is_valid_view_source_url(
        "view-source:https://example.com/page"
    ));
    assert!(shield.is_url_allowed("view-source:https://example.com/page"));
    assert!(shield.is_url_allowed("view-source:http://localhost:8080/"));
    assert!(!is_valid_view_source_url("view-source:javascript:alert(1)"));
    assert!(!is_valid_view_source_url(
        "view-source:file:///C:/Windows/win.ini"
    ));
    assert!(!is_valid_view_source_url(
        "view-source:data:text/html,<h1>x</h1>"
    ));
    assert!(!is_valid_view_source_url(
        "view-source:view-source:https://example.com"
    ));
    assert!(!shield.is_url_allowed("view-source:javascript:alert(1)"));
    assert!(!shield.is_url_allowed("view-source:view-source:https://example.com"));
    assert_eq!(
        shield.sanitize_url("view-source:javascript:alert(1)"),
        "about:blank"
    );

    // Local safe file URL helper allows viewable docs/images while is_url_allowed keeps file:// blocked
    assert!(is_safe_local_file_url("file:///C:/Users/demo/report.pdf"));
    assert!(is_safe_local_file_url("file:///C:/Users/demo/index.HTML"));
    assert!(is_safe_local_file_url("file:///C:/Users/demo/photo.webp"));
    assert!(is_safe_local_file_url("file:///C:/Users/demo/notes.txt"));
    assert!(!is_safe_local_file_url("file:///C:/Users/demo/evil.exe"));
    assert!(!is_safe_local_file_url(
        "file://smb-server/share/report.pdf"
    ));
    assert!(!is_safe_local_file_url(
        "file:///C:/Users/demo/../secret.txt"
    ));
    assert!(!is_safe_local_file_url(
        "file:///C:/Users/demo%2f..%2fsecret.txt"
    ));
    assert!(!is_safe_local_file_url(
        "file:///C:/Users/demo%5c..%5csecret.txt"
    ));
    assert!(!shield.is_url_allowed("file:///C:/Users/demo/report.pdf"));

    // Tracking param stripping returns accurate count and preserves OAuth / non-share params
    let oauth_url = "http://auth.example.org/authorize?client_id=abc&code=xyz&state=s1&utm_source=x&fbclid=1&si=abc&gclid=9";
    let (clean, stripped) = shield.sanitize_url_with_count(oauth_url);
    assert_eq!(stripped, 3);
    assert!(clean.starts_with("https://auth.example.org/authorize?"));
    assert!(clean.contains("code=xyz"));
    assert!(clean.contains("state=s1"));
    assert!(clean.contains("si=abc"));
    assert!(!clean.contains("utm_source"));
    assert!(!clean.contains("fbclid"));
    assert!(!clean.contains("gclid"));
    assert_eq!(shield.stats().tracking_params_stripped, 3);
    assert_eq!(shield.stats().https_upgrades, 1);

    // `?si=` is stripped on share hosts such as YouTube
    let yt_url = "https://www.youtube.com/watch?v=abc123&si=sharetoken&utm_source=yt";
    let (yt_clean, yt_stripped) = shield.sanitize_url_with_count(yt_url);
    assert_eq!(yt_stripped, 2);
    assert!(yt_clean.contains("v=abc123"));
    assert!(!yt_clean.contains("si="));
    assert!(!yt_clean.contains("utm_source"));
    assert_eq!(shield.stats().tracking_params_stripped, 5);
}

#[test]
fn site_security_info_does_not_fabricate_certificates() {
    let shield = ShieldEngine::new(ShieldConfig::default());
    let info = shield.site_security_info("https://example.com", None);
    assert!(info.is_https);
    assert!(info.certificate.is_none());
    assert_eq!(info.state, "secure");

    let bad_cert = aether_core::models::CertificateSummary {
        subject_name: "wrong.example".to_string(),
        issuer_name: "Untrusted Root".to_string(),
        valid_start: 1_700_000_000,
        valid_expiry: 1_710_000_000,
        fingerprint: "AA:BB".to_string(),
        protocol: Some("TLS 1.3".to_string()),
        is_verified: false,
        cert_error: Some("ERR_CERT_COMMON_NAME_INVALID".to_string()),
    };
    let warn_info =
        shield.site_security_info_with_cert("https://example.com", None, Some(bad_cert));
    assert_eq!(warn_info.state, "warning");
    assert!(warn_info.certificate.is_some());
}

#[test]
fn auth_and_challenge_endpoints_are_exempt_from_tracker_blocking() {
    let dir = std::env::temp_dir().join(format!(
        "aether-shield-auth-{}",
        aether_core::models::now_millis()
    ));
    fs::create_dir_all(&dir).unwrap();
    let privacy_rules = concat!(
        "||x.com/i/api/1.1/graphql/user_flow.json\n",
        "||x.com/i/api/1.1/graphql/app_context.json\n",
        "||api.x.com/1.1/onboarding/\n",
        "||arkoselabs.com/metrics/\n",
        "||accounts.google.com/gsi/log\n",
        "||doubleclick.net^\n",
    );
    fs::write(dir.join("easyprivacy.txt"), privacy_rules).unwrap();

    let mut shield = ShieldEngine::new(ShieldConfig::default());
    shield.load_cached_lists(&dir);

    let exempt_urls = [
        "https://x.com/i/api/1.1/graphql/user_flow.json",
        "https://x.com/i/api/1.1/graphql/app_context.json",
        "https://api.x.com/1.1/onboarding/task.json",
        "https://client-api.arkoselabs.com/metrics/event",
        "https://accounts.google.com/gsi/log",
    ];
    for url in exempt_urls {
        assert!(
            !shield
                .check_request_with_frame(url, "xhr", "https://x.com/i/flow/login", None, false)
                .blocked,
            "Expected auth/challenge endpoint to be exempt: {url}"
        );
    }

    assert!(
        shield
            .check_request_with_frame(
                "https://stats.doubleclick.net/collect",
                "xhr",
                "https://news.example.com/",
                None,
                false
            )
            .blocked
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn malware_blocks_well_known_and_cross_engine_exceptions_apply() {
    let cfg = ShieldConfig {
        custom_blocklist: vec!["@@||custom-untrusted-exempt.example/ok.js^".to_string()],
        ..Default::default()
    };
    let mut shield = ShieldEngine::new(cfg);
    shield.apply_categorized_rules(
        vec![
            updater::CategorizedRuleList {
                id: "easylist".to_string(),
                category: updater::FilterCategory::Ad,
                content: "@@||cross-exempt.example/ok.js^".to_string(),
                is_trusted: true,
            },
            updater::CategorizedRuleList {
                id: "urlhaus-malware".to_string(),
                category: updater::FilterCategory::Malware,
                content: "||test.malware.test^".to_string(),
                is_trusted: true,
            },
            updater::CategorizedRuleList {
                id: "easyprivacy".to_string(),
                category: updater::FilterCategory::Tracker,
                content: "||cross-exempt.example^\n||custom-untrusted-exempt.example^".to_string(),
                is_trusted: true,
            },
        ],
        vec![
            FilterListStatus {
                id: "easylist".to_string(),
                name: "EasyList".to_string(),
                rule_count: 1,
                last_updated: 0,
                enabled: true,
                etag: None,
                last_modified: None,
            },
            FilterListStatus {
                id: "urlhaus-malware".to_string(),
                name: "URLHaus Malware Domains".to_string(),
                rule_count: 1,
                last_updated: 0,
                enabled: true,
                etag: None,
                last_modified: None,
            },
            FilterListStatus {
                id: "easyprivacy".to_string(),
                name: "EasyPrivacy".to_string(),
                rule_count: 2,
                last_updated: 0,
                enabled: true,
                etag: None,
                last_modified: None,
            },
        ],
    );

    // Safe Browsing / malware engine must evaluate BEFORE `.well-known/` exemption
    let wk_res = shield.check_request_with_frame(
        "https://test.malware.test/.well-known/openid-configuration",
        "xhr",
        "https://news.example/",
        None,
        false,
    );
    assert!(wk_res.blocked);
    assert_eq!(wk_res.category.as_deref(), Some("malware"));

    // Non-exempt script under cross-exempt tracker domain is blocked;
    // official trusted `@@` rule in easylist (ad_engine) exempts `/ok.js` across tracker_engine.
    let blocked_tracker = shield.check_request_with_frame(
        "https://cross-exempt.example/track.js",
        "script",
        "https://news.example/",
        None,
        false,
    );
    assert!(blocked_tracker.blocked);

    let allowed = shield.check_request_with_frame(
        "https://cross-exempt.example/ok.js",
        "script",
        "https://news.example/",
        None,
        false,
    );
    assert!(!allowed.blocked);

    // Untrusted `custom_blocklist` `@@` rule must NOT exempt tracker_engine
    let still_blocked_by_tracker = shield.check_request_with_frame(
        "https://custom-untrusted-exempt.example/ok.js",
        "script",
        "https://news.example/",
        None,
        false,
    );
    assert!(still_blocked_by_tracker.blocked);

    // EasyList `@@` exception in custom_blocklist/ad_engine must NEVER bypass Safe Browsing malware rules
    let cfg_mal = ShieldConfig {
        custom_blocklist: vec!["@@||test.malware.test^".to_string()],
        ..Default::default()
    };
    let mut shield_mal = ShieldEngine::new(cfg_mal);
    shield_mal.apply_categorized_rules(
        vec![updater::CategorizedRuleList {
            id: "urlhaus-malware".to_string(),
            category: updater::FilterCategory::Malware,
            content: "||test.malware.test^".to_string(),
            is_trusted: true,
        }],
        vec![FilterListStatus {
            id: "urlhaus-malware".to_string(),
            name: "URLHaus Malware Domains".to_string(),
            rule_count: 1,
            last_updated: 0,
            enabled: true,
            etag: None,
            last_modified: None,
        }],
    );
    assert!(
        shield_mal
            .check_request_with_frame(
                "https://test.malware.test/payload.js",
                "script",
                "https://news.example/",
                None,
                false,
            )
            .blocked
    );
}

#[test]
fn rsec14_third_party_well_known_and_cdn_cgi_scripts_cannot_bypass_blocking() {
    let shield = ShieldEngine::new(ShieldConfig {
        custom_blocklist: vec![
            "||example.org/.well-known/evil.js^".to_string(),
            "||doubleclick.net^".to_string(),
        ],
        ..Default::default()
    });

    // Third-party ad/tracker script hiding under /.well-known/evil.js MUST be blocked
    assert!(
        shield
            .check_request_with_frame(
                "https://doubleclick.net/.well-known/evil.js",
                "script",
                "https://publisher.example.org/",
                None,
                false,
            )
            .blocked
    );
    // Third-party tracker under standard /.well-known/openid-configuration MUST be blocked
    assert!(
        shield
            .check_request_with_frame(
                "https://doubleclick.net/.well-known/openid-configuration",
                "script",
                "https://publisher.example.org/",
                None,
                false,
            )
            .blocked
    );
    assert!(
        shield
            .check_request_with_frame(
                "https://doubleclick.net/.well-known/openid-configuration",
                "xhr",
                "https://publisher.example.org/",
                None,
                false,
            )
            .blocked
    );
    // Non-standard first-party /.well-known/evil.js MUST NOT be exempt
    assert!(
        shield
            .check_request_with_frame(
                "https://example.org/.well-known/evil.js",
                "script",
                "https://example.org/",
                None,
                false,
            )
            .blocked
    );
    // Third-party /cdn-cgi/challenge-platform/ on non-Cloudflare host MUST be blocked
    assert!(
        shield
            .check_request_with_frame(
                "https://doubleclick.net/cdn-cgi/challenge-platform/ad.js",
                "script",
                "https://publisher.example.org/",
                None,
                false,
            )
            .blocked
    );
}

#[test]
fn rsec15_whitelist_does_not_disable_safe_browsing_or_cryptominer_protection() {
    let mut shield = ShieldEngine::new(ShieldConfig::default());
    assert!(shield.toggle_whitelist("publisher.example"));

    // Adblock whitelist allows third-party ads on the whitelisted site
    assert!(
        !shield
            .check_request_with_frame(
                "https://doubleclick.net/ad.js",
                "script",
                "https://publisher.example/article",
                None,
                false,
            )
            .blocked
    );

    // Adblock whitelist MUST NOT allow third-party malware subresources
    let malware = shield.check_request_with_frame(
        "https://malware-test.aether.invalid/payload.js",
        "script",
        "https://publisher.example/article",
        None,
        false,
    );
    assert!(malware.blocked);
    assert_eq!(malware.category.as_deref(), Some("malware"));
    assert!(malware.redirect_body.is_none());

    // Adblock whitelist MUST NOT allow third-party cryptominers while block_cryptominers=true
    let miner = shield.check_request_with_frame(
        "https://coinhive.com/lib/coinhive.min.js",
        "script",
        "https://publisher.example/article",
        None,
        false,
    );
    assert!(miner.blocked);
    assert_eq!(miner.category.as_deref(), Some("cryptominer"));

    // Main-frame navigation from whitelisted site to malware domain is blocked
    let nav = shield.check_request_with_frame(
        "https://malware-test.aether.invalid/",
        "document",
        "https://publisher.example/article",
        None,
        true,
    );
    assert!(nav.blocked);
    assert_eq!(nav.category.as_deref(), Some("malware"));

    // Respects safe_browsing=false and block_cryptominers=false toggles consistently
    let mut cfg = shield.config().clone();
    cfg.safe_browsing = false;
    shield.update_config(cfg.clone());
    assert!(
        !shield
            .check_request_with_frame(
                "https://malware-test.aether.invalid/payload.js",
                "script",
                "https://publisher.example/article",
                None,
                false,
            )
            .blocked
    );
    assert!(
        shield
            .check_request_with_frame(
                "https://coinhive.com/lib/coinhive.min.js",
                "script",
                "https://publisher.example/article",
                None,
                false,
            )
            .blocked
    );

    cfg.block_cryptominers = false;
    shield.update_config(cfg);
    assert!(
        !shield
            .check_request_with_frame(
                "https://coinhive.com/lib/coinhive.min.js",
                "script",
                "https://publisher.example/article",
                None,
                false,
            )
            .blocked
    );
}

#[test]
fn whitelisted_main_frame_still_runs_malware_and_threat_checks() {
    let mut shield = ShieldEngine::new(ShieldConfig::default());
    assert!(shield.toggle_whitelist("malware-test.aether.invalid"));
    assert!(shield.toggle_whitelist("google.com"));

    // check_main_frame_threat must NOT bypass Safe Browsing / phishing / homograph checks
    let threat_malware = shield.check_main_frame_threat("https://malware-test.aether.invalid/");
    assert!(threat_malware.is_some());
    assert_eq!(threat_malware.unwrap().kind, "malware");

    let threat_phish = shield.check_main_frame_threat("https://google.com@evil.example/");
    assert!(threat_phish.is_some());
    assert_eq!(threat_phish.unwrap().kind, "phishing");

    // check_request_with_frame on main frame must NOT skip malware check even when whitelisted
    let nav = shield.check_request_with_frame(
        "https://malware-test.aether.invalid/",
        "document",
        "https://malware-test.aether.invalid/",
        None,
        true,
    );
    assert!(nav.blocked);
    assert_eq!(nav.category.as_deref(), Some("malware"));
}
