use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aether_tunnel::doh::decode_chunked_body;
use aether_tunnel::dpi::reassemble_tls_handshake_records;
use aether_tunnel::proxy::relay_bidirectional_with_timeout;
use aether_tunnel::security::{is_blocked_ip, is_cloud_metadata_ip};
use aether_tunnel::upstream::{connect_via_upstream, parse_upstream_proxy_url};
use aether_tunnel::{
    TunnelConnectionState, TunnelManager, TunnelMode, TunnelRuntimeConfig, TunnelStatus,
};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        Self(std::env::temp_dir().join(format!(
            "aether-tunnel-it-{label}-{}-{nanos}",
            std::process::id()
        )))
    }
}

impl AsRef<Path> for TempDirGuard {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn build_test_client_hello(hostname: &str) -> Vec<u8> {
    let host_bytes = hostname.as_bytes();
    let sni_entry_len = 1 + 2 + host_bytes.len();
    let sni_ext_payload_len = 2 + sni_entry_len;

    let mut ext = Vec::new();
    ext.extend_from_slice(&0x0000u16.to_be_bytes());
    ext.extend_from_slice(&(sni_ext_payload_len as u16).to_be_bytes());
    ext.extend_from_slice(&(sni_entry_len as u16).to_be_bytes());
    ext.push(0x00);
    ext.extend_from_slice(&(host_bytes.len() as u16).to_be_bytes());
    ext.extend_from_slice(host_bytes);

    let mut body = Vec::new();
    body.extend_from_slice(&[0x03, 0x03]);
    body.extend_from_slice(&[0x55; 32]);
    body.push(0);
    body.extend_from_slice(&2u16.to_be_bytes());
    body.extend_from_slice(&[0x13, 0x01]);
    body.push(1);
    body.push(0);
    body.extend_from_slice(&(ext.len() as u16).to_be_bytes());
    body.extend_from_slice(&ext);

    let hs_len = body.len();
    let mut hs = Vec::with_capacity(4 + hs_len);
    hs.push(0x01);
    hs.push(((hs_len >> 16) & 0xff) as u8);
    hs.push(((hs_len >> 8) & 0xff) as u8);
    hs.push((hs_len & 0xff) as u8);
    hs.extend_from_slice(&body);

    let mut record = Vec::with_capacity(5 + hs.len());
    record.push(0x16);
    record.extend_from_slice(&[0x03, 0x01]);
    record.extend_from_slice(&(hs.len() as u16).to_be_bytes());
    record.extend_from_slice(&hs);
    record
}

fn read_http_response_head(stream: &mut TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    loop {
        let n = stream.read(&mut tmp).expect("read from proxy");
        assert!(n > 0, "unexpected EOF before HTTP response headers");
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            return String::from_utf8_lossy(&buf[..pos]).into_owned();
        }
    }
}

#[test]
fn loopback_proxy_off_mode_round_trip_connect_and_plain_http() {
    let data_dir = TempDirGuard::new("off");
    let statuses: Arc<Mutex<Vec<TunnelStatus>>> = Arc::new(Mutex::new(Vec::new()));
    let statuses_cb = Arc::clone(&statuses);

    let mgr = TunnelManager::start(
        &data_dir,
        TunnelMode::Off,
        TunnelRuntimeConfig::default(),
        "cloudflare",
        "",
        Arc::new(move |st| {
            statuses_cb.lock().unwrap().push(st);
        }),
    )
    .expect("TunnelManager::start in Off mode");

    let proxy_port = mgr.proxy_port();
    assert_ne!(proxy_port, 0);
    assert_eq!(mgr.status().mode, TunnelMode::Off);
    assert_eq!(mgr.status().state, TunnelConnectionState::Off);

    // 1. CONNECT echo server on 127.0.0.1:0
    let echo_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let echo_port = echo_listener.local_addr().unwrap().port();
    let echo_handle = std::thread::spawn(move || {
        let (mut conn, _) = echo_listener.accept().unwrap();
        let mut buf = [0u8; 64];
        let n = conn.read(&mut buf).unwrap();
        conn.write_all(&buf[..n]).unwrap();
        conn.flush().unwrap();
    });

    let mut client = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], proxy_port))).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        client,
        "CONNECT 127.0.0.1:{echo_port} HTTP/1.1\r\nHost: 127.0.0.1:{echo_port}\r\n\r\n"
    )
    .unwrap();
    let head = read_http_response_head(&mut client);
    assert!(head.starts_with("HTTP/1.1 200 "), "unexpected head: {head}");

    client.write_all(b"hello-off-tunnel").unwrap();
    client.flush().unwrap();
    let mut echoed = [0u8; 16];
    client.read_exact(&mut echoed).unwrap();
    assert_eq!(&echoed, b"hello-off-tunnel");
    drop(client);
    echo_handle.join().unwrap();

    // 2. Plain HTTP proxy request round-trip
    let http_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let http_port = http_listener.local_addr().unwrap().port();
    let http_handle = std::thread::spawn(move || {
        let (mut conn, _) = http_listener.accept().unwrap();
        let req = read_http_response_head(&mut conn);
        assert!(req.starts_with("GET /ping HTTP/1.1"));
        let req_lc = req.to_ascii_lowercase();
        assert!(!req_lc.contains("proxy-connection"));
        assert!(!req_lc.contains("keep-alive"));
        assert!(req_lc.contains("connection: close"));
        conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\npong")
            .unwrap();
        conn.flush().unwrap();
    });

    let mut http_client =
        TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], proxy_port))).unwrap();
    http_client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        http_client,
        "GET http://127.0.0.1:{http_port}/ping HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: keep-alive\r\nKeep-Alive: timeout=5\r\nProxy-Connection: keep-alive\r\n\r\n"
    )
    .unwrap();
    let mut full_resp = String::new();
    http_client.read_to_string(&mut full_resp).unwrap();
    assert!(full_resp.ends_with("\r\n\r\npong"));
    http_handle.join().unwrap();

    assert!(mgr.status().bytes_proxied > 0);
    mgr.shutdown();
}

#[test]
fn loopback_proxy_fast_dpi_splits_tls_sni_and_round_trips() {
    let data_dir = TempDirGuard::new("fast-dpi");
    let cfg = TunnelRuntimeConfig {
        mode: "fast-dpi".into(),
        auto_connect_on_start: false,
        dpi_split_sni: true,
        dpi_chunk_size: 2,
        block_lan_in_tor: true,
        tor_exit_country: String::new(),
        tor_bridges: Vec::new(),
        custom_proxy_url: String::new(),
    };

    let mgr = TunnelManager::start(
        &data_dir,
        TunnelMode::FastDpi,
        cfg,
        "quad9",
        "",
        Arc::new(|_| {}),
    )
    .expect("TunnelManager::start in FastDpi mode");

    assert_eq!(mgr.status().mode, TunnelMode::FastDpi);
    assert_eq!(mgr.status().state, TunnelConnectionState::Connected);
    assert_eq!(mgr.status().doh_provider, "quad9");

    let sni_host = "censored-test-domain.example";
    let hello = build_test_client_hello(sni_host);
    let expected_handshake = hello[5..].to_vec();
    let expected_wire_len = hello.len() + 5; // 2 TLS records => +5 bytes record header

    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let server_port = server.local_addr().unwrap().port();
    let server_handle = std::thread::spawn(move || {
        let (mut conn, _) = server.accept().unwrap();
        conn.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut received = Vec::with_capacity(expected_wire_len);
        while received.len() < expected_wire_len {
            let mut buf = [0u8; 256];
            let n = conn.read(&mut buf).unwrap();
            assert!(n > 0);
            received.extend_from_slice(&buf[..n]);
        }

        // First TLS record must NOT contain the contiguous full SNI string
        let first_len = u16::from_be_bytes([received[3], received[4]]) as usize;
        assert!(
            !received[5..5 + first_len]
                .windows(sni_host.len())
                .any(|w| w == sni_host.as_bytes()),
            "SNI hostname should be split across TLS records"
        );

        let reassembled = reassemble_tls_handshake_records(&received).expect("valid TLS framing");
        assert_eq!(reassembled, expected_handshake);

        conn.write_all(b"SERVER_OK").unwrap();
        conn.flush().unwrap();
    });

    let mut client =
        TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], mgr.proxy_port()))).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        client,
        "CONNECT 127.0.0.1:{server_port} HTTP/1.1\r\nHost: 127.0.0.1:{server_port}\r\n\r\n"
    )
    .unwrap();
    let head = read_http_response_head(&mut client);
    assert!(head.starts_with("HTTP/1.1 200 "), "unexpected head: {head}");

    client.write_all(&hello).unwrap();
    client.flush().unwrap();

    let mut ack = [0u8; 9];
    client.read_exact(&mut ack).unwrap();
    assert_eq!(&ack, b"SERVER_OK");

    server_handle.join().unwrap();
    mgr.shutdown();
}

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
fn tunnel_shutdown_completes_quickly_while_keepalive_connection_is_open() {
    let data_dir = TempDirGuard::new("fast-shutdown");
    let mgr = TunnelManager::start(
        &data_dir,
        TunnelMode::Off,
        TunnelRuntimeConfig::default(),
        "cloudflare",
        "",
        Arc::new(|_| {}),
    )
    .expect("TunnelManager::start");

    // Simulate a silent upstream server holding an active CONNECT tunnel open until signaled
    let silent_upstream = TcpListener::bind("127.0.0.1:0").unwrap();
    let up_port = silent_upstream.local_addr().unwrap().port();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let hold_thread = std::thread::spawn(move || {
        if let Ok((_sock, _)) = silent_upstream.accept() {
            let _ = stop_rx.recv_timeout(Duration::from_secs(5));
        }
    });

    let mut client =
        TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], mgr.proxy_port()))).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    write!(
        client,
        "CONNECT 127.0.0.1:{up_port} HTTP/1.1\r\nHost: 127.0.0.1:{up_port}\r\n\r\n"
    )
    .unwrap();
    let head = read_http_response_head(&mut client);
    assert!(head.starts_with("HTTP/1.1 200 "), "got: {head}");

    let started = std::time::Instant::now();
    mgr.shutdown();
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(1),
        "TunnelManager::shutdown must not block on open keep-alive connections (took {:?})",
        elapsed
    );

    drop(client);
    let _ = stop_tx.send(());
    hold_thread.join().unwrap();
}

#[test]
fn doh_mode_connects_without_dpi_splitting_and_reports_accurate_telemetry() {
    let data_dir = TempDirGuard::new("doh-mode");
    let mgr = TunnelManager::start(
        &data_dir,
        TunnelMode::Doh,
        TunnelRuntimeConfig::default(),
        "google",
        "",
        Arc::new(|_| {}),
    )
    .expect("TunnelManager::start in Doh mode");

    let status = mgr.status();
    assert_eq!(status.mode, TunnelMode::Doh);
    assert_eq!(status.state, TunnelConnectionState::Connected);
    assert_eq!(status.doh_provider, "google");
    assert!(!status.dpi_active);
    assert_eq!(status.tor_engine, "arti-embedded");

    let hello = build_test_client_hello("no-split-in-doh.example");
    let expected_len = hello.len();
    let expected_bytes = hello.clone();

    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let server_port = server.local_addr().unwrap().port();
    let server_handle = std::thread::spawn(move || {
        let (mut conn, _) = server.accept().unwrap();
        conn.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut received = vec![0u8; expected_len];
        conn.read_exact(&mut received).unwrap();
        // DoH-only mode must NOT alter TLS ClientHello framing
        assert_eq!(received, expected_bytes);
        conn.write_all(b"DOH_OK").unwrap();
        conn.flush().unwrap();
    });

    let mut client =
        TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], mgr.proxy_port()))).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        client,
        "CONNECT 127.0.0.1:{server_port} HTTP/1.1\r\nHost: 127.0.0.1:{server_port}\r\n\r\n"
    )
    .unwrap();
    let head = read_http_response_head(&mut client);
    assert!(head.starts_with("HTTP/1.1 200 "), "unexpected head: {head}");

    client.write_all(&hello).unwrap();
    client.flush().unwrap();

    let mut ack = [0u8; 6];
    client.read_exact(&mut ack).unwrap();
    assert_eq!(&ack, b"DOH_OK");

    server_handle.join().unwrap();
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
fn fast_dpi_skips_splitting_when_disabled_or_localhost_sni() {
    let data_dir = TempDirGuard::new("dpi-skip");
    let cfg = TunnelRuntimeConfig {
        mode: "fast-dpi".into(),
        auto_connect_on_start: false,
        dpi_split_sni: false,
        dpi_chunk_size: 2,
        block_lan_in_tor: true,
        tor_exit_country: String::new(),
        tor_bridges: Vec::new(),
        custom_proxy_url: String::new(),
    };
    let mgr = TunnelManager::start(
        &data_dir,
        TunnelMode::FastDpi,
        cfg,
        "cloudflare",
        "",
        Arc::new(|_| {}),
    )
    .expect("start FastDpi with dpi_split_sni=false");
    assert!(!mgr.status().dpi_active);

    let hello = build_test_client_hello("example.com");
    let expected = hello.clone();

    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let server_port = server.local_addr().unwrap().port();
    let server_handle = std::thread::spawn(move || {
        let (mut conn, _) = server.accept().unwrap();
        conn.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut received = vec![0u8; expected.len()];
        conn.read_exact(&mut received).unwrap();
        assert_eq!(received, expected);
        conn.write_all(b"RAW_OK").unwrap();
        conn.flush().unwrap();
    });

    let mut client =
        TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], mgr.proxy_port()))).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        client,
        "CONNECT 127.0.0.1:{server_port} HTTP/1.1\r\nHost: 127.0.0.1:{server_port}\r\n\r\n"
    )
    .unwrap();
    let head = read_http_response_head(&mut client);
    assert!(head.starts_with("HTTP/1.1 200 "));
    client.write_all(&hello).unwrap();
    client.flush().unwrap();

    let mut ack = [0u8; 6];
    client.read_exact(&mut ack).unwrap();
    assert_eq!(&ack, b"RAW_OK");

    server_handle.join().unwrap();
    mgr.shutdown();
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
fn doh_and_fast_dpi_route_lan_hosts_directly_without_external_doh() {
    let data_dir = TempDirGuard::new("lan-doh-bypass");
    let mgr = TunnelManager::start(
        &data_dir,
        TunnelMode::Doh,
        TunnelRuntimeConfig::default(),
        "custom",
        "https://doh.invalid.example/dns-query",
        Arc::new(|_| {}),
    )
    .expect("TunnelManager::start");

    for mode in [TunnelMode::Doh, TunnelMode::FastDpi] {
        mgr.set_mode(mode).expect("set_mode");

        let http_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let http_port = http_listener.local_addr().unwrap().port();
        let http_handle = std::thread::spawn(move || {
            let (mut conn, _) = http_listener.accept().unwrap();
            let req = read_http_response_head(&mut conn);
            assert!(req.contains("GET /lan-ok HTTP/1.1"));
            assert!(
                req.contains(&format!("Host: localhost:{http_port}")),
                "expected canonical Host header, got: {req}"
            );
            conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK")
                .unwrap();
            conn.flush().unwrap();
        });

        let mut client =
            TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], mgr.proxy_port()))).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write!(
            client,
            "GET http://localhost:{http_port}/lan-ok HTTP/1.1\r\nHost: evil.attacker\r\n\r\n"
        )
        .unwrap();
        let mut resp = String::new();
        client.read_to_string(&mut resp).unwrap();
        assert!(resp.ends_with("\r\n\r\nOK"), "mode {mode:?} got: {resp}");
        http_handle.join().unwrap();
    }

    // Must never have sent localhost/LAN queries to external DoH
    assert_eq!(mgr.status().doh_queries_total, 0);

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
fn test_connection_safe_inside_and_outside_tokio_runtime() {
    let data_dir = TempDirGuard::new("test-conn-runtime-safe");
    let mgr = TunnelManager::start(
        &data_dir,
        TunnelMode::Off,
        TunnelRuntimeConfig::default(),
        "custom",
        "https://doh.invalid.example/dns-query",
        Arc::new(|_| {}),
    )
    .expect("TunnelManager::start");

    // Outside Tokio runtime
    let sync_res = mgr.test_connection();
    assert!(sync_res.ok);
    assert!(sync_res.proxy_reachable);

    // Inside Tokio runtime: neither test_connection() nor test_connection_async() may panic
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let in_rt_sync = mgr.test_connection();
        assert!(in_rt_sync.ok);
        assert!(in_rt_sync.proxy_reachable);

        let async_res = mgr.test_connection_async().await;
        assert!(async_res.ok);
        assert!(async_res.proxy_reachable);
    });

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

    // Real TorClientConfigBuilder builds cleanly with mixed direct + PT bridges
    let (tor_cfg, built_parsed) =
        aether_tunnel::tor::build_tor_client_config(data_dir.as_ref(), &raw_bridges)
            .expect("build_tor_client_config should succeed ignoring invalid lines");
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

#[test]
fn lazy_off_mode_spawns_zero_background_threads_until_activated() {
    let data_dir = TempDirGuard::new("lazy-off");
    let mgr = TunnelManager::start_lazy_off(
        &data_dir,
        TunnelRuntimeConfig::default(),
        "cloudflare",
        "",
        Arc::new(|_| {}),
    )
    .expect("start_lazy_off");

    // 0 threads, 0 bound sockets, 0 Tor/DoH loops while in lazy Off
    assert_eq!(mgr.status().mode, TunnelMode::Off);
    assert_eq!(mgr.status().state, TunnelConnectionState::Off);
    assert_eq!(mgr.proxy_port(), 0);
    assert!(!mgr.is_runtime_active());

    // Probing test_connection in lazy Off does not wake up any background runtime threads
    let probe = mgr.test_connection();
    assert!(probe.ok);
    assert!(!probe.proxy_reachable);
    assert!(!mgr.is_runtime_active());
    assert_eq!(mgr.proxy_port(), 0);

    // Updating config while Off keeps runtime dormant
    let updated = mgr.update_config(TunnelRuntimeConfig {
        dpi_chunk_size: 4,
        ..TunnelRuntimeConfig::default()
    });
    assert_eq!(updated.mode, TunnelMode::Off);
    assert!(!mgr.is_runtime_active());
    assert_eq!(mgr.proxy_port(), 0);

    // Activating a non-Off mode boots the runtime & loopback proxy lazily on demand
    let active_status = mgr.set_mode(TunnelMode::Doh).expect("set_mode(Doh)");
    assert_eq!(active_status.mode, TunnelMode::Doh);
    assert_eq!(active_status.state, TunnelConnectionState::Connected);
    assert!(mgr.is_runtime_active());
    assert_ne!(active_status.proxy_port, 0);
    assert_eq!(mgr.proxy_port(), active_status.proxy_port);

    // Proxy works immediately after lazy activation
    let echo_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let echo_port = echo_listener.local_addr().unwrap().port();
    let echo_handle = std::thread::spawn(move || {
        let (mut conn, _) = echo_listener.accept().unwrap();
        let mut buf = [0u8; 7];
        conn.read_exact(&mut buf).unwrap();
        conn.write_all(&buf).unwrap();
        conn.flush().unwrap();
    });

    let mut client =
        TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], mgr.proxy_port()))).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        client,
        "CONNECT 127.0.0.1:{echo_port} HTTP/1.1\r\nHost: 127.0.0.1:{echo_port}\r\n\r\n"
    )
    .unwrap();
    let head = read_http_response_head(&mut client);
    assert!(head.starts_with("HTTP/1.1 200 "), "got: {head}");
    client.write_all(b"LAZY_OK").unwrap();
    client.flush().unwrap();
    let mut echoed = [0u8; 7];
    client.read_exact(&mut echoed).unwrap();
    assert_eq!(&echoed, b"LAZY_OK");

    echo_handle.join().unwrap();
    mgr.shutdown();
}
