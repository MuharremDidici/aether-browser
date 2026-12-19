use std::collections::HashSet;
use std::fs;

use aether_core::models::{ShieldConfig, SiteShieldOverride};

use crate::threat::{is_exempt_infrastructure_path, is_exempt_infrastructure_path_parts};
use crate::url_utils::{
    extract_host_fast, is_local_host, is_private_or_local_ip, normalize_hostname, parse_url_parts,
};
use crate::{
    scriptlets, updater, ShieldEngine, EASYLIST_ADS, EASYPRIVACY_TRACKERS, TURKISH_REGIONAL_ADS,
};

#[test]
fn anti_fingerprint_and_cosmetic_protect_iframes_and_have_35_plus_scriptlets() {
    assert!(scriptlets::standard_ubo_scriptlets().len() >= 45);

    let shield = ShieldEngine::new(ShieldConfig::default());
    assert!(shield.config().anti_fingerprint);

    let script = shield.cosmetic_script("https://www.youtube.com/watch?v=abc");
    // Must NOT bail out inside iframes!
    assert!(!script.contains("if (window !== window.top) return;"));
    assert!(!script.contains("__aetherAntiFpV2"));
    assert!(!script.contains("__aetherMasked"));
    assert!(!script.contains("__aetherFarbled"));
    assert!(script.contains("globalPrivacyControl"));
    assert!(script.contains("toDataURL"));
    assert!(script.contains("toBlob"));
    assert!(script.contains("OffscreenCanvas"));
    assert!(script.contains("measureText"));
    assert!(script.contains("readPixels"));
    assert!(script.contains("getSupportedExtensions"));
    assert!(script.contains("copyFromChannel"));
    assert!(script.contains("AnalyserNode"));
    assert!(script.contains("userAgentData"));
    assert!(script.contains("getBattery"));
    assert!(script.contains("getGamepads"));
    assert!(script.contains("enumerateDevices"));
    assert!(script.contains("speechSynthesis"));
    assert!(script.contains("globalPrivacyControl"));
    assert!(script.contains("aetherJsonPrune"));
}

#[test]
fn bounded_reader_rejects_oversized_filter_lists() {
    let small = b"! EasyList\n||ad.example.com^\n";
    assert!(updater::read_bounded_utf8(&small[..], 1024).is_some());
    assert!(updater::read_bounded_utf8(&small[..], 10).is_none());
}

#[test]
fn loads_cached_filter_lists_and_reports_status() {
    let dir = std::env::temp_dir().join(format!(
        "aether-shield-cache-{}",
        aether_core::models::now_millis()
    ));
    fs::create_dir_all(&dir).unwrap();

    let sample_list =
        "! Sample EasyList\n||dynamic-community-ad.example.net^\n||dynamic-tracker.example.org^\n";
    fs::write(dir.join("easylist.txt"), sample_list).unwrap();

    let mut shield = ShieldEngine::new(ShieldConfig::default());
    let (initial_total, _) = shield.filter_lists_status();
    assert!(initial_total > 400);

    let loaded_total = shield.load_cached_lists(&dir);
    assert_eq!(loaded_total, initial_total + 2);
    assert!(
        shield
            .should_block(
                "https://dynamic-community-ad.example.net/ad.js",
                "script",
                "https://news.example.com/",
                None,
            )
            .blocked
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn gpc_and_anti_fp_respect_auth_hosts_and_user_whitelist() {
    let mut cfg = ShieldConfig::default();
    cfg.custom_whitelist
        .push("custom-bypass.example".to_string());
    let shield = ShieldEngine::new(cfg);

    assert!(!shield.should_send_gpc_for("https://x.com/i/flow/login"));
    assert!(!shield.should_send_gpc_for("https://api.x.com/1.1/onboarding/task.json"));
    assert!(!shield.should_send_gpc_for("https://accounts.google.com/o/oauth2/v2/auth"));
    assert!(!shield.should_send_gpc_for("https://custom-bypass.example/account"));
    assert!(shield.should_send_gpc_for("https://example.com/article"));

    let wildcard_script = shield.cosmetic_script("*");
    assert!(wildcard_script.contains("custom-bypass.example"));
}

#[test]
fn single_parse_helpers_match_full_url_checks_and_frame_logic() {
    let mut cfg = ShieldConfig::default();
    cfg.custom_whitelist.push("whitelisted.example".to_string());
    let mut shield = ShieldEngine::new(cfg);

    let mut relaxed = SiteShieldOverride::for_host("relaxed.example");
    relaxed.block_ads = false;
    shield.set_site_override(relaxed);

    // Equivalent whitelist & policy evaluation via parsed host parts
    let src_parts = parse_url_parts("HTTPS://Sub.Whitelisted.Example./article?a=1").unwrap();
    assert_eq!(src_parts.scheme, "https");
    assert_eq!(src_parts.host, "sub.whitelisted.example");
    assert_eq!(src_parts.path, "/article");
    assert_eq!(
        src_parts.host.as_ref(),
        normalize_hostname("HTTPS://Sub.Whitelisted.Example./article?a=1")
    );
    assert!(shield.is_whitelisted_host(&src_parts.host));
    assert!(shield.is_whitelisted("HTTPS://Sub.Whitelisted.Example./article?a=1"));

    // Whitelisted source allows ad subresource
    assert!(
        !shield
            .check_request_with_frame(
                "https://doubleclick.net/ad.js",
                "script",
                "https://sub.whitelisted.example/page",
                Some("t1"),
                false,
            )
            .blocked
    );

    // Override on relaxed.example disables ads while keeping trackers
    let pol_str = shield.effective_policy_for("https://relaxed.example/news");
    let pol_host = shield.effective_policy_for_host("relaxed.example");
    assert_eq!(pol_str.block_ads, pol_host.block_ads);
    assert!(!pol_host.block_ads);
    assert!(
        !shield
            .check_request_with_frame(
                "https://doubleclick.net/ad.js",
                "script",
                "https://relaxed.example/news",
                Some("t1"),
                false,
            )
            .blocked
    );

    // Exempt infrastructure path matches case-insensitively on path only
    let exempt_url = "https://Accounts.Google.com/GSI/status";
    let exempt_parts = parse_url_parts(exempt_url).unwrap();
    assert_eq!(
        is_exempt_infrastructure_path(exempt_url),
        is_exempt_infrastructure_path_parts(
            &exempt_parts.host,
            &exempt_parts.path,
            &exempt_parts.host,
            "document"
        )
    );
    assert!(is_exempt_infrastructure_path_parts(
        &exempt_parts.host,
        &exempt_parts.path,
        &exempt_parts.host,
        "document"
    ));

    // Non-HTTP(S) source falls back to request host for policy & stats
    let blocked_empty_src = shield.check_request_with_frame(
        "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
        "script",
        "about:blank",
        Some("t-fallback"),
        false,
    );
    assert!(blocked_empty_src.blocked);
    assert_eq!(
        shield
            .detail_stats
            .lock()
            .unwrap()
            .per_origin_blocked
            .get("pagead2.googlesyndication.com")
            .map(|e| e.count),
        Some(1)
    );
}

#[test]
fn cosmetic_script_cache_invalidates_on_whitelist_and_delta_skips_generic_boilerplate() {
    let mut shield = ShieldEngine::new(ShieldConfig::default());
    let initial_wildcard = shield.cosmetic_script("*");
    assert!(initial_wildcard.contains("globalPrivacyControl"));
    assert!(!initial_wildcard.contains("__aetherAntiFpV2"));
    assert!(!shield.cached_anti_fp_script.contains("__aether"));
    assert!(!initial_wildcard.contains("safe.example.org"));

    shield.toggle_whitelist("safe.example.org");
    let updated_wildcard = shield.cosmetic_script("*");
    assert!(updated_wildcard.contains("safe.example.org"));
    assert!(shield
        .cosmetic_script("https://safe.example.org/")
        .is_empty());
    assert!(shield
        .site_cosmetic_delta_script("https://safe.example.org/")
        .is_empty());

    let yt_delta = shield.site_cosmetic_delta_script("https://www.youtube.com/watch?v=abc");
    assert!(!yt_delta.is_empty());
    assert!(!yt_delta.contains("globalPrivacyControl"));
    assert!(!yt_delta.contains("aether-cosmetic-shield\""));
}

#[test]
fn fast_host_extractor_handles_ports_trailing_dots_and_fallbacks() {
    assert_eq!(
        extract_host_fast("https://Sub.Example.COM:8443/path?x=1#top").as_deref(),
        Some("sub.example.com")
    );
    assert_eq!(
        extract_host_fast("http://localhost.:3000/app").as_deref(),
        Some("localhost")
    );
    assert_eq!(extract_host_fast("https://user@evil.com/"), None);
    assert_eq!(extract_host_fast("http://[::1]:8080/"), None);
    assert_eq!(extract_host_fast("aether://settings"), None);
    assert_eq!(normalize_hostname("http://[::1]:8080/"), "[::1]");
}

#[test]
fn private_and_reserved_ip_ranges_cover_all_non_public_v4_and_v6() {
    for blocked in [
        "127.0.0.1",
        "10.0.0.1",
        "172.16.0.1",
        "192.168.1.1",
        "169.254.169.254",
        "100.100.100.200",
        "100.64.0.1",
        "192.0.0.1",
        "192.0.2.1",
        "198.18.0.1",
        "198.19.255.254",
        "198.51.100.1",
        "203.0.113.1",
        "240.0.0.1",
        "255.255.255.255",
        "::1",
        "::",
        "fe80::1",
        "fc00::1",
        "fd00:ec2::254",
        "::ffff:127.0.0.1",
        "::ffff:198.18.0.1",
        "::127.0.0.1",
        "::1.1.1.1",
        "::ffff:0:10.0.0.1",
        "64:ff9b::10.0.0.1",
        "64:ff9b::1.1.1.1",
        "2002:7f00:0001::1",
        "2001:0000:4136:e378::1",
        "2001:db8::1",
    ] {
        let ip: std::net::IpAddr = blocked.parse().unwrap();
        assert!(
            is_private_or_local_ip(ip),
            "expected reserved/non-public IP to be blocked: {blocked}"
        );
    }

    for allowed in [
        "1.1.1.1",
        "8.8.8.8",
        "93.184.216.34",
        "2606:4700:4700::1111",
        "2001:4860:4860::8888",
        "::ffff:1.1.1.1",
    ] {
        let ip: std::net::IpAddr = allowed.parse().unwrap();
        assert!(
            !is_private_or_local_ip(ip),
            "expected public IP to be allowed: {allowed}"
        );
    }

    assert!(is_local_host("metadata.azure.com"));
    assert!(is_local_host("198.18.0.1"));
    assert!(!is_local_host("easylist.to"));
}

#[test]
fn rsec22_embedded_filter_lists_have_no_duplicates() {
    let mut seen = HashSet::new();
    for (name, content) in [
        ("easylist_ads.txt", EASYLIST_ADS),
        ("easyprivacy_trackers.txt", EASYPRIVACY_TRACKERS),
        ("turkish_regional_ads.txt", TURKISH_REGIONAL_ADS),
    ] {
        for (idx, line) in content.lines().enumerate() {
            let rule = line.trim();
            if rule.is_empty() || rule.starts_with('!') {
                continue;
            }
            assert!(
                seen.insert(rule),
                "Duplicate filter rule '{rule}' found at {name}:{}",
                idx + 1
            );
        }
    }
}

#[test]
fn opaque_source_applies_third_party_rules_and_disabled_filter_lists_honored() {
    let dir = std::env::temp_dir().join(format!(
        "aether-shield-disabled-{}",
        aether_core::models::now_millis()
    ));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("easylist.txt"),
        "||third-party-only.example^$third-party\n",
    )
    .unwrap();
    fs::write(dir.join("easyprivacy.txt"), "||disabled-tracker.example^\n").unwrap();

    let mut cfg = ShieldConfig {
        disabled_filter_lists: vec!["easyprivacy".to_string()],
        ..Default::default()
    };
    let mut shield = ShieldEngine::new(cfg.clone());
    shield.load_cached_lists(&dir);

    // Opaque source ("about:blank" / "") must treat request as third-party
    let blocked_tp = shield.check_request_with_frame(
        "https://third-party-only.example/ad.js",
        "script",
        "about:blank",
        None,
        false,
    );
    assert!(blocked_tp.blocked);

    // Disabled filter list must NOT block during load_cached_lists
    assert!(
        !shield
            .check_request_with_frame(
                "https://disabled-tracker.example/t.js",
                "script",
                "https://news.example/",
                None,
                false,
            )
            .blocked
    );
    let (_, statuses) = shield.filter_lists_status();
    let ep_status = statuses.iter().find(|s| s.id == "easyprivacy").unwrap();
    assert!(!ep_status.enabled);

    // Re-enabling via update_config reloads and enforces the list
    cfg.disabled_filter_lists.clear();
    shield.update_config(cfg);
    assert!(
        shield
            .check_request_with_frame(
                "https://disabled-tracker.example/t.js",
                "script",
                "https://news.example/",
                None,
                false,
            )
            .blocked
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn obfuscated_numeric_ip_authorities_fall_back_to_url_parse_for_local_host() {
    let octal = parse_url_parts("http://0177.0.0.1:8080/admin").unwrap();
    assert_eq!(octal.host.as_ref(), "127.0.0.1");
    assert!(is_local_host(&octal.host));

    let decimal = parse_url_parts("https://2130706433/secret").unwrap();
    assert_eq!(decimal.host.as_ref(), "127.0.0.1");
    assert!(is_local_host(&decimal.host));

    let hex = parse_url_parts("http://0x7f000001/").unwrap();
    assert_eq!(hex.host.as_ref(), "127.0.0.1");
    assert!(is_local_host(&hex.host));

    assert!(is_local_host("0177.0.0.1"));
    assert!(is_local_host("2130706433"));
}
