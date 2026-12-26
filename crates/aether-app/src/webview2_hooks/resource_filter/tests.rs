use super::*;
use std::time::Duration;

#[test]
fn https_upgrade_loop_guard_breaks_307_downgrade_loops() {
    let mut guard = HttpsUpgradeLoopGuard::default();
    let t0 = Instant::now();
    assert!(guard.allow_upgrade_at("http://downgrade.example/login", t0));
    assert!(guard.allow_upgrade_at(
        "http://downgrade.example/login",
        t0 + Duration::from_secs(1)
    ));
    assert!(!guard.allow_upgrade_at(
        "http://downgrade.example/login",
        t0 + Duration::from_secs(2)
    ));
    // After 10s cooldown it allows again
    assert!(guard.allow_upgrade_at(
        "http://downgrade.example/login",
        t0 + Duration::from_secs(12)
    ));
}

#[test]
fn fast_bypass_uri_matches_data_blob_about_case_insensitively() {
    assert!(is_fast_bypass_uri("data:image/png;base64,AAAA"));
    assert!(is_fast_bypass_uri("DATA:text/plain,hello"));
    assert!(is_fast_bypass_uri("blob:https://example.com/123"));
    assert!(is_fast_bypass_uri("about:blank"));
    assert!(is_fast_bypass_uri("ABOUT:srcdoc"));
    assert!(!is_fast_bypass_uri("https://example.com/data:1"));
    assert!(!is_fast_bypass_uri("http://example.com/app.js"));
}

#[test]
fn pending_main_frame_nav_tracks_cross_site_302_redirects_without_contaminating_iframes() {
    let mut tracker = PendingMainFrameNav::default();
    let t0 = Instant::now();

    // User clicks link on a.example to b.example/go (non-empty Referer: https://a.example/)
    tracker.start_navigation("https://b.example/go", false, t0);
    assert!(classify_document_is_main_frame(
        "document",
        "https://b.example/go",
        "https://b.example/go",
        tracker.contains("https://b.example/go", t0),
        Some("https://a.example/"),
        Some("https://a.example/"),
    ));

    // b.example/go responds with HTTP 302 Location: http://c.example/landing
    let resolved = tracker
        .record_redirect_if_main_frame(
            "https://b.example/go",
            "https://b.example/go",
            "http://c.example/landing#top",
            t0,
        )
        .expect("302 from main frame should register redirect target");
    assert_eq!(resolved, "http://c.example/landing");

    // Before NavigationStarting updates current_top_url, WebResourceRequested runs for
    // http://c.example/landing with non-empty Referer: https://a.example/
    let hit = tracker.contains("http://c.example/landing", t0);
    assert!(hit);
    assert!(classify_document_is_main_frame(
        "document",
        "http://c.example/landing",
        "https://b.example/go",
        hit,
        Some("https://a.example/"),
        Some("https://a.example/"),
    ));

    // Relative redirect from c.example -> /home also tracks as main frame
    let rel = tracker
        .record_redirect_if_main_frame(
            "http://c.example/landing",
            "https://b.example/go",
            "/home",
            t0,
        )
        .expect("chained main-frame redirect should resolve relative Location");
    assert_eq!(rel, "http://c.example/home");
    assert!(tracker.contains("http://c.example/home", t0));

    // Embedded iframe on the page must still classify as subdocument (false) even if it 302s
    assert!(tracker
        .record_redirect_if_main_frame(
            "https://ads.example/frame",
            "http://c.example/home",
            "https://ads2.example/frame",
            t0,
        )
        .is_none());
    assert!(!classify_document_is_main_frame(
        "document",
        "https://ads2.example/frame",
        "http://c.example/home",
        tracker.contains("https://ads2.example/frame", t0),
        Some("http://c.example/home"),
        Some("http://c.example/home"),
    ));

    tracker.clear();
    assert!(!tracker.contains("http://c.example/home", t0));
}

#[test]
fn web_resource_filters_exclude_data_blob_about_and_coalescer_throttles_bursts() {
    assert_eq!(
        WEB_RESOURCE_FILTER_PATTERNS,
        &["http://*", "https://*", "aether-chrome://*"]
    );
    assert!(!WEB_RESOURCE_FILTER_PATTERNS.contains(&"*"));

    let mut coalescer = ShieldStatsCoalescer::default();
    let t0 = Instant::now();
    // First event in window emits immediately
    assert!(coalescer.should_emit_at(t0));
    // Second event inside window emits once to arm BrowserEngine trailing flush
    assert!(coalescer.should_emit_at(t0 + Duration::from_millis(20)));
    // Subsequent burst events in same window are coalesced (dropped)
    assert!(!coalescer.should_emit_at(t0 + Duration::from_millis(40)));
    assert!(!coalescer.should_emit_at(t0 + Duration::from_millis(200)));
    // After window expires, emits immediately again
    assert!(coalescer.should_emit_at(t0 + SHIELD_STATS_COALESCE_WINDOW));
    assert!(coalescer.should_emit_at(t0 + SHIELD_STATS_COALESCE_WINDOW + Duration::from_millis(10)));
    assert!(
        !coalescer.should_emit_at(t0 + SHIELD_STATS_COALESCE_WINDOW + Duration::from_millis(20))
    );

    let mut pending = PendingMainFrameNav::default();
    pending.start_navigation("https://example.com/start", false, t0);
    assert!(pending.is_main_frame_candidate("https://example.com/start#frag", "", t0));
    assert!(!pending.is_main_frame_candidate("https://cdn.example/pixel.gif", "", t0));
}

#[test]
fn cname_cache_respects_ttl_bounds_and_skips_local_hosts() {
    let cache = CnameCache::default();
    let t0 = Instant::now();

    assert!(should_skip_cname_lookup("localhost"));
    assert!(should_skip_cname_lookup("127.0.0.1"));
    assert!(should_skip_cname_lookup("[::1]"));
    assert!(should_skip_cname_lookup("printer.local"));
    assert!(should_skip_cname_lookup("hiddenservice.onion"));
    assert!(!should_skip_cname_lookup("metrics.publisher.example"));

    cache.insert_at(
        "metrics.publisher.example.",
        vec![
            "edge.cdn.example.".into(),
            "www.google-analytics.com.".into(),
            "metrics.publisher.example".into(),
        ],
        Duration::from_secs(60),
        t0,
    );
    assert_eq!(cache.len(), 1);
    assert_eq!(
        cache.lookup_at("METRICS.publisher.example", t0 + Duration::from_secs(30)),
        Some(vec![
            "edge.cdn.example".to_string(),
            "www.google-analytics.com".to_string()
        ])
    );
    assert!(cache
        .lookup_at("metrics.publisher.example", t0 + Duration::from_secs(61))
        .is_none());

    let cookie_hosts = CloakedCookieHostSet::default();
    cookie_hosts.mark_at("metrics.publisher.example", Duration::from_secs(30), t0);
    assert!(cookie_hosts.is_marked_at("metrics.publisher.example", t0 + Duration::from_secs(1)));
    assert!(!cookie_hosts.is_marked_at("metrics.publisher.example", t0 + Duration::from_secs(31)));
}

#[test]
fn doh_json_and_wire_cname_parsers_decode_chains_safely() {
    let json_body = r#"{
        "Status": 0,
        "Answer": [
            {"name": "metrics.site.example.", "type": 5, "TTL": 300, "data": "alias.tracker.net."},
            {"name": "alias.tracker.net.", "type": 5, "TTL": 300, "data": "www.google-analytics.com."},
            {"name": "www.google-analytics.com.", "type": 1, "TTL": 300, "data": "142.250.1.1"}
        ]
    }"#;
    let json_chain = parse_doh_json_cname_chain("metrics.site.example", json_body);
    assert_eq!(
        json_chain,
        vec!["alias.tracker.net", "www.google-analytics.com"]
    );

    // Minimal DNS wire response: metrics.example -> analytics.tracker.example
    let mut pkt = Vec::new();
    pkt.extend_from_slice(&0xAE74u16.to_be_bytes()); // tx id
    pkt.extend_from_slice(&0x8180u16.to_be_bytes()); // response, NOERROR
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT=1
    pkt.extend_from_slice(&1u16.to_be_bytes()); // ANCOUNT=1
    pkt.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT=0
    pkt.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT=0
                                                // Question: metrics.example. CNAME IN
    pkt.extend_from_slice(b"\x07metrics\x07example\x00");
    pkt.extend_from_slice(&5u16.to_be_bytes()); // CNAME
    pkt.extend_from_slice(&1u16.to_be_bytes()); // IN
                                                // Answer: ptr(12) CNAME IN TTL=300 RDATA="analytics.tracker.example."
    pkt.extend_from_slice(&[0xC0, 0x0C]);
    pkt.extend_from_slice(&5u16.to_be_bytes());
    pkt.extend_from_slice(&1u16.to_be_bytes());
    pkt.extend_from_slice(&300u32.to_be_bytes());
    let rdata = b"\x09analytics\x07tracker\x07example\x00";
    pkt.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
    pkt.extend_from_slice(rdata);

    assert_eq!(
        parse_dns_wire_cname_chain(&pkt, 0xAE74, "metrics.example"),
        vec!["analytics.tracker.example"]
    );
    assert!(parse_dns_wire_cname_chain(&pkt, 0x1234, "metrics.example").is_empty());

    // SEC-39: reject TC=1 truncated responses and forward/looping compression pointers.
    let mut truncated = pkt.clone();
    truncated[2] |= 0x02;
    assert!(parse_dns_wire_cname_chain(&truncated, 0xAE74, "metrics.example").is_empty());

    let mut bad_ancount = pkt.clone();
    bad_ancount[6..8].copy_from_slice(&257u16.to_be_bytes());
    assert!(parse_dns_wire_cname_chain(&bad_ancount, 0xAE74, "metrics.example").is_empty());

    let mut forward_ptr = pkt.clone();
    let qname_pos = 12;
    forward_ptr[qname_pos] = 0xC0;
    forward_ptr[qname_pos + 1] = 0x0C; // self-loop ptr == pos
    assert!(parse_dns_wire_cname_chain(&forward_ptr, 0xAE74, "metrics.example").is_empty());
}

static CNAME_DOH_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn cname_doh_skips_when_proxy_or_tor_active_uses_random_tx_id_and_safe_204_headers() {
    let _serial = CNAME_DOH_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    struct ProxyReset;
    impl Drop for ProxyReset {
        fn drop(&mut self) {
            crate::translator::set_active_proxy_mode(None, false);
        }
    }
    let _reset = ProxyReset;

    let hdrs = build_blocked_204_headers();
    assert!(hdrs.contains("Access-Control-Allow-Origin: *"));
    assert!(!hdrs.contains("Access-Control-Allow-Credentials"));

    // Multiple generated tx IDs are unlikely to all equal the old fixed 0xAE74 constant.
    let ids: std::collections::HashSet<u16> = (0..16).map(|_| random_dns_tx_id()).collect();
    assert!(ids.len() > 1);

    assert!(resolve_cname_chain_via_doh("tracker.example", false, "cloudflare", "").is_none());

    crate::translator::set_active_proxy_mode(Some("http://127.0.0.1:9999".into()), true);
    assert!(should_skip_cname_doh_for_proxy());
    assert!(resolve_cname_chain_via_doh("tracker.example", true, "cloudflare", "").is_none());

    crate::translator::set_active_proxy_mode(Some("http://127.0.0.1:8888".into()), false);
    assert!(should_skip_cname_doh_for_proxy());
    assert!(resolve_cname_chain_via_doh("tracker.example", true, "google", "").is_none());

    crate::translator::set_active_proxy_mode(None, false);
    assert!(!should_skip_cname_doh_for_proxy());
}

#[test]
fn cname_doh_skips_when_any_workspace_has_active_tor_or_custom_proxy_lane() {
    use aether_tunnel::{WorkspaceLaneRouter, WorkspaceRouteMode, WorkspaceRoutePolicy};

    let _serial = CNAME_DOH_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    struct ResetGuard;
    impl Drop for ResetGuard {
        fn drop(&mut self) {
            crate::translator::set_active_proxy_mode(None, false);
            set_workspace_private_lane_active(false);
            bind_cname_doh_lane_router(None);
        }
    }
    let _reset = ResetGuard;

    crate::translator::set_active_proxy_mode(None, false);
    set_workspace_private_lane_active(false);
    let router = Arc::new(WorkspaceLaneRouter::new());
    bind_cname_doh_lane_router(Some(Arc::downgrade(&router)));

    assert!(!should_skip_cname_doh_for_proxy());

    // Direct / DoH3-only lanes do not force CNAME DoH skip on their own.
    router
        .set_workspace_mode("ws-work", WorkspaceRouteMode::Doh3Only)
        .unwrap();
    assert!(!should_skip_cname_doh_for_proxy());

    // Binding a Tor workspace lane immediately skips clearnet CNAME DoH even with global mode Off.
    router
        .set_workspace_mode("ws-research", WorkspaceRouteMode::Tor)
        .unwrap();
    assert!(should_skip_cname_doh_for_proxy());
    assert!(resolve_cname_chain_via_doh("tracker.example", true, "cloudflare", "").is_none());

    router.unbind_workspace("ws-research");
    assert!(!should_skip_cname_doh_for_proxy());

    // Binding a CustomProxy workspace lane also skips clearnet CNAME DoH.
    let mut custom = WorkspaceRoutePolicy::new("ws-dev", WorkspaceRouteMode::CustomProxy).unwrap();
    custom.custom_proxy_url = Some("socks5h://proxy.example.net:1080".into());
    router.bind_workspace(custom).unwrap();
    assert!(should_skip_cname_doh_for_proxy());

    router.unbind_workspace("ws-dev");
    assert!(!should_skip_cname_doh_for_proxy());

    // Explicit flag fallback also works independently.
    set_workspace_private_lane_active(true);
    assert!(should_skip_cname_doh_for_proxy());
}

#[test]
fn doh_json_requires_noerror_not_truncated_and_owner_edge_chaining() {
    // Non-zero status rejected.
    let nxdomain = r#"{
        "Status": 3,
        "Answer": [
            {"name": "metrics.site.example.", "type": 5, "data": "alias.tracker.net."}
        ]
    }"#;
    assert!(parse_doh_json_cname_chain("metrics.site.example", nxdomain).is_empty());

    // Truncated response rejected.
    let truncated = r#"{
        "Status": 0,
        "TC": true,
        "Answer": [
            {"name": "metrics.site.example.", "type": 5, "data": "alias.tracker.net."}
        ]
    }"#;
    assert!(parse_doh_json_cname_chain("metrics.site.example", truncated).is_empty());

    // Disconnected owner name is NOT chained into origin's chain.
    let disconnected = r#"{
        "Status": 0,
        "TC": false,
        "Answer": [
            {"name": "other.example.", "type": 5, "data": "evil.tracker.net."},
            {"name": "metrics.site.example.", "type": 5, "data": "edge.site.example."}
        ]
    }"#;
    assert_eq!(
        parse_doh_json_cname_chain("metrics.site.example", disconnected),
        vec!["edge.site.example"]
    );

    // DNS wire parser rejects qdcount != 1 (e.g., qdcount == 2).
    let mut pkt = Vec::new();
    pkt.extend_from_slice(&0xAE74u16.to_be_bytes());
    pkt.extend_from_slice(&0x8180u16.to_be_bytes());
    pkt.extend_from_slice(&2u16.to_be_bytes()); // QDCOUNT=2
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(b"\x07metrics\x07example\x00\x00\x05\x00\x01");
    pkt.extend_from_slice(b"\x07metrics\x07example\x00\x00\x05\x00\x01");
    assert!(parse_dns_wire_cname_chain(&pkt, 0xAE74, "metrics.example").is_empty());
}

#[test]
fn bootstrap_doh_resolver_pins_expected_host_and_filters_ssrf_ips() {
    use ureq::Resolver;

    let endpoint = aether_tunnel::doh::DohEndpoint::quad9();
    let resolver = BootstrapDohResolver::from_endpoint(&endpoint).expect("quad9 bootstrap IPs");
    let resolved = resolver
        .resolve("dns.quad9.net:443")
        .expect("expected host resolves to bootstrap IPs");
    assert!(!resolved.is_empty());
    assert!(resolved
        .iter()
        .all(|s| s.port() == 443 && !aether_core::net::is_ssrf_blocked_ip(s.ip())));
    assert!(resolver.resolve("evil.example:443").is_err());

    let mut poisoned = endpoint;
    poisoned.bootstrap_ips = vec!["127.0.0.1".parse().unwrap()];
    assert!(BootstrapDohResolver::from_endpoint(&poisoned).is_none());

    // clear_cname_caches clears both shared global caches cleanly.
    let now = Instant::now();
    CNAME_CACHE.insert_at("a.example", vec!["b.example".into()], CNAME_CACHE_TTL, now);
    CLOAKED_COOKIE_HOSTS.mark_at("a.example", CNAME_CACHE_TTL, now);
    clear_cname_caches();
    assert!(CNAME_CACHE.lookup_at("a.example", now).is_none());
    assert!(!CLOAKED_COOKIE_HOSTS.is_marked_at("a.example", now));
}
