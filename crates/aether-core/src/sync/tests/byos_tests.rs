//! Unit tests for BYOS endpoint validation, anti-rollback, 412 backoff, and proxy isolation.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::time::Duration;

use zeroize::Zeroizing;

use super::super::*;

#[test]
fn byos_ssrf_validation_rejects_non_https_and_blocked_ips() {
    assert!(validate_sync_endpoint_syntax("http://sync.example.com").is_err());
    assert!(validate_sync_endpoint_syntax("https://user:pass@sync.example.com").is_err());
    assert!(validate_sync_endpoint_syntax("https://127.0.0.1/sync").is_err());
    assert!(validate_sync_endpoint_syntax("https://169.254.169.254/latest").is_err());
    assert!(validate_sync_endpoint_syntax("https://[::ffff:127.0.0.1]/sync").is_err());
    assert!(validate_sync_endpoint_syntax("https://[64:ff9b::10.0.0.1]/sync").is_err());
    assert!(validate_sync_endpoint_syntax("https://localhost/sync").is_err());
    assert!(validate_sync_endpoint_syntax("https://sync.example.com/v1").is_ok());
}

#[test]
fn pinned_ureq_redirects_zero_rejects_redirect_ssrf() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            let _ = stream.write_all(
                b"HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/latest\r\nContent-Length: 0\r\n\r\n",
            );
        }
    });
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(3))
        .build();
    let resp = agent.get(&format!("http://{addr}/v1/sync/ns")).call();
    // With redirects(0), 302 is returned directly (not followed) and our wrapper rejects >=300
    if let Ok(r) = resp {
        assert!(r.status() >= 300);
    }
    let _ = handle.join();
}

fn read_http_request(
    stream: &mut std::net::TcpStream,
) -> (String, HashMap<String, String>, Vec<u8>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request_line = String::new();
    reader.read_line(&mut request_line).unwrap();
    let mut headers = HashMap::new();
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                content_length = val.parse::<usize>().unwrap_or(0);
            }
            headers.insert(key, val);
        }
    }
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body).unwrap();
    }
    (request_line, headers, body)
}

fn write_http_response(
    stream: &mut std::net::TcpStream,
    status: &str,
    etag: Option<&str>,
    body: &[u8],
) {
    let mut resp = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n", body.len());
    if let Some(tag) = etag {
        resp.push_str(&format!("ETag: {tag}\r\n"));
    }
    resp.push_str("Connection: close\r\n\r\n");
    stream.write_all(resp.as_bytes()).unwrap();
    if !body.is_empty() {
        stream.write_all(body).unwrap();
    }
    let _ = stream.flush();
}

pub(super) fn make_test_sync_state(
    passphrase: &str,
) -> (SyncLocalState, Zeroizing<[u8; SYNC_KEY_LEN]>, SyncKdfMeta) {
    let salt = [0x42u8; SYNC_SALT_LEN];
    let kdf = SyncKdfMeta::new_scrypt(&salt);
    let root_key = derive_sync_root_key(passphrase, &salt, kdf.log_n, kdf.r, kdf.p).unwrap();
    let subkeys = derive_sync_subkeys(&root_key, &salt).unwrap();
    let state = SyncLocalState {
        device_id: "dev-local".into(),
        kdf: Some(kdf.clone()),
        namespace_id: Some(subkeys.namespace_id),
        encrypted_root_key: Some(seal_root_key_dpapi(&root_key).unwrap()),
        endpoint_url: Some("https://sync.example.com".into()),
        ..Default::default()
    };
    (state, root_key, kdf)
}

#[test]
fn anti_rollback_rejects_stale_remote_revision_and_tracks_monotonic_progress() {
    assert!(validate_remote_revision(5, 5).is_ok());
    assert!(validate_remote_revision(6, 5).is_ok());
    let err = validate_remote_revision(4, 5).unwrap_err();
    assert!(err.contains("anti-rollback"));

    let (mut state, root_key, kdf) = make_test_sync_state("anti-rollback-passphrase-1");
    let mut remote_snap = SyncSnapshot::default();
    remote_snap.bookmarks.insert(
        "bm-fresh".into(),
        SyncRecord {
            id: "bm-fresh".into(),
            updated_at: 5000,
            deleted: false,
            deleted_at: None,
            device_id: "dev-remote".into(),
            payload: Some(SyncedBookmark {
                id: "bm-fresh".into(),
                title: "Fresh".into(),
                url: "https://fresh.example".into(),
                favicon: None,
                folder: "Bar".into(),
                created_at: 5000,
            }),
        },
    );
    let fresh_env =
        seal_snapshot_with_root_key(&remote_snap, &root_key, kdf.clone(), "dev-remote", 5, 5000)
            .unwrap();
    let fresh_bytes = serde_json::to_vec(&fresh_env).unwrap();

    let stale_snap = SyncSnapshot::default();
    let stale_env =
        seal_snapshot_with_root_key(&stale_snap, &root_key, kdf.clone(), "dev-remote", 4, 4000)
            .unwrap();
    let stale_bytes = serde_json::to_vec(&stale_env).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        // Cycle 1: GET -> rev 5, PUT -> 200 OK
        let (mut s1, _) = listener.accept().unwrap();
        let (req1, _, _) = read_http_request(&mut s1);
        assert!(req1.starts_with("GET "));
        write_http_response(&mut s1, "200 OK", Some("\"etag-5\""), &fresh_bytes);

        let (mut s2, _) = listener.accept().unwrap();
        let (req2, hdrs2, _) = read_http_request(&mut s2);
        assert!(req2.starts_with("PUT "));
        assert_eq!(
            hdrs2.get("if-match").map(String::as_str),
            Some("\"etag-5\"")
        );
        write_http_response(&mut s2, "200 OK", Some("\"etag-6\""), b"");

        // Cycle 2: malicious server replays rev 4 (< last_remote_revision 6)
        let (mut s3, _) = listener.accept().unwrap();
        let (req3, _, _) = read_http_request(&mut s3);
        assert!(req3.starts_with("GET "));
        write_http_response(&mut s3, "200 OK", Some("\"etag-4\""), &stale_bytes);
    });

    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(5))
        .build();
    let url = format!("http://{addr}/v1/sync/ns");

    sync_with_byos_with_agent(&mut state, &root_key, &kdf, &agent, &url, None, 6000).unwrap();
    assert_eq!(state.revision, 6);
    assert_eq!(state.last_remote_revision, 6);
    assert!(state.records.bookmarks.contains_key("bm-fresh"));

    let rollback_err =
        sync_with_byos_with_agent(&mut state, &root_key, &kdf, &agent, &url, None, 7000)
            .unwrap_err();
    assert!(rollback_err.contains("anti-rollback"));
    assert_eq!(state.last_remote_revision, 6);
    assert!(state.records.bookmarks.contains_key("bm-fresh"));

    server.join().unwrap();
}

#[test]
fn byos_put_412_sends_if_match_backs_off_merges_and_retries() {
    for attempt in 0..5 {
        for sample in [0u64, 1, 17, 999, u64::MAX] {
            let d = compute_byos_412_backoff(attempt, sample);
            assert!(d >= Duration::from_millis(BYOS_412_BACKOFF_MIN_MS));
            assert!(d <= Duration::from_millis(BYOS_412_BACKOFF_MAX_MS));
        }
    }

    let (mut state, root_key, kdf) = make_test_sync_state("412-retry-passphrase-1");
    state.records.bookmarks.insert(
        "bm-local".into(),
        SyncRecord {
            id: "bm-local".into(),
            updated_at: 2000,
            deleted: false,
            deleted_at: None,
            device_id: "dev-local".into(),
            payload: Some(SyncedBookmark {
                id: "bm-local".into(),
                title: "Local".into(),
                url: "https://local.example".into(),
                favicon: None,
                folder: "Bar".into(),
                created_at: 2000,
            }),
        },
    );

    let env_rev1 = seal_snapshot_with_root_key(
        &SyncSnapshot::default(),
        &root_key,
        kdf.clone(),
        "dev-remote",
        1,
        1000,
    )
    .unwrap();
    let bytes_rev1 = serde_json::to_vec(&env_rev1).unwrap();

    let mut snap_rev2 = SyncSnapshot::default();
    snap_rev2.bookmarks.insert(
        "bm-remote-2".into(),
        SyncRecord {
            id: "bm-remote-2".into(),
            updated_at: 3000,
            deleted: false,
            deleted_at: None,
            device_id: "dev-remote".into(),
            payload: Some(SyncedBookmark {
                id: "bm-remote-2".into(),
                title: "Remote2".into(),
                url: "https://remote2.example".into(),
                favicon: None,
                folder: "Bar".into(),
                created_at: 3000,
            }),
        },
    );
    let env_rev2 =
        seal_snapshot_with_root_key(&snap_rev2, &root_key, kdf.clone(), "dev-remote", 2, 3000)
            .unwrap();
    let bytes_rev2 = serde_json::to_vec(&env_rev2).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        // Attempt 0: GET rev 1 ("etag-1"), PUT with If-Match: "etag-1" -> 412
        let (mut s1, _) = listener.accept().unwrap();
        let _ = read_http_request(&mut s1);
        write_http_response(&mut s1, "200 OK", Some("\"etag-1\""), &bytes_rev1);

        let (mut s2, _) = listener.accept().unwrap();
        let (_, hdrs2, _) = read_http_request(&mut s2);
        assert_eq!(
            hdrs2.get("if-match").map(String::as_str),
            Some("\"etag-1\"")
        );
        assert_eq!(
            hdrs2.get("authorization").map(String::as_str),
            Some("Bearer secret-tok")
        );
        write_http_response(&mut s2, "412 Precondition Failed", None, b"");

        // Attempt 1: re-fetch rev 2 ("etag-2"), PUT with If-Match: "etag-2" -> 200 OK ("etag-3")
        let (mut s3, _) = listener.accept().unwrap();
        let _ = read_http_request(&mut s3);
        write_http_response(&mut s3, "200 OK", Some("\"etag-2\""), &bytes_rev2);

        let (mut s4, _) = listener.accept().unwrap();
        let (_, hdrs4, body4) = read_http_request(&mut s4);
        assert_eq!(
            hdrs4.get("if-match").map(String::as_str),
            Some("\"etag-2\"")
        );
        let uploaded: SyncEnvelope = serde_json::from_slice(&body4).unwrap();
        assert_eq!(uploaded.revision, 3);
        write_http_response(&mut s4, "200 OK", Some("\"etag-3\""), b"");
    });

    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(5))
        .build();
    let url = format!("http://{addr}/v1/sync/ns");
    let started = std::time::Instant::now();
    sync_with_byos_with_agent(
        &mut state,
        &root_key,
        &kdf,
        &agent,
        &url,
        Some("secret-tok"),
        4000,
    )
    .unwrap();
    assert!(started.elapsed() >= Duration::from_millis(BYOS_412_BACKOFF_MIN_MS));
    assert_eq!(state.revision, 3);
    assert_eq!(state.last_remote_revision, 3);
    assert_eq!(state.remote_etag.as_deref(), Some("\"etag-3\""));
    assert!(state.records.bookmarks.contains_key("bm-local"));
    assert!(state.records.bookmarks.contains_key("bm-remote-2"));

    server.join().unwrap();

    // Exhausting all 3 attempts with 412 must return a clear conflict error
    let env_rev3 =
        seal_snapshot_with_root_key(&snap_rev2, &root_key, kdf.clone(), "dev-remote", 3, 5000)
            .unwrap();
    let bytes_rev3 = serde_json::to_vec(&env_rev3).unwrap();
    let listener2 = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr2 = listener2.local_addr().unwrap();
    let server2 = std::thread::spawn(move || {
        for _ in 0..BYOS_PUT_MAX_ATTEMPTS {
            let (mut sg, _) = listener2.accept().unwrap();
            let _ = read_http_request(&mut sg);
            write_http_response(&mut sg, "200 OK", Some("\"etag-3\""), &bytes_rev3);
            let (mut sp, _) = listener2.accept().unwrap();
            let _ = read_http_request(&mut sp);
            write_http_response(&mut sp, "412 Precondition Failed", None, b"");
        }
    });
    let url2 = format!("http://{addr2}/v1/sync/ns");
    let err = sync_with_byos_with_agent(&mut state, &root_key, &kdf, &agent, &url2, None, 5000)
        .unwrap_err();
    assert!(err.contains("3 optimistic-lock retries"));
    server2.join().unwrap();
}

#[test]
fn multi_device_deterministic_pairing_push_pull_and_legacy_random_salt_compat() {
    let passphrase = "multi-device-sync-passphrase-2026";
    let (kdf_a, root_a, ns_a) = derive_sync_pairing_keys(passphrase, false).unwrap();
    let (kdf_b, root_b, ns_b) = derive_sync_pairing_keys(passphrase, false).unwrap();

    assert_eq!(kdf_a.salt, kdf_b.salt);
    assert_eq!(ns_a, ns_b);
    assert_eq!(*root_a, *root_b);
    assert!(constant_time_eq(&*root_a, &*root_b));
    assert!(!constant_time_eq(&*root_a, &[0u8; SYNC_KEY_LEN]));

    // Recovery secrets also normalize deterministically across devices (with/without dashes or lowercase)
    let rec = generate_recovery_secret();
    let rec_no_dashes = rec.replace('-', "").to_ascii_lowercase();
    let (_, rkey_1, rns_1) = derive_sync_pairing_keys(&rec, true).unwrap();
    let (_, rkey_2, rns_2) = derive_sync_pairing_keys(&rec_no_dashes, true).unwrap();
    assert_eq!(rns_1, rns_2);
    assert_eq!(*rkey_1, *rkey_2);

    // Device A sets up, adds bookmark, and pushes to BYOS server
    let mut state_a = SyncLocalState {
        device_id: "device-a".into(),
        kdf: Some(kdf_a.clone()),
        namespace_id: Some(ns_a.clone()),
        ..Default::default()
    };
    state_a.records.bookmarks.insert(
        "bm-shared".into(),
        SyncRecord {
            id: "bm-shared".into(),
            updated_at: 12_000,
            deleted: false,
            deleted_at: None,
            device_id: "device-a".into(),
            payload: Some(SyncedBookmark {
                id: "bm-shared".into(),
                title: "Shared Bookmark".into(),
                url: "https://shared.example.org".into(),
                favicon: None,
                folder: "Bar".into(),
                created_at: 12_000,
            }),
        },
    );

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        // 1. Device A GET -> 404
        let (mut s1, _) = listener.accept().unwrap();
        let (req1, hdr1, _) = read_http_request(&mut s1);
        assert!(req1.starts_with("GET "));
        assert_eq!(hdr1.get("x-aether-no-lan").map(String::as_str), Some("1"));
        write_http_response(&mut s1, "404 Not Found", None, b"");

        // 2. Device A PUT -> 200 OK and store uploaded bundle
        let (mut s2, _) = listener.accept().unwrap();
        let (req2, hdr2, body_a) = read_http_request(&mut s2);
        assert!(req2.starts_with("PUT "));
        assert_eq!(hdr2.get("x-aether-no-lan").map(String::as_str), Some("1"));
        write_http_response(&mut s2, "200 OK", Some("\"etag-a1\""), b"");

        // 3. Device B GET -> returns Device A's encrypted bundle
        let (mut s3, _) = listener.accept().unwrap();
        let (req3, _, _) = read_http_request(&mut s3);
        assert!(req3.starts_with("GET "));
        write_http_response(&mut s3, "200 OK", Some("\"etag-a1\""), &body_a);

        // 4. Device B PUT -> 200 OK
        let (mut s4, _) = listener.accept().unwrap();
        let (req4, _, body_b) = read_http_request(&mut s4);
        assert!(req4.starts_with("PUT "));
        write_http_response(&mut s4, "200 OK", Some("\"etag-b2\""), b"");
        (body_a, body_b)
    });

    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(5))
        .build();
    let url = format!("http://{addr}/v1/sync/{ns_a}");

    sync_with_byos_with_agent_opts(
        &mut state_a,
        &root_a,
        ByosSyncOpts {
            kdf: &kdf_a,
            agent: &agent,
            url: &url,
            bearer_token: None,
            no_lan_header: true,
            now_ms: 15_000,
        },
    )
    .unwrap();

    // Device B starts completely fresh with only the same passphrase
    let mut state_b = SyncLocalState {
        device_id: "device-b".into(),
        kdf: Some(kdf_b.clone()),
        namespace_id: Some(ns_b.clone()),
        ..Default::default()
    };
    let url_b = format!("http://{addr}/v1/sync/{ns_b}");
    sync_with_byos_with_agent_opts(
        &mut state_b,
        &root_b,
        ByosSyncOpts {
            kdf: &kdf_b,
            agent: &agent,
            url: &url_b,
            bearer_token: None,
            no_lan_header: true,
            now_ms: 16_000,
        },
    )
    .unwrap();

    let (body_a, body_b) = server.join().unwrap();
    assert_eq!(state_b.revision, 2);
    assert!(state_b.records.bookmarks.contains_key("bm-shared"));
    // Fresh random AES-GCM nonces per push even with identical passphrase/root_key
    let env_a: SyncEnvelope = serde_json::from_slice(&body_a).unwrap();
    let env_b: SyncEnvelope = serde_json::from_slice(&body_b).unwrap();
    assert_ne!(env_a.nonce, env_b.nonce);
    assert_eq!(env_a.namespace_id, env_b.namespace_id);

    // Legacy random-salt bundle still decrypts cleanly via open_envelope_with_passphrase
    let legacy_salt = random_sync_salt();
    let legacy_kdf = SyncKdfMeta::new_scrypt(&legacy_salt);
    let legacy_root = derive_sync_root_key(
        passphrase,
        &legacy_salt,
        legacy_kdf.log_n,
        legacy_kdf.r,
        legacy_kdf.p,
    )
    .unwrap();
    let legacy_env = seal_snapshot_with_root_key(
        &state_a.records,
        &legacy_root,
        legacy_kdf,
        "legacy-dev",
        9,
        20_000,
    )
    .unwrap();
    let opened_legacy = open_envelope_with_passphrase(&legacy_env, passphrase, false).unwrap();
    assert!(opened_legacy.bookmarks.contains_key("bm-shared"));
}

#[test]
fn sync_with_byos_skips_os_dns_for_any_proxy_and_blocks_literal_lan_ips() {
    let (mut state, root_key, _) = make_test_sync_state("proxy-no-dns-leak-pass");

    // Even for any non-Tor proxy, literal private/loopback endpoints are rejected locally
    let err_local = sync_with_byos(
        &mut state,
        &root_key,
        "https://127.0.0.1/sync",
        None,
        Some("http://127.0.0.1:1"),
        1000,
    )
    .unwrap_err();
    assert!(err_local.contains("SSRF"));

    // Any active proxy MUST NOT perform OS ToSocketAddrs on clearnet hostname:
    // connecting to dead local proxy port fails with transport error, NOT "Failed to resolve sync endpoint DNS"
    let err_proxy = sync_with_byos(
        &mut state,
        &root_key,
        "https://unresolvable-hostname.invalid/sync",
        None,
        Some("http://127.0.0.1:1"),
        1000,
    )
    .unwrap_err();
    assert!(
        !err_proxy.contains("Failed to resolve sync endpoint DNS"),
        "unexpected OS DNS leak when proxy active: {err_proxy}"
    );
}
