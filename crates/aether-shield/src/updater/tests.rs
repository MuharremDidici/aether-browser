use std::io::Write;
use std::net::TcpListener;
use std::sync::{
    atomic::{AtomicBool, Ordering as AtomicOrdering},
    Arc,
};

use super::fetch::{
    update_filter_lists_from_specs, update_filter_lists_from_specs_allow_local_for_test,
    update_filter_lists_from_specs_with_proxy,
};
use super::validation::{validate_proxied_target_without_dns, SsrfSafeShieldResolver};
use super::*;

fn spawn_mock_filter_server(
    not_modified_list_a: Arc<AtomicBool>,
    not_modified_list_b: Arc<AtomicBool>,
    requests_to_handle: usize,
) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        for _ in 0..requests_to_handle {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let first_line = req.lines().next().unwrap_or("");
            let is_b = first_line.contains("/b.txt");
            let return_304 = if is_b {
                not_modified_list_b.load(AtomicOrdering::SeqCst)
            } else {
                not_modified_list_a.load(AtomicOrdering::SeqCst)
            };

            if return_304 {
                let resp =
                    "HTTP/1.1 304 Not Modified\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(resp.as_bytes());
            } else {
                let body = if is_b {
                    "! List B\n||tracker-b.example^\n||tracker-b2.example^\n! padding to exceed sixty four bytes threshold cleanly\n"
                } else {
                    "! List A\n||ad-a.example^\n! padding to exceed sixty four bytes threshold cleanly for test\n"
                };
                let etag = if is_b { "\"b-v1\"" } else { "\"a-v1\"" };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nETag: {etag}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        }
    });
    (format!("http://{addr}"), handle)
}

#[test]
fn tracks_any_changed_and_skips_reload_when_all_304() {
    let dir = std::env::temp_dir().join(format!(
        "aether-updater-304-{}",
        aether_core::models::now_millis()
    ));
    fs::create_dir_all(&dir).unwrap();

    let nm_a = Arc::new(AtomicBool::new(false));
    let nm_b = Arc::new(AtomicBool::new(false));
    // 3 runs x 2 lists = 6 requests
    let (base_url, handle) = spawn_mock_filter_server(nm_a.clone(), nm_b.clone(), 6);

    let url_a: &'static str = Box::leak(format!("{base_url}/a.txt").into_boxed_str());
    let url_b: &'static str = Box::leak(format!("{base_url}/b.txt").into_boxed_str());
    let specs = [
        CommunityFilterListSpec {
            id: "list-a",
            name: "List A",
            url: url_a,
            category: FilterCategory::Ad,
        },
        CommunityFilterListSpec {
            id: "list-b",
            name: "List B",
            url: url_b,
            category: FilterCategory::Tracker,
        },
    ];

    // 1. Initial 200 OK download: any_changed == true, rules populated
    let res1 = update_filter_lists_from_specs_allow_local_for_test(&dir, &specs);
    assert!(res1.any_changed);
    assert_eq!(res1.updated_count, 2);
    assert_eq!(res1.failed_count, 0);
    assert_eq!(res1.total_rules, 3);
    assert_eq!(res1.extra_rules.len(), 2);
    let cat1 = res1.into_categorized_rules();
    assert_eq!(cat1.len(), 2);
    assert_eq!(cat1[0].id, "list-a");
    assert_eq!(cat1[1].id, "list-b");

    // 2. All 304 Not Modified: any_changed == false, skips full-file reload
    nm_a.store(true, AtomicOrdering::SeqCst);
    nm_b.store(true, AtomicOrdering::SeqCst);
    let res2 = update_filter_lists_from_specs_allow_local_for_test(&dir, &specs);
    assert!(!res2.any_changed);
    assert_eq!(res2.updated_count, 2);
    assert_eq!(res2.failed_count, 0);
    assert_eq!(res2.total_rules, 3);
    assert!(res2.extra_rules.is_empty());
    assert!(res2.into_categorized_rules().is_empty());

    // 3. Mixed (list-a 200 OK, list-b 304): any_changed == true and BOTH lists included
    nm_a.store(false, AtomicOrdering::SeqCst);
    let res3 = update_filter_lists_from_specs_allow_local_for_test(&dir, &specs);
    assert!(res3.any_changed);
    assert_eq!(res3.updated_count, 2);
    assert_eq!(res3.total_rules, 3);
    assert_eq!(res3.extra_rules.len(), 2);
    assert_eq!(res3.into_categorized_rules().len(), 2);

    handle.join().unwrap();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn serde_renames_updated_at_and_persists_enabled_flags_and_proxy_routing() {
    let legacy_json =
        r#"{"id":"easylist","name":"EasyList","ruleCount":10,"lastUpdated":555,"enabled":false}"#;
    let parsed: FilterListStatus = serde_json::from_str(legacy_json).unwrap();
    assert_eq!(parsed.last_updated, 555);
    assert!(!parsed.enabled);
    let serialized = serde_json::to_string(&parsed).unwrap();
    assert!(serialized.contains("\"updatedAt\":555"));
    assert!(!serialized.contains("\"lastUpdated\""));

    let dir = std::env::temp_dir().join(format!(
        "aether-updater-enabled-{}",
        aether_core::models::now_millis()
    ));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("easylist.txt"), "! EasyList\n||ad.example^\n").unwrap();
    fs::write(
        dir.join("easyprivacy.txt"),
        "! EasyPrivacy\n||trk.example^\n",
    )
    .unwrap();

    let statuses = set_filter_list_enabled(&dir, "easylist", false).unwrap();
    assert!(
        !statuses
            .iter()
            .find(|s| s.id == "easylist")
            .unwrap()
            .enabled
    );
    assert!(
        statuses
            .iter()
            .find(|s| s.id == "easyprivacy")
            .unwrap()
            .enabled
    );

    let (lists, reloaded_statuses) = read_cached_categorized_lists(&dir);
    assert!(
        !reloaded_statuses
            .iter()
            .find(|s| s.id == "easylist")
            .unwrap()
            .enabled
    );
    assert!(!lists.iter().any(|l| l.id == "easylist"));
    assert!(lists.iter().any(|l| l.id == "easyprivacy"));

    // Invalid proxy URL must fail closed without touching network
    let specs = [CommunityFilterListSpec {
        id: "easyprivacy",
        name: "EasyPrivacy",
        url: "http://127.0.0.1:1/never-reached",
        category: FilterCategory::Tracker,
    }];
    let bad_proxy_res =
        update_filter_lists_from_specs_with_proxy(&dir, &specs, Some("not a proxy url :::"));
    assert_eq!(bad_proxy_res.failed_count, 1);
    assert!(!bad_proxy_res.errors.is_empty());

    // Mock HTTP proxy receives the request when proxy_url is provided
    let proxy_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy_addr = proxy_listener.local_addr().unwrap();
    let proxy_seen = Arc::new(AtomicBool::new(false));
    let proxy_seen_srv = Arc::clone(&proxy_seen);
    let proxy_handle = std::thread::spawn(move || {
        let (mut stream, _) = proxy_listener.accept().unwrap();
        let mut buf = [0u8; 2048];
        let n = stream.read(&mut buf).unwrap_or(0);
        let req = String::from_utf8_lossy(&buf[..n]);
        if req.contains("http://example.invalid/proxy-list.txt") {
            proxy_seen_srv.store(true, AtomicOrdering::SeqCst);
        }
        let body = "! Proxy List\n||proxied-ad.example^\n! padding to exceed sixty four bytes threshold cleanly for proxy test\n";
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(resp.as_bytes());
    });

    let proxy_specs = [CommunityFilterListSpec {
        id: "proxy-test",
        name: "Proxy Test",
        url: "http://example.invalid/proxy-list.txt",
        category: FilterCategory::Ad,
    }];
    let proxy_url = format!("http://{proxy_addr}");
    let res = update_filter_lists_from_specs_with_proxy(&dir, &proxy_specs, Some(&proxy_url));
    proxy_handle.join().unwrap();
    assert!(proxy_seen.load(AtomicOrdering::SeqCst));
    assert_eq!(res.updated_count, 1);
    assert!(res.any_changed);

    // write_atomic propagates errors when target parent is invalid/non-writable
    let bad_target = dir.join("missing_subdir").join("file.txt");
    assert!(write_atomic(&bad_target, b"data").is_err());

    // Custom filter URL validation blocks private/HTTP/IPv4-mapped/CGNAT/userinfo/single-label and roundtrips public HTTPS
    assert!(register_custom_filter_url(&dir, "http://example.com/list.txt").is_err());
    assert!(register_custom_filter_url(&dir, "https://127.0.0.1/list.txt").is_err());
    assert!(register_custom_filter_url(&dir, "https://[::ffff:127.0.0.1]/list.txt").is_err());
    assert!(register_custom_filter_url(&dir, "https://100.64.0.1/list.txt").is_err());
    assert!(
        register_custom_filter_url(&dir, "https://user:pass@filters.example.org/list.txt").is_err()
    );
    assert!(register_custom_filter_url(&dir, "https://intranet/list.txt").is_err());
    let reg = register_custom_filter_url(&dir, "https://filters.example.org/custom.txt").unwrap();
    assert!(reg.id.starts_with("custom-"));
    assert!(unregister_custom_filter_url(
        &dir,
        "https://filters.example.org/custom.txt"
    ));
    assert!(!unregister_custom_filter_url(
        &dir,
        "https://filters.example.org/custom.txt"
    ));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ssrf_safe_resolver_blocks_private_ips_and_allows_only_configured_proxy() {
    use ureq::Resolver;

    let direct = SsrfSafeShieldResolver::from_proxy_url(None);
    assert!(direct.resolve("127.0.0.1:443").is_err());
    assert!(direct.resolve("169.254.169.254:80").is_err());
    assert!(direct.resolve("198.18.0.1:443").is_err());
    assert!(direct.resolve("100.64.0.1:443").is_err());
    assert!(direct.resolve("[::1]:443").is_err());
    assert!(direct.resolve("[fd00:ec2::254]:80").is_err());
    assert!(direct.resolve("[64:ff9b::10.0.0.1]:443").is_err());
    assert!(direct.resolve("1.1.1.1:443").is_ok());

    let proxied = SsrfSafeShieldResolver::from_proxy_url(Some("http://127.0.0.1:47189"));
    // Configured local proxy host+port is allowed, but other local ports/IPs remain blocked
    assert!(proxied.resolve("127.0.0.1:47189").is_ok());
    assert!(proxied.resolve("127.0.0.1:80").is_err());
    assert!(proxied.resolve("169.254.169.254:80").is_err());
}

#[test]
fn updater_blocks_direct_loopback_and_unsafe_redirect_targets() {
    let dir = std::env::temp_dir().join(format!(
        "aether-updater-ssrf-{}",
        aether_core::models::now_millis()
    ));
    fs::create_dir_all(&dir).unwrap();

    // 1. Direct loopback target is blocked by SsrfSafeShieldResolver before connecting
    let local_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let local_addr = local_listener.local_addr().unwrap();
    let local_url: &'static str =
        Box::leak(format!("http://{local_addr}/evil.txt").into_boxed_str());
    let direct_specs = [CommunityFilterListSpec {
        id: "ssrf-direct",
        name: "SSRF Direct",
        url: local_url,
        category: FilterCategory::Ad,
    }];
    let direct_res = update_filter_lists_from_specs(&dir, &direct_specs);
    assert_eq!(direct_res.failed_count, 1);
    assert!(
        direct_res
            .errors
            .iter()
            .any(|e| e.contains("SSRF protection blocked")),
        "expected SSRF error, got: {:?}",
        direct_res.errors
    );
    drop(local_listener);

    // 2. Redirect to non-https or private target via proxy is blocked BEFORE following
    let redirect_proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let rp_addr = redirect_proxy.local_addr().unwrap();
    let target_hit = Arc::new(AtomicBool::new(false));
    let target_hit_srv = Arc::clone(&target_hit);
    let rp_handle = std::thread::spawn(move || {
        for _ in 0..1 {
            let (mut stream, _) = redirect_proxy.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            if req.contains("/secret-metadata") {
                target_hit_srv.store(true, AtomicOrdering::SeqCst);
            }
            let resp = "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/secret-metadata\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(resp.as_bytes());
        }
    });

    let redir_specs = [CommunityFilterListSpec {
        id: "redir-test",
        name: "Redirect Test",
        url: "http://example.invalid/start.txt",
        category: FilterCategory::Ad,
    }];
    let rp_url = format!("http://{rp_addr}");
    let redir_res = update_filter_lists_from_specs_with_proxy(&dir, &redir_specs, Some(&rp_url));
    rp_handle.join().unwrap();
    assert!(!target_hit.load(AtomicOrdering::SeqCst));
    assert_eq!(redir_res.failed_count, 1);
    assert!(
        redir_res
            .errors
            .iter()
            .any(|e| e.contains("Blocked redirect target")),
        "expected blocked redirect error, got: {:?}",
        redir_res.errors
    );

    assert!(validate_filter_url_https_public("https://easylist.to/easylist/easylist.txt").is_ok());
    assert!(validate_filter_url_https_public("http://easylist.to/easylist/easylist.txt").is_err());
    assert!(validate_filter_url_https_public("https://user@easylist.to/a.txt").is_err());
    assert!(validate_filter_url_https_public("https://easylist.to:0/a.txt").is_err());
    assert!(validate_filter_url_https_public("https://metadata.azure.com/latest").is_err());

    // 3. Proxied request targeting localhost/private IP is blocked before hitting proxy
    let blocked_proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let bp_addr = blocked_proxy.local_addr().unwrap();
    let bp_url = format!("http://{bp_addr}");
    let proxied_ssrf_specs = [CommunityFilterListSpec {
        id: "ssrf-proxied-local",
        name: "SSRF Proxied Local",
        url: "http://127.0.0.1:8080/evil.txt",
        category: FilterCategory::Ad,
    }];
    let proxied_ssrf_res =
        update_filter_lists_from_specs_with_proxy(&dir, &proxied_ssrf_specs, Some(&bp_url));
    assert_eq!(proxied_ssrf_res.failed_count, 1);
    assert!(
        proxied_ssrf_res
            .errors
            .iter()
            .any(|e| e.contains("SSRF protection blocked")),
        "expected proxied SSRF error, got: {:?}",
        proxied_ssrf_res.errors
    );
    drop(blocked_proxy);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn custom_list_id_validation_rejects_tampered_ids_and_metadata_reflects_missing_cache() {
    assert!(is_valid_custom_list_id("custom-0123456789abcdef"));
    assert!(!is_valid_custom_list_id("easylist"));
    assert!(!is_valid_custom_list_id("custom-0123456789abcde"));
    assert!(!is_valid_custom_list_id("custom-0123456789ABCDEF"));
    assert!(!is_valid_custom_list_id("custom-../easylist1234"));

    let dir = std::env::temp_dir().join(format!(
        "aether-updater-custom-id-{}",
        aether_core::models::now_millis()
    ));
    fs::create_dir_all(&dir).unwrap();
    let tampered = serde_json::json!([
        { "id": "easylist", "name": "Tampered", "url": "https://filters.example.org/a.txt" },
        { "id": "../escape", "name": "Traversal", "url": "https://filters.example.org/b.txt" },
        { "id": "custom-0123456789abcdef", "name": "Valid", "url": "https://filters.example.org/c.txt" },
        { "id": "custom-fedcba9876543210", "name": "BadScheme", "url": "http://filters.example.org/d.txt" }
    ]);
    fs::write(
        dir.join("custom_lists.json"),
        serde_json::to_string(&tampered).unwrap(),
    )
    .unwrap();
    fs::write(
        dir.join("custom-0123456789abcdef.txt"),
        "||custom-valid.example^\n",
    )
    .unwrap();

    let (lists, _) = read_cached_categorized_lists(&dir);
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0].id, "custom-0123456789abcdef");
    assert!(!lists[0].is_trusted);

    // If a cached 304 file disappears before final read, metadata.json written afterward records ruleCount=0
    let nm_a = Arc::new(AtomicBool::new(false));
    let nm_b = Arc::new(AtomicBool::new(false));
    let (base_url, handle) = spawn_mock_filter_server(nm_a.clone(), nm_b.clone(), 2);
    let url_a: &'static str = Box::leak(format!("{base_url}/a.txt").into_boxed_str());
    let url_b: &'static str = Box::leak(format!("{base_url}/b.txt").into_boxed_str());
    let specs = [
        CommunityFilterListSpec {
            id: "list-a",
            name: "List A",
            url: url_a,
            category: FilterCategory::Ad,
        },
        CommunityFilterListSpec {
            id: "list-b",
            name: "List B",
            url: url_b,
            category: FilterCategory::Tracker,
        },
    ];
    // Pre-seed stale metadata claiming list-b has rules, without list-b.txt on disk
    save_filter_list_metadata(
        &dir,
        &[FilterListStatus {
            id: "list-b".into(),
            name: "List B".into(),
            rule_count: 99,
            last_updated: 1,
            enabled: true,
            etag: None,
            last_modified: None,
        }],
    )
    .unwrap();
    let res = update_filter_lists_from_specs_allow_local_for_test(&dir, &specs);
    assert!(res.any_changed);
    let meta_on_disk: Vec<FilterListStatus> =
        serde_json::from_str(&fs::read_to_string(dir.join("metadata.json")).unwrap()).unwrap();
    assert_eq!(
        meta_on_disk
            .iter()
            .find(|s| s.id == "list-a")
            .unwrap()
            .rule_count,
        res.statuses
            .iter()
            .find(|s| s.id == "list-a")
            .unwrap()
            .rule_count
    );
    assert_eq!(
        meta_on_disk
            .iter()
            .find(|s| s.id == "list-b")
            .unwrap()
            .rule_count,
        res.statuses
            .iter()
            .find(|s| s.id == "list-b")
            .unwrap()
            .rule_count
    );

    handle.join().unwrap();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn proxied_validation_skips_os_dns_and_read_bounded_utf8_handles_latin1() {
    assert!(validate_proxied_target_without_dns("https://easylist.to/easylist.txt").is_ok());
    assert!(validate_proxied_target_without_dns("https://127.0.0.1/a.txt").is_err());
    assert!(validate_proxied_target_without_dns("https://metadata.google.internal/a.txt").is_err());

    // Latin-1 / ISO-8859-1 comment bytes (0xE9 = 'é') must not fail list ingestion
    let latin1: &[u8] = b"! Liste fran\xe9aise\n||ad.example^\n";
    let decoded = read_bounded_utf8(latin1, 1024).expect("lossy UTF-8 should succeed");
    assert!(decoded.contains("||ad.example^"));
}
