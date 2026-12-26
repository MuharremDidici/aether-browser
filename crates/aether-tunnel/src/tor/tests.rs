use super::bootstrap::BootstrappingGuard;
use super::*;

#[test]
fn per_origin_isolation_tokens_isolate_sites_and_rotate_with_epoch_broadcast() {
    let dir = std::env::temp_dir().join(format!("aether-tor-iso-{}", std::process::id()));
    let engine = TorEngine::new(dir);
    let rx = engine.subscribe_circuit_epoch();
    assert_eq!(*rx.borrow(), 1);
    assert_eq!(engine.circuit_generation(), 1);

    let tok_a1 = engine.isolation_token_for("alpha.example");
    let tok_a2 = engine.isolation_token_for("ALPHA.EXAMPLE.");
    let tok_sub = engine.isolation_token_for("api.kick.com");
    let tok_root = engine.isolation_token_for("kick.com");
    let tok_files = engine.isolation_token_for("files.kick.com");
    let tok_b = engine.isolation_token_for("beta.example");

    assert_eq!(tok_a1, tok_a2);
    assert_eq!(tok_root, tok_sub);
    assert_eq!(tok_root, tok_files);
    assert_ne!(tok_a1, tok_b);
    assert_ne!(tok_root, tok_b);

    let next_gen = engine.rotate_circuit();
    assert_eq!(next_gen, 2);
    assert_eq!(engine.circuit_generation(), 2);
    assert_eq!(*rx.borrow(), 2);
    let tok_a_after = engine.isolation_token_for("alpha.example");
    assert_ne!(tok_a1, tok_a_after);

    // Invalidating one host rotates only its eTLD+1 site circuit, leaving others intact.
    let tok_kick_before = engine.isolation_token_for("kick.com");
    let tok_other_before = engine.isolation_token_for("example.com");
    engine.invalidate_isolation_host("api.kick.com");
    assert_ne!(engine.isolation_token_for("kick.com"), tok_kick_before);
    assert_eq!(engine.isolation_token_for("example.com"), tok_other_before);

    assert!(engine.set_exit_country("ca"));
    assert_eq!(engine.exit_country(), "CA");
    assert_eq!(engine.circuit_generation(), 3);
    assert!(!engine.set_exit_country("CA"));
    assert!(engine.set_exit_country("invalid-country"));
    assert_eq!(engine.exit_country(), "");
    assert_eq!(engine.circuit_generation(), 4);

    // Multi-tenant PaaS suffixes must isolate distinct tenants onto separate Tor circuits
    let gh_alice = engine.isolation_token_for("alice.github.io");
    let gh_bob = engine.isolation_token_for("bob.github.io");
    assert_ne!(gh_alice, gh_bob);
    let s3_a = engine.isolation_token_for("bucket1.s3.amazonaws.com");
    let s3_b = engine.isolation_token_for("bucket2.s3.amazonaws.com");
    assert_ne!(s3_a, s3_b);
}

#[tokio::test]
async fn pause_and_shutdown_abort_active_bootstrap_handle() {
    let dir = std::env::temp_dir().join(format!("aether-tor-abort-{}", std::process::id()));
    let engine = TorEngine::new(dir);

    let handle = tokio::spawn(async {
        tokio::time::sleep(Duration::from_secs(60)).await;
    });
    {
        let mut guard = engine.bootstrap_abort.lock().unwrap();
        *guard = Some((0, handle.abort_handle()));
    }
    engine.pause();
    let res = handle.await;
    assert!(res.is_err() && res.unwrap_err().is_cancelled());

    let handle2 = tokio::spawn(async {
        tokio::time::sleep(Duration::from_secs(60)).await;
    });
    {
        let mut guard = engine.bootstrap_abort.lock().unwrap();
        *guard = Some((0, handle2.abort_handle()));
    }
    engine.shutdown();
    let res2 = handle2.await;
    assert!(res2.is_err() && res2.unwrap_err().is_cancelled());
}

#[tokio::test]
async fn standby_tor_restores_connected_status_when_resumed() {
    let dir = std::env::temp_dir().join(format!("aether-tor-standby-{}", std::process::id()));
    let engine = Arc::new(TorEngine::new(dir));
    engine.ready.store(true, Ordering::Release);
    engine.bootstrap_percent.store(100, Ordering::Release);
    engine.pause();
    assert_eq!(engine.snapshot().status_text, "Tor standby");

    let notified = Arc::new(AtomicBool::new(false));
    let notified_cb = Arc::clone(&notified);
    engine.ensure_bootstrap(
        &tokio::runtime::Handle::current(),
        Arc::new(move || {
            notified_cb.store(true, Ordering::Release);
        }),
    );
    assert!(notified.load(Ordering::Acquire));
    assert_eq!(engine.snapshot().status_text, "Tor connected");
    assert_eq!(engine.snapshot().bootstrap_percent, 100);
}

#[test]
fn exit_country_rejects_invalid_iso_codes_and_bootstrapping_guard_resets_on_drop() {
    let dir = std::env::temp_dir().join(format!("aether-tor-cc-{}", std::process::id()));
    let engine = Arc::new(TorEngine::new(dir));

    assert!(engine.try_set_exit_country("de").unwrap());
    assert_eq!(engine.exit_country(), "DE");
    assert!(engine.try_set_exit_country("USA").is_err());
    assert!(engine.try_set_exit_country("12").is_err());
    assert!(engine.try_set_exit_country("invalid").is_err());
    // Invalid call must not clobber existing valid exit country
    assert_eq!(engine.exit_country(), "DE");
    assert!(engine.try_set_exit_country("").unwrap());
    assert_eq!(engine.exit_country(), "");

    let gen = engine.generation.load(Ordering::Acquire);
    engine.bootstrapping.store(true, Ordering::Release);
    {
        let _guard = BootstrappingGuard {
            engine: Arc::clone(&engine),
            gen,
        };
        assert!(engine.bootstrapping.load(Ordering::Acquire));
    }
    assert!(!engine.bootstrapping.load(Ordering::Acquire));
}

#[test]
fn first_party_isolation_scopes_circuits_by_top_site_with_dest_fallback() {
    let dir = std::env::temp_dir().join(format!("aether-tor-fpi-{}", std::process::id()));
    let engine = TorEngine::new(dir);

    // Same third-party CDN under two different first-party sites gets distinct Tor circuits
    let tok_site_a =
        engine.isolation_token_for_request("cdn.jsdelivr.net", Some("https://site-a.com/app"));
    let tok_site_b = engine.isolation_token_for_request("cdn.jsdelivr.net", Some("site-b.com"));
    assert_ne!(tok_site_a, tok_site_b);

    // Different third-party hosts under the same first-party site share one Tor circuit
    let tok_api_on_a =
        engine.isolation_token_for_request("api.metrics.org", Some("sub.site-a.com:8443"));
    assert_eq!(tok_site_a, tok_api_on_a);

    // Missing or invalid first-party header falls back cleanly to destination eTLD+1
    let tok_dest_only = engine.isolation_token_for_request("api.example.org", None);
    let tok_dest_empty = engine.isolation_token_for_request("www.example.org", Some("   "));
    let tok_dest_invalid =
        engine.isolation_token_for_request("static.example.org", Some("not a host!"));
    assert_eq!(tok_dest_only, tok_dest_empty);
    assert_eq!(tok_dest_only, tok_dest_invalid);
}

#[test]
fn bridge_discovery_classifies_all_transports_and_validates_cache() {
    let obfs4 = "Bridge obfs4 192.0.2.10:443 AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA cert=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA iat-mode=0";
    let webtunnel = "Bridge webtunnel 192.0.2.11:443 BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB url=https://bridge.example.net/secret";
    let snowflake = "Bridge snowflake 192.0.2.3:80 CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC fingerprint=CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC url=https://snowflake-broker.torproject.net.global.prod.fastly.net/ front=cdn.sstatic.net ice=stun:stun.l.google.com:19302";
    let meek = "Bridge meek_lite 192.0.2.4:443 DDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDD url=https://meek.azureedge.net/ front=ajax.aspnetcdn.com";
    let conjure = "Bridge conjure 192.0.2.5:443 EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE fronts=cdn.example.com";

    assert_eq!(
        classify_bridge_transport(obfs4).unwrap().1,
        TorBridgeTransport::Obfs4
    );
    assert_eq!(
        classify_bridge_transport(webtunnel).unwrap().1,
        TorBridgeTransport::WebTunnel
    );
    assert_eq!(
        classify_bridge_transport(snowflake).unwrap().1,
        TorBridgeTransport::Snowflake
    );
    assert_eq!(
        classify_bridge_transport(meek).unwrap().1,
        TorBridgeTransport::MeekLite
    );
    assert_eq!(
        classify_bridge_transport(conjure).unwrap().1,
        TorBridgeTransport::Conjure
    );
    assert!(classify_bridge_transport("Bridge obfs4 bad\x07line").is_err());

    // State machine: probe -> stall -> censored fallback -> fetch -> install -> cache roundtrip
    let mut discovery = TorBridgeDiscovery::new().with_probe_thresholds(5_000, 25, 60_000);
    assert!(matches!(
        discovery.start_probe(1_000),
        BridgeDiscoveryState::ProbingDirect {
            started_at_ms: 1_000
        }
    ));
    // Before timeout: stays probing
    assert!(matches!(
        discovery.record_probe_progress(10, 4_000),
        BridgeDiscoveryState::ProbingDirect { .. }
    ));
    // Past 5s timeout with <25% progress: triggers CensoredFallback
    assert!(matches!(
        discovery.record_probe_progress(10, 6_500),
        BridgeDiscoveryState::CensoredFallback { .. }
    ));

    let next_tp = discovery.begin_bridge_fetch(None).unwrap();
    assert_eq!(next_tp, TorBridgeTransport::WebTunnel);
    let fallback_tp = discovery.begin_bridge_fetch(None).unwrap();
    assert_eq!(fallback_tp, TorBridgeTransport::Snowflake);

    let installed = discovery
        .install_discovered_bridges(
            &[
                webtunnel.into(),
                obfs4.into(),
                snowflake.into(),
                "invalid-garbage-line".into(),
            ],
            7_000,
        )
        .unwrap();
    assert_eq!(installed.len(), 3);
    assert!(matches!(
        discovery.state(),
        BridgeDiscoveryState::BridgesReady {
            active_transport: TorBridgeTransport::WebTunnel,
            bridge_count: 3
        }
    ));
    assert!(discovery.mark_bridge_success(obfs4, 7_500));

    let serialized = discovery.serialize_cache(7_500).unwrap();
    let mut reloaded = TorBridgeDiscovery::new();
    assert_eq!(
        reloaded
            .load_and_validate_cache(&serialized, 8_000)
            .unwrap(),
        3
    );
    assert_eq!(
        reloaded.cached_bridges_for(TorBridgeTransport::Obfs4).len(),
        1
    );

    // Expired cache rejected
    let mut expired = TorBridgeDiscovery::new();
    assert!(expired
        .load_and_validate_cache(&serialized, 100_000)
        .is_err());

    // Tampered transport classification rejected
    let mut tampered_val: serde_json::Value = serde_json::from_str(&serialized).unwrap();
    tampered_val["bridges"][0]["transport"] = serde_json::json!("conjure");
    let mut mismatched = TorBridgeDiscovery::new();
    assert!(mismatched
        .load_and_validate_cache(&tampered_val.to_string(), 8_000)
        .is_err());
}

#[test]
fn workspace_isolation_keeps_distinct_tokens_and_handles_full_url_first_party() {
    let dir = std::env::temp_dir().join(format!("aether-tor-ws-iso-{}", std::process::id()));
    let engine = TorEngine::new(dir);

    // (a) ws-work and ws-research visiting https://example.com get distinct IsolationTokens
    let tok_work = engine.isolation_token_for_request_in_workspace(
        "https://example.com",
        None,
        Some("ws-work"),
    );
    let tok_research = engine.isolation_token_for_request_in_workspace(
        "https://example.com",
        None,
        Some("ws-research"),
    );
    let tok_global =
        engine.isolation_token_for_request_in_workspace("https://example.com", None, None);
    assert_ne!(tok_work, tok_research);
    assert_ne!(tok_work, tok_global);
    assert_ne!(tok_research, tok_global);

    // Same workspace + same registrable site shares the same circuit token (case-insensitive)
    let tok_work_sub =
        engine.isolation_token_for_request_in_workspace("api.example.com", None, Some("WS-WORK"));
    assert_eq!(tok_work, tok_work_sub);

    // (b) Full URL X-Aether-First-Party stays isolated per workspace instead of failing Url::parse
    let fp_work_cdn = engine.isolation_token_for_request_in_workspace(
        "cdn.thirdparty.net",
        Some("https://example.com/page"),
        Some("ws-work"),
    );
    let fp_research_cdn = engine.isolation_token_for_request_in_workspace(
        "cdn.thirdparty.net",
        Some("https://example.com/page"),
        Some("ws-research"),
    );
    assert_ne!(fp_work_cdn, fp_research_cdn);
    assert_eq!(fp_work_cdn, tok_work);
    assert_eq!(fp_research_cdn, tok_research);

    // Invalidating ws-work leaves ws-research untouched
    engine.invalidate_isolation_request_for_workspace(
        "cdn.thirdparty.net",
        Some("https://example.com/page"),
        Some("ws-work"),
    );
    assert_ne!(
        engine.isolation_token_for_request_in_workspace(
            "https://example.com",
            None,
            Some("ws-work"),
        ),
        tok_work
    );
    assert_eq!(
        engine.isolation_token_for_request_in_workspace(
            "https://example.com",
            None,
            Some("ws-research"),
        ),
        tok_research
    );

    // (c) Per-workspace exit country override takes effect over global country
    assert_eq!(resolve_exit_country("DE", Some("fi")).unwrap(), "FI");
    assert_eq!(resolve_exit_country("DE", Some("  ")).unwrap(), "DE");
    assert_eq!(resolve_exit_country("DE", None).unwrap(), "DE");
    assert_eq!(resolve_exit_country("", Some("ch")).unwrap(), "CH");
    assert!(resolve_exit_country("DE", Some("INVALID")).is_err());
}

#[test]
fn pt_binary_resolver_enforces_containment_and_rejects_missing_traversal_and_symlinks() {
    use super::bridges::{is_strictly_contained_with_sep, resolve_pt_binary_file};

    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let base = std::env::temp_dir().join(format!("aether-pt-sec-{}-{nonce}", std::process::id()));
    let data_dir = base.join("data");
    let exe_dir = base.join("exe");
    let outside_dir = base.join("outside");
    let sibling_dir = data_dir.join("pt-evil");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&exe_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    std::fs::create_dir_all(&sibling_dir).unwrap();

    let bin_name = if cfg!(target_os = "windows") {
        "obfs4proxy.exe"
    } else {
        "obfs4proxy"
    };

    // Missing PT binary fails cleanly with clear error (never falls back to PATH/unqualified name)
    let missing_err = resolve_pt_binary_path(&data_dir, Some(&exe_dir), "obfs4")
        .expect_err("missing PT binary must error");
    assert!(missing_err.contains("not found"));

    // Unknown transport and traversal names rejected
    assert!(resolve_pt_binary_path(&data_dir, Some(&exe_dir), "../obfs4proxy").is_err());
    assert!(resolve_pt_binary_path(&data_dir, Some(&exe_dir), "unknown-pt").is_err());
    assert!(resolve_pt_binary_file(&data_dir, Some(&exe_dir), "../obfs4proxy.exe").is_err());
    assert!(resolve_pt_binary_file(&data_dir, Some(&exe_dir), "sub/obfs4proxy.exe").is_err());
    assert!(resolve_pt_binary_file(&data_dir, Some(&exe_dir), "evil.exe").is_err());

    // Sibling prefix trick (`<data_dir>/pt-evil`) must not match `<data_dir>/pt`
    let canon_data = std::fs::canonicalize(&data_dir).unwrap();
    let canon_sibling = std::fs::canonicalize(&sibling_dir).unwrap();
    assert!(!is_strictly_contained_with_sep(
        &canon_data.join("pt"),
        &canon_sibling
    ));

    // Symlink/junction rejection for <data_dir>/pt or <data_dir>/pt/<bin>
    let outside_bin = outside_dir.join(bin_name);
    std::fs::write(&outside_bin, b"stub").unwrap();
    let pt_dir = data_dir.join("pt");
    std::fs::create_dir_all(&pt_dir).unwrap();
    let link_path = pt_dir.join(bin_name);

    #[cfg(unix)]
    let symlink_created = std::os::unix::fs::symlink(&outside_bin, &link_path).is_ok();
    #[cfg(windows)]
    let symlink_created = std::os::windows::fs::symlink_file(&outside_bin, &link_path).is_ok();

    if symlink_created {
        let sym_err = resolve_pt_binary_path(&data_dir, Some(&exe_dir), "obfs4")
            .expect_err("symlink PT binary must be rejected");
        assert!(sym_err.contains("symlink") || sym_err.contains("reparse"));
        let _ = std::fs::remove_file(&link_path);
    }

    // Valid regular file inside <exe_dir>/pt resolves to its canonical absolute path
    let exe_pt_dir = exe_dir.join("pt");
    std::fs::create_dir_all(&exe_pt_dir).unwrap();
    let valid_exe_bin = exe_pt_dir.join(bin_name);
    std::fs::write(&valid_exe_bin, b"stub").unwrap();
    let resolved = resolve_pt_binary_path(&data_dir, Some(&exe_dir), "obfs4").unwrap();
    assert!(resolved.is_absolute());
    assert_eq!(resolved, std::fs::canonicalize(&valid_exe_bin).unwrap());

    // <exe_dir>/pt takes precedence over user-writable <data_dir>/pt (prevents shadowing).
    let valid_data_bin = pt_dir.join(bin_name);
    std::fs::write(&valid_data_bin, b"stub-data").unwrap();
    let resolved_pref = resolve_pt_binary_path(&data_dir, Some(&exe_dir), "obfs4").unwrap();
    assert_eq!(
        resolved_pref,
        std::fs::canonicalize(&valid_exe_bin).unwrap()
    );

    // Pre-launch SHA-256 verification hook accepts matching digest and rejects mismatch.
    let nist_abc_path = base.join("nist-abc.bin");
    std::fs::write(&nist_abc_path, b"abc").unwrap();
    assert_eq!(
        super::bridges::sha256_file_hex(&nist_abc_path).unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let expected_exe_sha = super::bridges::sha256_file_hex(&valid_exe_bin).unwrap();
    assert!(super::bridges::verify_pt_binary_file(&valid_exe_bin, Some(&expected_exe_sha)).is_ok());
    assert!(super::bridges::verify_pt_binary_file(&valid_exe_bin, Some(&"0".repeat(64))).is_err());
    assert!(super::bridges::resolve_pt_binary_path_with_verifier(
        &data_dir,
        Some(&exe_dir),
        "obfs4",
        |p| super::bridges::verify_pt_binary_file(p, Some(&"f".repeat(64))),
    )
    .is_err());

    // Falls back to <data_dir>/pt only when <exe_dir>/pt lacks the binary AND ACL is trusted
    // on parent <data_dir>, <data_dir>/pt, and the PT binary itself.
    let _ = std::fs::remove_file(&valid_exe_bin);
    #[cfg(target_os = "windows")]
    {
        // Deterministically grant an untrusted BUILTIN\Users (*S-1-5-32-545) write ACE rather
        // than relying on host %TEMP% ACLs (GitHub windows-latest runners have clean user-only
        // %TEMP% ACLs).
        super::bridges::grant_untrusted_write_acl_for_test(&data_dir, true).unwrap();
        super::bridges::grant_untrusted_write_acl_for_test(&pt_dir, true).unwrap();
        super::bridges::grant_untrusted_write_acl_for_test(&valid_data_bin, false).unwrap();

        // Untrusted write ACEs on <data_dir>, <data_dir>/pt, and binary -> must fail closed.
        assert!(resolve_pt_binary_path(&data_dir, Some(&exe_dir), "obfs4").is_err());

        super::bridges::restrict_dir_acl_for_test(&pt_dir).unwrap();
        super::bridges::restrict_file_acl_for_test(&valid_data_bin).unwrap();
        // Parent `<data_dir>` still has an untrusted write ACE -> must still fail closed!
        assert!(resolve_pt_binary_path(&data_dir, Some(&exe_dir), "obfs4").is_err());

        // Restricting `<data_dir>` clears the last untrusted write ACE -> resolution succeeds.
        super::bridges::restrict_dir_acl_for_test(&data_dir).unwrap();
    }
    let resolved_data = resolve_pt_binary_path(&data_dir, Some(&exe_dir), "obfs4").unwrap();
    assert_eq!(
        resolved_data,
        std::fs::canonicalize(&valid_data_bin).unwrap()
    );

    // Oversized bridge cache file is rejected before full read.
    let big_cache = base.join("big-bridge-cache.json");
    std::fs::write(&big_cache, vec![b' '; 300 * 1024]).unwrap();
    let mut disc = TorBridgeDiscovery::new();
    assert!(disc.load_cache_from_path(&big_cache, 1_000).is_err());

    let _ = std::fs::remove_dir_all(&base);
}
