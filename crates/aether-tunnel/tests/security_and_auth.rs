mod common;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use aether_tunnel::doh::decode_chunked_body;
use aether_tunnel::security::{is_blocked_ip, is_cloud_metadata_ip};
use aether_tunnel::{TunnelManager, TunnelMode, TunnelRuntimeConfig};
use common::{read_http_response_head, TempDirGuard};

#[test]
fn proxy_hardening_rejects_oversized_headers_and_invalid_connect() {
    let data_dir = TempDirGuard::new("hardening");
    let mgr = TunnelManager::start(
        &data_dir,
        TunnelMode::Off,
        TunnelRuntimeConfig {
            dpi_chunk_size: 200, // should clamp to 32
            ..TunnelRuntimeConfig::default()
        },
        "cloudflare",
        "",
        Arc::new(|_| {}),
    )
    .unwrap();

    assert_eq!(mgr.config().dpi_chunk_size, 32);

    // Reject invalid CONNECT target
    let mut bad_connect =
        TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], mgr.proxy_port()))).unwrap();
    bad_connect
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        bad_connect,
        "CONNECT user@evil.com:443 HTTP/1.1\r\nHost: evil.com\r\n\r\n"
    )
    .unwrap();
    let head = read_http_response_head(&mut bad_connect);
    assert!(head.starts_with("HTTP/1.1 400 "), "got: {head}");

    // Reject oversized >16 KiB HTTP header
    let mut big_hdr =
        TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], mgr.proxy_port()))).unwrap();
    big_hdr
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let padding = "A".repeat(17 * 1024);
    write!(
        big_hdr,
        "CONNECT example.com:443 HTTP/1.1\r\nX-Pad: {padding}\r\n\r\n"
    )
    .unwrap();
    let big_head = read_http_response_head(&mut big_hdr);
    assert!(big_head.starts_with("HTTP/1.1 431 "), "got: {big_head}");

    // Validate custom DoH rejection via update_doh
    assert!(mgr
        .update_doh("custom", "http://insecure.example/dns-query")
        .is_err());
    assert!(mgr
        .update_doh("custom", "https://dns.example.org/dns-query")
        .is_ok());
    assert_eq!(mgr.status().doh_provider, "custom");

    // Reject self-loop CONNECT targeting the local proxy's own port (403)
    let port = mgr.proxy_port();
    let mut self_loop = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], port))).unwrap();
    self_loop
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        self_loop,
        "CONNECT 127.0.0.1:{port} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
    )
    .unwrap();
    let loop_head = read_http_response_head(&mut self_loop);
    assert!(loop_head.starts_with("HTTP/1.1 403 "), "got: {loop_head}");

    // Reject CL.TE smuggled plain-HTTP proxy request (400)
    let mut smuggled = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], port))).unwrap();
    smuggled
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        smuggled,
        "POST http://example.com/submit HTTP/1.1\r\nHost: example.com\r\nContent-Length: 5\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"
    )
    .unwrap();
    let smug_head = read_http_response_head(&mut smuggled);
    assert!(smug_head.starts_with("HTTP/1.1 400 "), "got: {smug_head}");

    mgr.shutdown();
}

#[test]
fn blocks_cloud_metadata_and_self_loop_variants_across_off_doh_and_fast_dpi_modes() {
    let data_dir = TempDirGuard::new("metadata-blocking");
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

    for mode in [TunnelMode::Off, TunnelMode::Doh, TunnelMode::FastDpi] {
        mgr.set_mode(mode).expect("set_mode");

        for target in [
            "169.254.169.254:80",
            "169.254.170.2:80",
            "100.100.100.200:80",
            "[fd00:ec2::254]:80",
            "metadata.google.internal:80",
            "metadata.goog:80",
            "instance-data:80",
            "metadata.azure.com:80",
        ] {
            let mut c = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], proxy_port))).unwrap();
            c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            write!(c, "CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n").unwrap();
            let head = read_http_response_head(&mut c);
            assert!(
                head.starts_with("HTTP/1.1 403 "),
                "mode {mode:?} expected 403 for CONNECT {target}, got: {head}"
            );
        }

        // Plain HTTP proxy request to cloud metadata endpoint must also return 403
        let mut plain = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], proxy_port))).unwrap();
        plain
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write!(
            plain,
            "GET http://169.254.169.254/latest/meta-data/ HTTP/1.1\r\nHost: 169.254.169.254\r\n\r\n"
        )
        .unwrap();
        let plain_head = read_http_response_head(&mut plain);
        assert!(
            plain_head.starts_with("HTTP/1.1 403 "),
            "mode {mode:?} expected 403 for plain HTTP metadata, got: {plain_head}"
        );

        // Non-standard numeric/octal/hex IPv4 self-loop bypass forms must be rejected (400/403)
        for bad_self in [
            format!("127.1:{proxy_port}"),
            format!("0177.0.0.1:{proxy_port}"),
            format!("0x7f.0.0.1:{proxy_port}"),
            format!("2130706433:{proxy_port}"),
        ] {
            let mut s = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], proxy_port))).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            write!(s, "CONNECT {bad_self} HTTP/1.1\r\nHost: {bad_self}\r\n\r\n").unwrap();
            let h = read_http_response_head(&mut s);
            assert!(
                h.starts_with("HTTP/1.1 400 ") || h.starts_with("HTTP/1.1 403 "),
                "mode {mode:?} expected 400/403 for {bad_self}, got: {h}"
            );
        }
    }

    assert!(mgr.status().blocked_leaks >= 24);
    mgr.shutdown();
}

#[test]
fn proxy_auth_token_enforces_407_and_accepts_valid_basic_credentials() {
    let data_dir = TempDirGuard::new("proxy-auth");
    let mgr = TunnelManager::start(
        &data_dir,
        TunnelMode::Off,
        TunnelRuntimeConfig::default(),
        "cloudflare",
        "",
        Arc::new(|_| {}),
    )
    .expect("TunnelManager::start");

    assert!(mgr.proxy_auth_token().is_none());
    mgr.set_proxy_auth_token(Some("aether-secret".to_string()));
    assert_eq!(mgr.proxy_auth_token().as_deref(), Some("aether-secret"));

    let echo_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let echo_port = echo_listener.local_addr().unwrap().port();
    let echo_handle = std::thread::spawn(move || {
        let (mut conn, _) = echo_listener.accept().unwrap();
        let mut buf = [0u8; 4];
        conn.read_exact(&mut buf).unwrap();
        conn.write_all(&buf).unwrap();
        conn.flush().unwrap();
    });

    let proxy_port = mgr.proxy_port();

    // 1. Missing Proxy-Authorization -> 407 Proxy Authentication Required
    let mut unauth = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], proxy_port))).unwrap();
    unauth
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        unauth,
        "CONNECT 127.0.0.1:{echo_port} HTTP/1.1\r\nHost: 127.0.0.1:{echo_port}\r\n\r\n"
    )
    .unwrap();
    let unauth_head = read_http_response_head(&mut unauth);
    assert!(
        unauth_head.starts_with("HTTP/1.1 407 "),
        "expected 407 without auth, got: {unauth_head}"
    );
    assert!(
        unauth_head
            .to_ascii_lowercase()
            .contains("proxy-authenticate: basic"),
        "expected Proxy-Authenticate header, got: {unauth_head}"
    );

    // 2. Wrong Proxy-Authorization token -> 407
    // "d3Jvbmc=" == base64("wrong")
    let mut wrong_auth =
        TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], proxy_port))).unwrap();
    wrong_auth
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        wrong_auth,
        "GET http://127.0.0.1:{echo_port}/ HTTP/1.1\r\nHost: 127.0.0.1:{echo_port}\r\nProxy-Authorization: Basic d3Jvbmc=\r\n\r\n"
    )
    .unwrap();
    let wrong_head = read_http_response_head(&mut wrong_auth);
    assert!(
        wrong_head.starts_with("HTTP/1.1 407 "),
        "expected 407 with wrong token, got: {wrong_head}"
    );

    // 3. Valid Basic credentials ("aether:aether-secret" -> "YWV0aGVyOmFldGhlci1zZWNyZXQ=") -> 200
    let mut authed = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], proxy_port))).unwrap();
    authed
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        authed,
        "CONNECT 127.0.0.1:{echo_port} HTTP/1.1\r\nHost: 127.0.0.1:{echo_port}\r\nProxy-Authorization: Basic YWV0aGVyOmFldGhlci1zZWNyZXQ=\r\n\r\n"
    )
    .unwrap();
    let ok_head = read_http_response_head(&mut authed);
    assert!(ok_head.starts_with("HTTP/1.1 200 "), "got: {ok_head}");
    authed.write_all(b"PING").unwrap();
    authed.flush().unwrap();
    let mut reply = [0u8; 4];
    authed.read_exact(&mut reply).unwrap();
    assert_eq!(&reply, b"PING");

    echo_handle.join().unwrap();
    mgr.shutdown();
}

#[test]
fn plain_http_proxy_rewrites_mismatched_host_and_rejects_http10_transfer_encoding() {
    let data_dir = TempDirGuard::new("host-te-check");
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

    // 1. Mismatched Host header rewritten to dialed authority
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let server_port = server.local_addr().unwrap().port();
    let server_handle = std::thread::spawn(move || {
        let (mut conn, _) = server.accept().unwrap();
        let req = read_http_response_head(&mut conn);
        assert!(
            req.contains(&format!("Host: 127.0.0.1:{server_port}")),
            "expected rewritten Host header, got: {req}"
        );
        assert!(!req.contains("evil.host"), "mismatched Host leaked: {req}");
        conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK")
            .unwrap();
        conn.flush().unwrap();
    });

    let mut client = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], proxy_port))).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        client,
        "GET http://127.0.0.1:{server_port}/check HTTP/1.1\r\nHost: evil.host\r\n\r\n"
    )
    .unwrap();
    let mut body = String::new();
    client.read_to_string(&mut body).unwrap();
    assert!(body.ends_with("\r\n\r\nOK"));
    server_handle.join().unwrap();

    // 2. HTTP/1.0 with Transfer-Encoding must be rejected with 400 Bad Request
    let mut bad_te = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], proxy_port))).unwrap();
    bad_te
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        bad_te,
        "POST http://127.0.0.1:{server_port}/ HTTP/1.0\r\nHost: 127.0.0.1:{server_port}\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"
    )
    .unwrap();
    let head = read_http_response_head(&mut bad_te);
    assert!(head.starts_with("HTTP/1.1 400 "), "got: {head}");

    mgr.shutdown();
}

#[test]
fn standby_adopted_port_and_initial_port_both_block_self_loops() {
    let data_dir = TempDirGuard::new("standby-self-loop");
    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    let standby_port = occupied.local_addr().unwrap().port();

    let mgr = TunnelManager::start_with_preferred_port(
        &data_dir,
        TunnelMode::Off,
        TunnelRuntimeConfig::default(),
        "cloudflare",
        "",
        Arc::new(|_| {}),
        Some(standby_port),
    )
    .expect("TunnelManager::start_with_preferred_port");
    let initial_port = mgr.proxy_port();
    assert_ne!(initial_port, standby_port);

    let (adopted_tx, adopted_rx) = mpsc::channel::<u16>();
    mgr.adopt_port_when_free(
        standby_port,
        Arc::new(move |p| {
            let _ = adopted_tx.send(p);
        }),
    );

    // Free standby_port so TunnelManager adopts it while keeping initial_port bound
    drop(occupied);
    let adopted = adopted_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("standby port should be adopted");
    assert_eq!(adopted, standby_port);

    for (connect_port, target_port) in [
        (standby_port, initial_port),
        (initial_port, standby_port),
        (standby_port, standby_port),
        (initial_port, initial_port),
    ] {
        let mut s = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], connect_port))).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        write!(
            s,
            "CONNECT 127.0.0.1:{target_port} HTTP/1.1\r\nHost: 127.0.0.1:{target_port}\r\n\r\n"
        )
        .unwrap();
        let head = read_http_response_head(&mut s);
        assert!(
            head.starts_with("HTTP/1.1 403 "),
            "expected 403 self-loop block for {connect_port} -> {target_port}, got: {head}"
        );
    }

    mgr.shutdown();
}

#[test]
fn blocks_teredo_ipv6_and_strict_no_lan_header() {
    let teredo_generic: std::net::IpAddr =
        "2001:0000:4136:e378:8000:63bf:3fff:fdd2".parse().unwrap();
    let teredo_metadata: std::net::IpAddr =
        "2001:0000:4136:e378:8000:63bf:5601:5601".parse().unwrap();
    assert!(is_blocked_ip(teredo_generic));
    assert!(is_blocked_ip(teredo_metadata));
    assert!(is_cloud_metadata_ip(teredo_metadata));

    let data_dir = TempDirGuard::new("teredo-nolan");
    let mgr = TunnelManager::start(
        &data_dir,
        TunnelMode::Off,
        TunnelRuntimeConfig::default(),
        "cloudflare",
        "",
        Arc::new(|_| {}),
    )
    .unwrap();
    let proxy_port = mgr.proxy_port();

    // Teredo-encoded cloud metadata is blocked by proxy
    let mut teredo_conn =
        TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], proxy_port))).unwrap();
    teredo_conn
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        teredo_conn,
        "CONNECT [2001:0000:4136:e378:8000:63bf:5601:5601]:80 HTTP/1.1\r\nHost: [2001:0000:4136:e378:8000:63bf:5601:5601]:80\r\n\r\n"
    )
    .unwrap();
    let teredo_head = read_http_response_head(&mut teredo_conn);
    assert!(
        teredo_head.starts_with("HTTP/1.1 403 "),
        "got: {teredo_head}"
    );

    // Strict X-Aether-No-Lan: 1 blocks loopback/LAN targets on plain HTTP and CONNECT
    let lan_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let lan_port = lan_listener.local_addr().unwrap().port();
    let mut nolan_conn =
        TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], proxy_port))).unwrap();
    nolan_conn
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        nolan_conn,
        "GET http://127.0.0.1:{lan_port}/secret HTTP/1.1\r\nHost: 127.0.0.1:{lan_port}\r\nX-Aether-No-Lan: 1\r\n\r\n"
    )
    .unwrap();
    let nolan_head = read_http_response_head(&mut nolan_conn);
    assert!(nolan_head.starts_with("HTTP/1.1 403 "), "got: {nolan_head}");

    drop(lan_listener);
    mgr.shutdown();
}

#[test]
fn chunked_decoder_supports_http_trailers_and_rejects_missing_chunk_crlf() {
    assert_eq!(
        decode_chunked_body(
            b"5\r\nhello\r\n6\r\n world\r\n0\r\nX-Checksum: abc123\r\nX-Trace: 1\r\n\r\n"
        )
        .unwrap(),
        b"hello world"
    );
    assert!(decode_chunked_body(b"5\r\nhelloXX0\r\n\r\n").is_err());
    assert!(decode_chunked_body(b"5\r\nhello\r\n0\r\nX-Checksum: abc123\r\n").is_err());
}

#[test]
fn proxy_auth_rate_limits_repeated_407_failures_and_closes_socket() {
    let data_dir = TempDirGuard::new("proxy-auth-ratelimit");
    let mgr = TunnelManager::start(
        &data_dir,
        TunnelMode::Off,
        TunnelRuntimeConfig::default(),
        "cloudflare",
        "",
        Arc::new(|_| {}),
    )
    .expect("TunnelManager::start");
    mgr.set_proxy_auth_credentials(
        Some("top-secret-token".to_string()),
        Some("Aether Test".to_string()),
    );

    let proxy_port = mgr.proxy_port();
    // Failures 1..=5 return minimal 407 Proxy-Authenticate: Basic realm="Aether Test"
    for attempt in 1..=5 {
        let mut c = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], proxy_port))).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        write!(
            c,
            "CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\nProxy-Authorization: Basic d3Jvbmc=\r\n\r\n"
        )
        .unwrap();
        let head = read_http_response_head(&mut c);
        assert!(
            head.starts_with("HTTP/1.1 407 "),
            "attempt {attempt} expected 407, got: {head}"
        );
        assert!(
            head.contains("Proxy-Authenticate: Basic realm=\"Aether Test\"\r\n"),
            "attempt {attempt} missing minimal Basic realm header: {head}"
        );
    }

    // 6th failure exceeds threshold -> backoff + immediate close without 407
    let mut c6 = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], proxy_port))).unwrap();
    c6.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(
        c6,
        "CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\nProxy-Authorization: Basic d3Jvbmc=\r\n\r\n"
    )
    .unwrap();
    let mut closed_buf = String::new();
    let _ = c6.read_to_string(&mut closed_buf);
    assert!(
        closed_buf.is_empty(),
        "expected closed socket after repeated 407 failures, got: {closed_buf}"
    );

    mgr.shutdown();
}
