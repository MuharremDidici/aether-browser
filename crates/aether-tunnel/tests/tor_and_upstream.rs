mod common;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use aether_tunnel::proxy::relay_bidirectional_with_timeout;
use aether_tunnel::upstream::{connect_via_upstream, parse_upstream_proxy_url};
use aether_tunnel::{TunnelConnectionState, TunnelManager, TunnelMode, TunnelRuntimeConfig};
use common::{read_http_response_head, TempDirGuard};

#[test]
fn tor_mode_enforces_fail_closed_503_and_blocks_lan_ssrf_targets() {
    let data_dir = TempDirGuard::new("tor-fail-closed");

    let mgr = TunnelManager::start(
        &data_dir,
        TunnelMode::Off,
        TunnelRuntimeConfig::default(),
        "cloudflare",
        "",
        Arc::new(|_| {}),
    )
    .expect("TunnelManager::start");

    // Switch to Tor mode; Tor is not bootstrapped yet so public targets MUST fail closed with 503
    let status = mgr.set_mode(TunnelMode::Tor).expect("set_mode(Tor)");
    assert_eq!(status.mode, TunnelMode::Tor);
    assert!(matches!(
        status.state,
        TunnelConnectionState::Connecting | TunnelConnectionState::Error
    ));

    // Even if a local listener exists on 127.0.0.1, Tor mode with block_lan_in_tor=true MUST reject it (403)
    let lan_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let lan_port = lan_listener.local_addr().unwrap().port();

    for target in [
        format!("127.0.0.1:{lan_port}"),
        "localhost:8080".to_string(),
        "192.168.1.10:443".to_string(),
        "169.254.169.254:80".to_string(),
        "printer.local:80".to_string(),
        "[::1]:8080".to_string(),
    ] {
        let mut client =
            TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], mgr.proxy_port()))).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write!(
            client,
            "CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n"
        )
        .unwrap();
        let head = read_http_response_head(&mut client);
        assert!(
            head.starts_with("HTTP/1.1 403 "),
            "expected 403 Forbidden for LAN/SSRF target {target}, got: {head}"
        );
    }

    // Public domain MUST fail closed with 503 Service Unavailable (never fall back to direct/FastDpi)
    let mut public_client =
        TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], mgr.proxy_port()))).unwrap();
    public_client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        public_client,
        "CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n"
    )
    .unwrap();
    let public_head = read_http_response_head(&mut public_client);
    assert!(
        public_head.starts_with("HTTP/1.1 503 "),
        "expected fail-closed 503 Service Unavailable in Tor mode, got: {public_head}"
    );

    // Circuit rotation succeeds cleanly
    mgr.new_tor_circuit().expect("new_tor_circuit");

    // test_connection in unbootstrapped Tor mode returns ok=false
    let test_res = mgr.test_connection();
    assert!(!test_res.ok);
    assert_eq!(test_res.mode, TunnelMode::Tor);

    drop(lan_listener);
    mgr.shutdown();
}

#[test]
fn runtime_mode_switch_closes_stale_pooled_tunnel_and_tracks_tor_telemetry() {
    let data_dir = TempDirGuard::new("mode-switch");
    let mgr = TunnelManager::start(
        &data_dir,
        TunnelMode::Off,
        TunnelRuntimeConfig::default(),
        "cloudflare",
        "",
        Arc::new(|_| {}),
    )
    .expect("TunnelManager::start");

    // In Off mode, rotate_tor_circuit returns 0 (not active)
    assert_eq!(mgr.rotate_tor_circuit().unwrap(), 0);

    // Open a persistent keep-alive CONNECT tunnel in Off mode
    let silent_upstream = TcpListener::bind("127.0.0.1:0").unwrap();
    let up_port = silent_upstream.local_addr().unwrap().port();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let hold_thread = std::thread::spawn(move || {
        if let Ok((_sock, _)) = silent_upstream.accept() {
            let _ = stop_rx.recv_timeout(Duration::from_secs(5));
        }
    });

    let mut pooled_client =
        TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], mgr.proxy_port()))).unwrap();
    pooled_client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    write!(
        pooled_client,
        "CONNECT 127.0.0.1:{up_port} HTTP/1.1\r\nHost: 127.0.0.1:{up_port}\r\n\r\n"
    )
    .unwrap();
    let head = read_http_response_head(&mut pooled_client);
    assert!(head.starts_with("HTTP/1.1 200 "), "got: {head}");

    // Switching to Tor MUST close the pre-Tor pooled tunnel immediately (zero bypass leak!)
    mgr.set_mode(TunnelMode::Tor).expect("set_mode(Tor)");
    let mut probe = [0u8; 16];
    let read_res = pooled_client.read(&mut probe);
    assert!(
        matches!(read_res, Ok(0) | Err(_)),
        "stale pre-Tor tunnel should be closed on mode switch, got: {read_res:?}"
    );

    // Triggering a LAN/SSRF block in Tor mode increments blocked_leaks telemetry
    let mut lan_client =
        TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], mgr.proxy_port()))).unwrap();
    lan_client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        lan_client,
        "CONNECT 192.168.0.1:443 HTTP/1.1\r\nHost: 192.168.0.1:443\r\n\r\n"
    )
    .unwrap();
    let lan_head = read_http_response_head(&mut lan_client);
    assert!(lan_head.starts_with("HTTP/1.1 403 "), "got: {lan_head}");
    assert!(mgr.status().blocked_leaks >= 1);

    // Rotating Tor circuit increments tor_circuit_generation
    let gen_before = mgr.status().tor_circuit_generation;
    let gen_after = mgr.rotate_tor_circuit().expect("rotate_tor_circuit");
    assert_eq!(gen_after, gen_before + 1);
    assert_eq!(mgr.status().tor_circuit_generation, gen_after);

    mgr.shutdown();
    let _ = stop_tx.send(());
    hold_thread.join().unwrap();
}

#[test]
fn proxy_mode_routes_through_socks5_and_fails_closed_when_unconfigured() {
    let data_dir = TempDirGuard::new("custom-proxy");
    let mgr = TunnelManager::start(
        &data_dir,
        TunnelMode::Proxy,
        TunnelRuntimeConfig::default(),
        "cloudflare",
        "",
        Arc::new(|_| {}),
    )
    .expect("start in Proxy mode without URL");

    let init_status = mgr.status();
    assert_eq!(init_status.mode, TunnelMode::Proxy);
    assert_eq!(init_status.state, TunnelConnectionState::Error);
    assert!(init_status.custom_proxy_display.is_empty());

    // Without custom_proxy_url, switchboard MUST fail closed with 503.
    let mut unconf_client =
        TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], mgr.proxy_port()))).unwrap();
    unconf_client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        unconf_client,
        "CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n"
    )
    .unwrap();
    let head = read_http_response_head(&mut unconf_client);
    assert!(head.starts_with("HTTP/1.1 503 "), "got: {head}");
    drop(unconf_client);

    // Start mock SOCKS5 server forwarding to a local echo TCP target.
    let target_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let target_port = target_listener.local_addr().unwrap().port();
    let target_handle = std::thread::spawn(move || {
        let (mut conn, _) = target_listener.accept().unwrap();
        let mut buf = [0u8; 9];
        conn.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"KICK_PASS");
        conn.write_all(b"OK_PROXIED").unwrap();
        conn.flush().unwrap();
    });

    let socks_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let socks_port = socks_listener.local_addr().unwrap().port();
    let socks_handle = std::thread::spawn(move || {
        let (mut s, _) = socks_listener.accept().unwrap();
        let mut greet = [0u8; 3];
        s.read_exact(&mut greet).unwrap();
        assert_eq!(greet, [0x05, 0x01, 0x00]);
        s.write_all(&[0x05, 0x00]).unwrap();

        let mut req = [0u8; 10];
        s.read_exact(&mut req).unwrap();
        assert_eq!(&req[..4], &[0x05, 0x01, 0x00, 0x01]);
        s.write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 0])
            .unwrap();

        let mut up = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], target_port))).unwrap();
        let mut payload = [0u8; 9];
        s.read_exact(&mut payload).unwrap();
        up.write_all(&payload).unwrap();
        up.flush().unwrap();
        let mut reply = [0u8; 10];
        up.read_exact(&mut reply).unwrap();
        s.write_all(&reply).unwrap();
        s.flush().unwrap();
    });

    let next = mgr.update_config(TunnelRuntimeConfig {
        mode: "proxy".into(),
        custom_proxy_url: format!("socks5://127.0.0.1:{socks_port}"),
        ..TunnelRuntimeConfig::default()
    });
    assert_eq!(next.state, TunnelConnectionState::Connected);
    assert_eq!(
        next.custom_proxy_display,
        format!("socks5://127.0.0.1:{socks_port}")
    );

    let mut client =
        TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], mgr.proxy_port()))).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        client,
        "CONNECT 127.0.0.1:{target_port} HTTP/1.1\r\nHost: 127.0.0.1:{target_port}\r\n\r\n"
    )
    .unwrap();
    let ok_head = read_http_response_head(&mut client);
    assert!(ok_head.starts_with("HTTP/1.1 200 "), "got: {ok_head}");
    client.write_all(b"KICK_PASS").unwrap();
    client.flush().unwrap();
    let mut out = [0u8; 10];
    client.read_exact(&mut out).unwrap();
    assert_eq!(&out, b"OK_PROXIED");

    socks_handle.join().unwrap();
    target_handle.join().unwrap();
    mgr.shutdown();
}

#[test]
fn shared_bidirectional_timeout_keeps_asymmetric_stream_alive_and_closes_when_both_idle() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        // 1. Asymmetric active download > idle_timeout: client sends nothing while upstream
        // streams 6 chunks spaced 45ms apart (270ms > 120ms idle_timeout).
        let (mut client_app, mut client_proxy) = tokio::io::duplex(1024);
        let (mut upstream_proxy, mut upstream_app) = tokio::io::duplex(1024);
        let bytes = Arc::new(AtomicU64::new(0));
        let bytes_ref = Arc::clone(&bytes);

        let relay_task = tokio::spawn(async move {
            relay_bidirectional_with_timeout(
                &mut client_proxy,
                &mut upstream_proxy,
                &bytes_ref,
                Duration::from_millis(120),
            )
            .await
        });

        let sender_task = tokio::spawn(async move {
            for i in 0..6u8 {
                tokio::time::sleep(Duration::from_millis(45)).await;
                upstream_app.write_all(&[b'A' + i; 16]).await.unwrap();
                upstream_app.flush().await.unwrap();
            }
            drop(upstream_app);
        });

        let mut received = Vec::new();
        client_app.read_to_end(&mut received).await.unwrap();
        sender_task.await.unwrap();
        relay_task.await.unwrap().unwrap();
        assert_eq!(received.len(), 96);
        assert_eq!(bytes.load(Ordering::Relaxed), 96);

        // 2. Both directions silent -> closes cleanly around idle_timeout
        let (client_app2, mut client_proxy2) = tokio::io::duplex(256);
        let (mut upstream_proxy2, _upstream_app2) = tokio::io::duplex(256);
        let bytes2 = AtomicU64::new(0);
        let started = std::time::Instant::now();
        relay_bidirectional_with_timeout(
            &mut client_proxy2,
            &mut upstream_proxy2,
            &bytes2,
            Duration::from_millis(90),
        )
        .await
        .unwrap();
        let elapsed = started.elapsed();
        assert!(elapsed >= Duration::from_millis(75));
        assert!(elapsed < Duration::from_secs(1));
        drop(client_app2);
    });
}

#[test]
fn socks5_client_rejects_unrequested_auth_method_and_invalid_auth_version() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        let doh = aether_tunnel::doh::DohResolver::new("cloudflare", "");

        // 1. Server replies auth method 0x02 when client offered only 0x00 (no credentials)
        let l1 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let p1 = l1.local_addr().unwrap().port();
        let h1 = tokio::spawn(async move {
            let (mut sock, _) = l1.accept().await.unwrap();
            let mut greet = [0u8; 3];
            sock.read_exact(&mut greet).await.unwrap();
            assert_eq!(greet, [0x05, 0x01, 0x00]);
            sock.write_all(&[0x05, 0x02]).await.unwrap();
        });
        let cfg1 = parse_upstream_proxy_url(&format!("socks5://127.0.0.1:{p1}")).unwrap();
        let err1 = connect_via_upstream(&cfg1, "example.com", 443, &doh, 47189)
            .await
            .err()
            .expect("must reject 0x02 when no credentials configured");
        assert!(err1.contains("no credentials"), "got: {err1}");
        h1.await.unwrap();

        // 2. Server replies invalid RFC 1929 subnegotiation version (0x02 != 0x01)
        let l2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let p2 = l2.local_addr().unwrap().port();
        let h2 = tokio::spawn(async move {
            let (mut sock, _) = l2.accept().await.unwrap();
            let mut greet = [0u8; 4];
            sock.read_exact(&mut greet).await.unwrap();
            sock.write_all(&[0x05, 0x02]).await.unwrap();
            let mut hdr = [0u8; 2];
            sock.read_exact(&mut hdr).await.unwrap();
            let mut rest = vec![0u8; hdr[1] as usize + 1];
            sock.read_exact(&mut rest).await.unwrap();
            let pass_len = *rest.last().unwrap() as usize;
            let mut pass = vec![0u8; pass_len];
            sock.read_exact(&mut pass).await.unwrap();
            // Wrong version 0x02 even though status is 0x00
            sock.write_all(&[0x02, 0x00]).await.unwrap();
        });
        let cfg2 = parse_upstream_proxy_url(&format!("socks5://u1:p2@127.0.0.1:{p2}")).unwrap();
        let err2 = connect_via_upstream(&cfg2, "example.com", 443, &doh, 47189)
            .await
            .err()
            .expect("must reject auth_reply[0] != 0x01");
        assert!(err2.contains("rejected"), "got: {err2}");
        h2.await.unwrap();
    });
}

#[test]
fn onion_v3_supported_in_tor_mode_and_blocked_in_non_tor_modes() {
    assert!(aether_tunnel::is_onion_supported());
    assert!(aether_tunnel::tor::is_onion_supported());
    assert!(aether_tunnel::security::is_onion_supported());

    let onion_v3 = "duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion";
    let data_dir = TempDirGuard::new("tor-onion-gating");
    let mgr = TunnelManager::start(
        &data_dir,
        TunnelMode::Off,
        TunnelRuntimeConfig::default(),
        "cloudflare",
        "",
        Arc::new(|_| {}),
    )
    .expect("TunnelManager::start");

    let proxy_port = mgr.proxy_port();

    // Every non-Tor mode MUST strictly block .onion (403) so OS DNS / DoH / upstream proxy never leaks it
    for mode in [
        TunnelMode::Off,
        TunnelMode::Doh,
        TunnelMode::FastDpi,
        TunnelMode::Proxy,
    ] {
        mgr.set_mode(mode).expect("set_mode");

        let mut c = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], proxy_port))).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        write!(
            c,
            "CONNECT {onion_v3}:80 HTTP/1.1\r\nHost: {onion_v3}:80\r\n\r\n"
        )
        .unwrap();
        let head = read_http_response_head(&mut c);
        assert!(
            head.starts_with("HTTP/1.1 403 "),
            "mode {mode:?} expected 403 Forbidden for CONNECT .onion, got: {head}"
        );

        let mut plain = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], proxy_port))).unwrap();
        plain
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write!(
            plain,
            "GET http://{onion_v3}/ HTTP/1.1\r\nHost: {onion_v3}\r\n\r\n"
        )
        .unwrap();
        let plain_head = read_http_response_head(&mut plain);
        assert!(
            plain_head.starts_with("HTTP/1.1 403 "),
            "mode {mode:?} expected 403 Forbidden for plain HTTP .onion, got: {plain_head}"
        );
    }
    assert!(mgr.status().blocked_leaks >= 8);

    // Switch to Tor mode: valid v3 .onion passes security gating and fails closed with 503 while bootstrapping
    mgr.set_mode(TunnelMode::Tor).expect("set_mode(Tor)");
    let mut tor_client =
        TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], proxy_port))).unwrap();
    tor_client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        tor_client,
        "CONNECT {onion_v3}:80 HTTP/1.1\r\nHost: {onion_v3}:80\r\nX-Aether-First-Party: https://news.example.com/\r\n\r\n"
    )
    .unwrap();
    let tor_head = read_http_response_head(&mut tor_client);
    assert!(
        tor_head.starts_with("HTTP/1.1 503 "),
        "Tor mode should allow valid v3 .onion past SSRF gate (503 while unbootstrapped), got: {tor_head}"
    );

    // Deprecated v2 .onion (16-char) MUST still be rejected with 403 in Tor mode
    let mut v2_client = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], proxy_port))).unwrap();
    v2_client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        v2_client,
        "CONNECT 3g2upl4pq6kufc4m.onion:80 HTTP/1.1\r\nHost: 3g2upl4pq6kufc4m.onion:80\r\n\r\n"
    )
    .unwrap();
    let v2_head = read_http_response_head(&mut v2_client);
    assert!(
        v2_head.starts_with("HTTP/1.1 403 "),
        "Tor mode should reject deprecated v2 .onion with 403, got: {v2_head}"
    );

    mgr.shutdown();
}

#[test]
fn tor_bridge_lines_parse_pluggable_transports_and_ignore_invalid_lines_gracefully() {
    let data_dir = TempDirGuard::new("tor-bridges");
    let raw_bridges = vec![
        "   ".to_string(),
        "# Tor bridge comment".to_string(),
        "Bridge 38.229.33.83:80 0BAC39417268B96B9F514E7F63FA6FBA1A788955".to_string(),
        "obfs4 192.0.2.55:38114 316E643333645F6D79216558614D3931657A5F5F cert=YXJlIGZyZXF1ZW50bHkgZnVsbCBvZiBsaXR0bGUgbWVzc2FnZXMgeW91IGNhbiBmaW5kLg iat-mode=0".to_string(),
        "not-a-valid-bridge-line".to_string(),
        "obfs4 192.0.2.55:38114\r\ninjected".to_string(),
    ];

    let parsed = aether_tunnel::tor::parse_tor_bridge_lines(&raw_bridges);
    assert_eq!(parsed.valid_lines.len(), 2);
    assert_eq!(parsed.builders.len(), 2);
    assert_eq!(parsed.transports, vec!["obfs4".to_string()]);
    assert_eq!(parsed.warnings.len(), 2);
    assert_eq!(parsed.warnings[0].index, 4);
    assert_eq!(parsed.warnings[1].index, 5);

    // SEC-13: missing PT binary must fail cleanly instead of passing unqualified "obfs4proxy".
    let missing_err = aether_tunnel::tor::build_tor_client_config(data_dir.as_ref(), &raw_bridges)
        .expect_err("build_tor_client_config must reject missing obfs4proxy binary");
    assert!(
        missing_err.contains("not found"),
        "unexpected missing PT error: {missing_err}"
    );

    // Real TorClientConfigBuilder builds cleanly once the PT binary exists under ACL-safe <data_dir>/pt/.
    let pt_dir = data_dir.as_ref().join("pt");
    std::fs::create_dir_all(&pt_dir).expect("create pt dir");
    #[cfg(target_os = "windows")]
    {
        for dir in [data_dir.as_ref(), pt_dir.as_path()] {
            let out = std::process::Command::new("icacls")
                .arg(dir)
                .args(["/inheritance:r", "/grant:r"])
                .arg(format!(
                    "{}:(OI)(CI)F",
                    std::env::var("USERNAME").unwrap_or_else(|_| "CURRENT_USER".into())
                ))
                .args(["*S-1-5-18:(OI)(CI)F", "*S-1-5-32-544:(OI)(CI)F"])
                .output()
                .expect("invoke icacls");
            assert!(
                out.status.success(),
                "icacls failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
    let pt_bin = if cfg!(target_os = "windows") {
        "obfs4proxy.exe"
    } else {
        "obfs4proxy"
    };
    let pt_path = pt_dir.join(pt_bin);
    std::fs::write(&pt_path, b"stub").expect("write stub pt binary");
    #[cfg(target_os = "windows")]
    {
        let out = std::process::Command::new("icacls")
            .arg(&pt_path)
            .args(["/inheritance:r", "/grant:r"])
            .arg(format!(
                "{}:F",
                std::env::var("USERNAME").unwrap_or_else(|_| "CURRENT_USER".into())
            ))
            .args(["*S-1-5-18:F", "*S-1-5-32-544:F"])
            .output()
            .expect("invoke icacls on pt binary");
        assert!(
            out.status.success(),
            "icacls failed on pt binary: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    // On Windows, default policy enforces WinVerifyTrust and rejects the non-PE stub binary.
    #[cfg(target_os = "windows")]
    {
        assert!(
            aether_tunnel::tor::build_tor_client_config(data_dir.as_ref(), &raw_bridges).is_err(),
            "default policy must reject unverified non-PE stub on Windows"
        );
    }
    let stub_sha = aether_tunnel::tor::sha256_file_hex(&pt_path).expect("sha256 stub");
    assert!(aether_tunnel::tor::build_tor_client_config_with_verifier(
        data_dir.as_ref(),
        &raw_bridges,
        |path, _| aether_tunnel::tor::verify_pt_binary_file(path, Some(&"0".repeat(64))),
    )
    .is_err());
    let (tor_cfg, built_parsed) = aether_tunnel::tor::build_tor_client_config_with_verifier(
        data_dir.as_ref(),
        &raw_bridges,
        |path, _| aether_tunnel::tor::verify_pt_binary_file(path, Some(&stub_sha)),
    )
    .expect("build_tor_client_config should succeed once PT binary passes verification");
    assert_eq!(built_parsed.valid_lines.len(), 2);
    let _ = tor_cfg;

    // Backwards-compatible TunnelRuntimeConfig JSON deserialization (without and with torBridges)
    let legacy_cfg: TunnelRuntimeConfig =
        serde_json::from_str(r#"{"mode":"off","dpiChunkSize":4}"#).expect("legacy json");
    assert!(legacy_cfg.tor_bridges.is_empty());

    let with_bridges_cfg: TunnelRuntimeConfig = serde_json::from_str(&format!(
        r#"{{"mode":"off","torBridges":{}}}"#,
        serde_json::to_string(&raw_bridges).unwrap()
    ))
    .expect("json with torBridges");
    assert_eq!(with_bridges_cfg.tor_bridges.len(), raw_bridges.len());

    let mgr = TunnelManager::start_lazy_off(
        &data_dir,
        with_bridges_cfg,
        "cloudflare",
        "",
        Arc::new(|_| {}),
    )
    .expect("start_lazy_off with bridges");
    assert_eq!(mgr.config().tor_bridges.len(), 2);
    assert_eq!(mgr.tor_bridge_warnings().len(), 2);

    mgr.shutdown();
}
