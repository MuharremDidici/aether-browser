use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::AsyncWrite;

use super::auth::{check_proxy_auth_header, verify_proxy_auth_header, ProxyAuthCheck};
use super::connect::{
    connect_via_addrs, interleave_happy_eyeballs_ips, resolve_host_ipv4_first,
    validate_resolved_ips, ConnectError,
};
use super::http::{build_forwarded_http_request, validate_forwarded_headers};
use super::relay::{RelayCopyConfig, RELAY_BUF_SIZE, SHUTDOWN_TIMEOUT};
use super::{bind_std_loopback_listener, copy_half_with_shutdown_timeout};

#[test]
fn forwarded_http_request_strips_keep_alive_and_injects_connection_close() {
    let headers = [
        "Host: example.com",
        "Connection: keep-alive, X-Custom-Hop",
        "Proxy-Connection: keep-alive",
        "Keep-Alive: timeout=5, max=100",
        "Proxy-Authorization: Basic secret",
        "X-Custom-Hop: drop-me",
        "User-Agent: Aether/2.0",
    ];
    let req = build_forwarded_http_request(
        "GET",
        "/index.html",
        "HTTP/1.1",
        "example.com",
        80,
        &headers,
    );
    assert!(req.starts_with("GET /index.html HTTP/1.1\r\n"));
    assert!(req.contains("Host: example.com\r\n"));
    assert!(req.contains("User-Agent: Aether/2.0\r\n"));
    assert!(req.ends_with("Connection: close\r\n\r\n"));
    assert!(!req.contains("keep-alive"));
    assert!(!req.contains("Proxy-Connection"));
    assert!(!req.contains("Keep-Alive"));
    assert!(!req.contains("Proxy-Authorization"));
    assert!(!req.contains("X-Custom-Hop"));
}

#[test]
fn forwarded_http_request_preserves_websocket_upgrade_and_brackets_ipv6_host() {
    let headers = [
        "Connection: keep-alive, Upgrade",
        "Upgrade: websocket",
        "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==",
        "Sec-WebSocket-Version: 13",
    ];
    let req = build_forwarded_http_request("GET", "/ws", "HTTP/1.1", "2001:db8::1", 8080, &headers);
    assert!(req.contains("Host: [2001:db8::1]:8080\r\n"));
    assert!(req.contains("Upgrade: websocket\r\n"));
    assert!(req.ends_with("Connection: Upgrade\r\n\r\n"));
}

#[test]
fn happy_eyeballs_interleaves_v4_first_and_dedups() {
    let ips: Vec<IpAddr> = vec![
        "2606:4700:4700::1111".parse().unwrap(),
        "2606:4700:4700::1001".parse().unwrap(),
        "1.1.1.1".parse().unwrap(),
        "1.1.1.1".parse().unwrap(),
        "1.0.0.1".parse().unwrap(),
    ];
    let ordered = interleave_happy_eyeballs_ips(&ips);
    assert_eq!(
        ordered,
        vec![
            "1.1.1.1".parse::<IpAddr>().unwrap(),
            "2606:4700:4700::1111".parse::<IpAddr>().unwrap(),
            "1.0.0.1".parse::<IpAddr>().unwrap(),
            "2606:4700:4700::1001".parse::<IpAddr>().unwrap(),
        ]
    );
}

#[test]
fn rejects_smuggled_headers_and_protects_framing_headers_from_connection_stripping() {
    assert!(validate_forwarded_headers(
        "HTTP/1.1",
        &[
            "Host: example.com",
            "Content-Length: 5",
            "Transfer-Encoding: chunked",
        ]
    )
    .is_err());
    assert!(validate_forwarded_headers(
        "HTTP/1.1",
        &[
            "Host: example.com",
            "Content-Length: 5",
            "Content-Length: 10",
        ]
    )
    .is_err());
    assert!(validate_forwarded_headers("HTTP/1.1", &["Host: a", "Host: b"]).is_err());
    assert!(validate_forwarded_headers("HTTP/1.1", &["Content-Length : 5"]).is_err());
    assert!(validate_forwarded_headers("HTTP/1.1", &["X-Bad: foo\nInjected: bar"]).is_err());

    // `Connection: Content-Length, Host` must NOT strip framing/Host headers
    let headers = [
        "Host: example.com",
        "Connection: Content-Length, Host, X-Drop",
        "Content-Length: 4",
        "X-Drop: bye",
    ];
    assert!(validate_forwarded_headers("HTTP/1.1", &headers).is_ok());
    let out = build_forwarded_http_request("POST", "/api", "HTTP/1.1", "example.com", 80, &headers);
    assert!(out.contains("Host: example.com\r\n"));
    assert!(out.contains("Content-Length: 4\r\n"));
    assert!(!out.contains("X-Drop"));
}

#[tokio::test]
async fn resolve_host_ipv4_first_handles_literals_and_localhost() {
    assert_eq!(
        resolve_host_ipv4_first("1.1.1.1", 443).await.unwrap(),
        vec!["1.1.1.1".parse::<IpAddr>().unwrap()]
    );
    assert_eq!(
        resolve_host_ipv4_first("[::1]", 443).await.unwrap(),
        vec!["::1".parse::<IpAddr>().unwrap()]
    );
    let local = resolve_host_ipv4_first("localhost", 80).await.unwrap();
    assert!(!local.is_empty());
    assert!(local[0].is_ipv4());
    assert!(resolve_host_ipv4_first("", 80).await.is_err());

    // Strict no-LAN resolved IP validation blocks private IPs when requested
    assert!(validate_resolved_ips(&["127.0.0.1".parse().unwrap()], 80, &[47189], true).is_err());
    assert!(validate_resolved_ips(&["192.168.1.1".parse().unwrap()], 80, &[47189], true).is_err());
    assert!(validate_resolved_ips(&["1.1.1.1".parse().unwrap()], 443, &[47189], true).is_ok());
}

#[test]
fn proxy_auth_header_verifies_basic_token_in_constant_time() {
    // "secret" -> "c2VjcmV0", ":secret" -> "OnNlY3JldA==", "aether:secret" -> "YWV0aGVyOnNlY3JldA=="
    assert!(verify_proxy_auth_header(
        &["Host: example.com", "Proxy-Authorization: Basic c2VjcmV0"],
        "secret"
    ));
    assert!(verify_proxy_auth_header(
        &["Proxy-Authorization: Basic OnNlY3JldA=="],
        "secret"
    ));
    assert!(verify_proxy_auth_header(
        &["proxy-authorization: basic YWV0aGVyOnNlY3JldA=="],
        "secret"
    ));
    assert!(!verify_proxy_auth_header(&["Host: example.com"], "secret"));
    assert!(!verify_proxy_auth_header(
        &["Proxy-Authorization: Bearer c2VjcmV0"],
        "secret"
    ));
    assert!(!verify_proxy_auth_header(
        &["Proxy-Authorization: Basic d3Jvbmc="],
        "secret"
    ));
    assert!(!verify_proxy_auth_header(
        &[
            "Proxy-Authorization: Basic c2VjcmV0",
            "Proxy-Authorization: Basic c2VjcmV0"
        ],
        "secret"
    ));

    assert_eq!(
        check_proxy_auth_header(&["Host: example.com"], "secret"),
        ProxyAuthCheck::Missing
    );
    assert_eq!(
        check_proxy_auth_header(&["Proxy-Authorization: Basic c2VjcmV0"], "secret"),
        ProxyAuthCheck::Valid
    );
    assert_eq!(
        check_proxy_auth_header(&["Proxy-Authorization: Basic d3Jvbmc="], "secret"),
        ProxyAuthCheck::Invalid
    );
    assert_eq!(
        check_proxy_auth_header(&["Proxy-Authorization: "], "secret"),
        ProxyAuthCheck::Invalid
    );
}

#[tokio::test]
async fn proxy_auth_cold_start_missing_headers_never_lock_out_and_valid_clears_lockout() {
    use super::start_loopback_proxy;
    use super::ProxySharedState;
    use crate::doh::DohResolver;
    use crate::lanes::WorkspaceLaneRouter;
    use crate::tor::TorEngine;
    use crate::{TunnelMode, TunnelRuntimeConfig};
    use std::collections::HashMap;
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64};
    use std::sync::{Mutex, RwLock};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio::sync::watch;

    let (mode_epoch_tx, _mode_epoch_rx) = watch::channel(0u64);
    let state = Arc::new(ProxySharedState {
        mode: RwLock::new(TunnelMode::Off),
        config: RwLock::new(TunnelRuntimeConfig::default()),
        doh: Arc::new(DohResolver::new("cloudflare", "")),
        tor: Arc::new(TorEngine::new(
            std::env::temp_dir().join("aether-proxy-auth-test-tor"),
        )),
        lane_router: Arc::new(WorkspaceLaneRouter::new()),
        active_connections: AtomicU32::new(0),
        bytes_proxied: AtomicU64::new(0),
        blocked_leaks: AtomicU64::new(0),
        shutting_down: AtomicBool::new(false),
        mode_epoch: AtomicU64::new(0),
        mode_epoch_tx,
        local_proxy_port: AtomicU16::new(0),
        bound_proxy_ports: RwLock::new(Vec::new()),
        proxy_auth_token: RwLock::new(Some("secret".to_string())),
        proxy_auth_realm: RwLock::new(Some("Aether Test".to_string())),
        workspace_proxy_passwords: RwLock::new(HashMap::new()),
        proxy_config_error: RwLock::new(None),
        auth_failures: Mutex::new(HashMap::new()),
    });
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let port = start_loopback_proxy(Arc::clone(&state), shutdown_rx)
        .await
        .expect("start loopback proxy");
    state.local_proxy_port.store(port, Ordering::Release);
    state.add_bound_proxy_port(port);

    // 1. 20 concurrent cold-start CONNECT requests with no Proxy-Authorization header.
    let mut handles = Vec::new();
    for _ in 0..20 {
        handles.push(tokio::spawn(async move {
            let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            s.write_all(b"CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n")
                .await
                .unwrap();
            let mut buf = [0u8; 512];
            let n = s.read(&mut buf).await.unwrap();
            String::from_utf8_lossy(&buf[..n]).into_owned()
        }));
    }
    for h in handles {
        let resp = h.await.unwrap();
        assert!(
            resp.starts_with("HTTP/1.1 407 Proxy Authentication Required"),
            "expected 407 challenge, got: {resp}"
        );
    }
    let localhost = IpAddr::V4(Ipv4Addr::LOCALHOST);
    assert!(
        state.check_auth_rate_limit(localhost).is_none(),
        "missing auth headers must never trigger rate-limit lockout"
    );

    // 2. Valid credentials succeed immediately (past auth; blocked as self-loop 403 proves auth passed).
    let mut ok_sock = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let req = format!(
        "CONNECT 127.0.0.1:{port} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nProxy-Authorization: Basic c2VjcmV0\r\n\r\n"
    );
    ok_sock.write_all(req.as_bytes()).await.unwrap();
    let mut buf = [0u8; 512];
    let n = ok_sock.read(&mut buf).await.unwrap();
    let resp = String::from_utf8_lossy(&buf[..n]);
    assert!(
        resp.starts_with("HTTP/1.1 403 Forbidden"),
        "expected valid creds to pass 407 gate into policy check, got: {resp}"
    );

    // 3. Repeated invalid credentials drain the per-peer token bucket...
    for _ in 0..6 {
        let mut bad_sock = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        bad_sock
            .write_all(
                b"CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\nProxy-Authorization: Basic d3Jvbmc=\r\n\r\n",
            )
            .await
            .unwrap();
        let mut tmp = [0u8; 256];
        let _ = bad_sock.read(&mut tmp).await;
    }
    assert!(
        state.check_auth_rate_limit(localhost).is_some(),
        "exhausted invalid-auth token bucket must apply per-connection backoff"
    );

    // 4. ...yet a request presenting the valid session token is NEVER dropped/locked out.
    let mut rescue_sock = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    rescue_sock.write_all(req.as_bytes()).await.unwrap();
    let n = rescue_sock.read(&mut buf).await.unwrap();
    let rescue_resp = String::from_utf8_lossy(&buf[..n]);
    assert!(
        rescue_resp.starts_with("HTTP/1.1 403 Forbidden"),
        "expected valid creds to succeed even with empty invalid-auth bucket, got: {rescue_resp}"
    );
    // Bucket remains drained until token refill interval elapses (single valid request does not wipe it).
    assert!(state.check_auth_rate_limit(localhost).is_some());

    let _ = shutdown_tx.send(true);
}

#[tokio::test]
async fn connect_via_addrs_blocks_resolved_self_loop_and_metadata_ips() {
    let err = connect_via_addrs(&["127.0.0.1".parse().unwrap()], 47189, &[47189], false)
        .await
        .unwrap_err();
    assert!(matches!(err, ConnectError::Security(_)));

    let err_v6 = connect_via_addrs(&["::1".parse().unwrap()], 47189, &[47189], false)
        .await
        .unwrap_err();
    assert!(matches!(err_v6, ConnectError::Security(_)));

    let err_meta = connect_via_addrs(
        &[
            "1.1.1.1".parse().unwrap(),
            "169.254.169.254".parse().unwrap(),
        ],
        80,
        &[47189],
        false,
    )
    .await
    .unwrap_err();
    assert!(matches!(err_meta, ConnectError::Security(_)));

    let err_meta_v6 = connect_via_addrs(&["fd00:ec2::254".parse().unwrap()], 80, &[47189], false)
        .await
        .unwrap_err();
    assert!(matches!(err_meta_v6, ConnectError::Security(_)));
}

#[test]
fn bind_std_loopback_listener_enforces_exclusive_port_and_falls_back() {
    let (listener1, port1) = bind_std_loopback_listener(None).unwrap();
    assert_ne!(port1, 0);
    // Second bind requesting the same preferred port cannot co-bind and falls back to ephemeral
    let (listener2, port2) = bind_std_loopback_listener(Some(port1)).unwrap();
    assert_ne!(port2, 0);
    assert_ne!(port1, port2);
    drop(listener2);
    drop(listener1);
}

#[test]
fn rewrites_mismatched_host_and_rejects_http10_or_invalid_transfer_encoding() {
    // Mismatched Host header must be rewritten to match dialed authority
    let req = build_forwarded_http_request(
        "GET",
        "/admin",
        "HTTP/1.1",
        "victim.example",
        8443,
        &["Host: attacker.evil", "Accept: */*"],
    );
    assert!(req.contains("Host: victim.example:8443\r\n"));
    assert!(!req.contains("attacker.evil"));

    // HTTP/1.0 must reject Transfer-Encoding
    assert!(validate_forwarded_headers(
        "HTTP/1.0",
        &["Host: example.com", "Transfer-Encoding: chunked"],
    )
    .is_err());

    // Duplicate or non-standard Transfer-Encoding must be rejected
    assert!(validate_forwarded_headers(
        "HTTP/1.1",
        &[
            "Host: example.com",
            "Transfer-Encoding: chunked",
            "Transfer-Encoding: chunked",
        ],
    )
    .is_err());
    assert!(validate_forwarded_headers(
        "HTTP/1.1",
        &["Host: example.com", "Transfer-Encoding: xchunked"],
    )
    .is_err());
    assert!(validate_forwarded_headers(
        "HTTP/1.1",
        &["Host: example.com", "Transfer-Encoding: identity"],
    )
    .is_err());
    assert!(validate_forwarded_headers(
        "HTTP/1.1",
        &["Host: example.com", "Transfer-Encoding: chunked, gzip"],
    )
    .is_err());
    assert!(validate_forwarded_headers(
        "HTTP/1.1",
        &["Host: example.com", "Transfer-Encoding: gzip, chunked"],
    )
    .is_ok());
    // RFC 7230 tchar characters in header names must be accepted
    assert!(validate_forwarded_headers(
        "HTTP/1.1",
        &["Host: example.com", "X-Custom+Tag~1*2!#$_`: ok"],
    )
    .is_ok());
}

#[tokio::test]
async fn copy_half_with_idle_times_out_stalled_shutdown() {
    use std::pin::Pin;
    use std::task::{Context, Poll};

    struct StalledShutdownWriter;
    impl AsyncWrite for StalledShutdownWriter {
        fn poll_write(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            buf: &[u8],
        ) -> Poll<std::io::Result<usize>> {
            Poll::Ready(Ok(buf.len()))
        }
        fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Poll::Ready(Ok(()))
        }
        fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Poll::Pending
        }
    }

    let mut reader = tokio::io::empty();
    let mut writer = StalledShutdownWriter;
    let bytes_counter = AtomicU64::new(0);
    let epoch = std::time::Instant::now();
    let last_activity_us = AtomicU64::new(0);
    let res = copy_half_with_shutdown_timeout(
        &mut reader,
        &mut writer,
        RelayCopyConfig {
            bytes_counter: &bytes_counter,
            epoch,
            last_activity_us: &last_activity_us,
            shutdown_timeout: Duration::from_millis(20),
            flush_per_chunk: false,
        },
    )
    .await;
    assert!(res.is_ok());
}

#[test]
fn forwarded_http_request_strips_x_aether_first_party_header() {
    let headers = [
        "Host: cdn.tracker.test",
        "X-Aether-First-Party: https://news.example.com/article",
        "x-aether-no-lan: 1",
        "Accept: */*",
    ];
    let req = build_forwarded_http_request(
        "GET",
        "/script.js",
        "HTTP/1.1",
        "cdn.tracker.test",
        80,
        &headers,
    );
    assert!(!req.to_ascii_lowercase().contains("x-aether-first-party"));
    assert!(!req.to_ascii_lowercase().contains("x-aether-no-lan"));
    assert!(req.contains("Accept: */*\r\n"));
}

#[tokio::test]
async fn copy_half_relays_bulk_16k_chunks_with_optional_flush() {
    use std::pin::Pin;
    use std::sync::atomic::AtomicUsize;
    use std::task::{Context, Poll};

    struct CountingWriter {
        written: Vec<u8>,
        flush_count: Arc<AtomicUsize>,
    }
    impl AsyncWrite for CountingWriter {
        fn poll_write(
            mut self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            buf: &[u8],
        ) -> Poll<std::io::Result<usize>> {
            self.written.extend_from_slice(buf);
            Poll::Ready(Ok(buf.len()))
        }
        fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            self.flush_count.fetch_add(1, Ordering::Relaxed);
            Poll::Ready(Ok(()))
        }
        fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    let payload = vec![0x5Au8; 256 * 1024 + 123];

    // 1. Raw TcpStream mode (flush_per_chunk = false): zero per-chunk flushes
    let flushes_no = Arc::new(AtomicUsize::new(0));
    let mut reader_no = std::io::Cursor::new(payload.clone());
    let mut writer_no = CountingWriter {
        written: Vec::new(),
        flush_count: Arc::clone(&flushes_no),
    };
    let bytes_no = AtomicU64::new(0);
    let last_no = AtomicU64::new(0);
    copy_half_with_shutdown_timeout(
        &mut reader_no,
        &mut writer_no,
        RelayCopyConfig {
            bytes_counter: &bytes_no,
            epoch: std::time::Instant::now(),
            last_activity_us: &last_no,
            shutdown_timeout: SHUTDOWN_TIMEOUT,
            flush_per_chunk: false,
        },
    )
    .await
    .unwrap();
    assert_eq!(writer_no.written.len(), payload.len());
    assert_eq!(bytes_no.load(Ordering::Relaxed) as usize, payload.len());
    assert_eq!(flushes_no.load(Ordering::Relaxed), 0);

    // 2. Arti DataStream mode (flush_per_chunk = true): flushes once per 16 KiB chunk (17 chunks)
    let flushes_yes = Arc::new(AtomicUsize::new(0));
    let mut reader_yes = std::io::Cursor::new(payload.clone());
    let mut writer_yes = CountingWriter {
        written: Vec::new(),
        flush_count: Arc::clone(&flushes_yes),
    };
    let bytes_yes = AtomicU64::new(0);
    let last_yes = AtomicU64::new(0);
    copy_half_with_shutdown_timeout(
        &mut reader_yes,
        &mut writer_yes,
        RelayCopyConfig {
            bytes_counter: &bytes_yes,
            epoch: std::time::Instant::now(),
            last_activity_us: &last_yes,
            shutdown_timeout: SHUTDOWN_TIMEOUT,
            flush_per_chunk: true,
        },
    )
    .await
    .unwrap();
    assert_eq!(writer_yes.written.len(), payload.len());
    assert_eq!(
        flushes_yes.load(Ordering::Relaxed),
        payload.len().div_ceil(RELAY_BUF_SIZE)
    );
    assert_eq!(RELAY_BUF_SIZE, 16 * 1024);
}
