mod common;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use aether_tunnel::dpi::reassemble_tls_handshake_records;
use aether_tunnel::{
    TunnelConnectionState, TunnelManager, TunnelMode, TunnelRuntimeConfig, TunnelStatus,
};
use common::{read_http_response_head, TempDirGuard};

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
