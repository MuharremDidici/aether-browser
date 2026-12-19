use std::net::IpAddr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use super::ensure_rustls_ring_provider;
use super::http::{
    connect_doh_tls_stream, send_doh_http_request, DohConnPool, DohPoolKey, DohRequestTarget,
};
use super::wire::{decode_dns_response_doh, encode_dns_query, DNS_RECORD_TYPE_A};

fn test_tls_connector_and_acceptor() -> (TlsConnector, tokio_rustls::TlsAcceptor) {
    use base64::Engine as _;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

    const CA_B64: &str = "MIIBdDCCARqgAwIBAgIUBTHLdfiVm8ilf4p4e++NrUzXFPkwCgYIKoZIzj0EAwIwFzEVMBMGA1UEAwwMQWV0aGVyVGVzdENBMCAXDTI2MTIxNjEwNTUyMVoYDzIwNTQwNTAyMTA1NTIxWjAXMRUwEwYDVQQDDAxBZXRoZXJUZXN0Q0EwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAATw7wEb7BXVHzG4Y/OwKORUbSZBE1FOgIqItFDVUQZQ2oehwDxSnLPvKQAUO6kxUKX9ulvpgaHLr12bydQ6E4rUo0IwQDAPBgNVHRMBAf8EBTADAQH/MA4GA1UdDwEB/wQEAwIBBjAdBgNVHQ4EFgQU3/Daqf0EBSDOE1xS+XgDmxxP45swCgYIKoZIzj0EAwIDSAAwRQIgC6pusi3l/ue0HEuQXTxU8mOSQ7dUr0KB6aLBBd8/FXwCIQD8IANyjhpCpyRZt69J4v1gzKWEmQgPd5jpNjqIrueLtA==";
    const LEAF_B64: &str = "MIIBwjCCAWigAwIBAgIUGD+gJsztbYhgGbwCVyYhfO0ont0wCgYIKoZIzj0EAwIwFzEVMBMGA1UEAwwMQWV0aGVyVGVzdENBMCAXDTI2MTIxNjEwNTUyMloYDzIwNTQwNTAyMTA1NTIyWjAUMRIwEAYDVQQDDAlsb2NhbGhvc3QwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAAT/kUVuBEnoDzFFkeRbqmDaHCS/gSpG4eqPrtd9UTw2WjG5i9OBH+wcWZCjS7tZ3TXmTPuMZvFLANtQnGmApl7wo4GSMIGPMAwGA1UdEwEB/wQCMAAwDgYDVR0PAQH/BAQDAgeAMBMGA1UdJQQMMAoGCCsGAQUFBwMBMBoGA1UdEQQTMBGCCWxvY2FsaG9zdIcEfwAAATAdBgNVHQ4EFgQUTBLsofKgR8tn0IxeghQzC80ES8wwHwYDVR0jBBgwFoAU3/Daqf0EBSDOE1xS+XgDmxxP45swCgYIKoZIzj0EAwIDSAAwRQIgPHZ3oSak4aFxonjyfXGelKVGB0UDtUunSaRgA40T3owCIQDmD29rcn4clV3LRGr0zguK4SU/25F0SedscPGv+tx3hg==";
    const KEY_B64: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg4NhsoMl5EIB6WPprQ0UrIiGgIrG+Wg61iThqxUvvCA+hRANCAAT/kUVuBEnoDzFFkeRbqmDaHCS/gSpG4eqPrtd9UTw2WjG5i9OBH+wcWZCjS7tZ3TXmTPuMZvFLANtQnGmApl7w";

    ensure_rustls_ring_provider();
    let ca_der = base64::engine::general_purpose::STANDARD
        .decode(CA_B64)
        .unwrap();
    let leaf_der = base64::engine::general_purpose::STANDARD
        .decode(LEAF_B64)
        .unwrap();
    let key_der = base64::engine::general_purpose::STANDARD
        .decode(KEY_B64)
        .unwrap();
    let ca_cert = CertificateDer::from(ca_der);
    let leaf_cert = CertificateDer::from(leaf_der);
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_der));

    let server_cfg = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(vec![leaf_cert], key)
    .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server_cfg));

    let mut root_store = rustls::RootCertStore::empty();
    root_store.add(ca_cert).unwrap();
    let client_cfg = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_root_certificates(root_store)
    .with_no_client_auth();
    let connector = TlsConnector::from(Arc::new(client_cfg));

    (connector, acceptor)
}

fn make_synthetic_dns_a_response(query: &[u8], ip: [u8; 4]) -> Vec<u8> {
    let mut resp = query.to_vec();
    resp[2] = 0x81;
    resp[3] = 0x80;
    resp[6..8].copy_from_slice(&1u16.to_be_bytes());
    resp.extend_from_slice(&[0xC0, 0x0C]);
    resp.extend_from_slice(&1u16.to_be_bytes());
    resp.extend_from_slice(&1u16.to_be_bytes());
    resp.extend_from_slice(&60u32.to_be_bytes());
    resp.extend_from_slice(&4u16.to_be_bytes());
    resp.extend_from_slice(&ip);
    resp
}

async fn read_one_http_request(
    stream: &mut tokio_rustls::server::TlsStream<TcpStream>,
) -> Option<(String, Vec<u8>)> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    let header_end = loop {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
    };
    let headers = std::str::from_utf8(&buf[..header_end]).ok()?.to_string();
    let content_len = headers
        .split("\r\n")
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            if k.trim().eq_ignore_ascii_case("content-length") {
                v.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);
    let mut body = buf[header_end + 4..].to_vec();
    while body.len() < content_len {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_len);
    Some((headers, body))
}

#[tokio::test]
async fn doh_conn_pool_reuses_keepalive_and_retries_stale_stream() {
    let (connector, acceptor) = test_tls_connector_and_acceptor();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server_ip: IpAddr = "127.0.0.1".parse().unwrap();

    let tcp_accepts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let tcp_accepts_srv = Arc::clone(&tcp_accepts);

    let srv_handle = tokio::spawn(async move {
        // Connection #1: serves 2 keep-alive requests (1 Content-Length, 1 chunked), then closes abruptly
        let (tcp1, _) = listener.accept().await.unwrap();
        tcp_accepts_srv.fetch_add(1, Ordering::Relaxed);
        let mut tls1 = acceptor.accept(tcp1).await.unwrap();

        // Req 1: Content-Length + Connection: keep-alive
        let (h1, q1) = read_one_http_request(&mut tls1).await.unwrap();
        assert!(h1.to_ascii_lowercase().contains("connection: keep-alive"));
        let r1 = make_synthetic_dns_a_response(&q1, [93, 184, 216, 34]);
        let resp1 = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/dns-message\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
                r1.len()
            );
        tls1.write_all(resp1.as_bytes()).await.unwrap();
        tls1.write_all(&r1).await.unwrap();
        tls1.flush().await.unwrap();

        // Req 2 (same TLS stream!): Chunked + keep-alive
        let (_h2, q2) = read_one_http_request(&mut tls1).await.unwrap();
        let r2 = make_synthetic_dns_a_response(&q2, [93, 184, 216, 35]);
        let chunk_hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/dns-message\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n",
                r2.len()
            );
        tls1.write_all(chunk_hdr.as_bytes()).await.unwrap();
        tls1.write_all(&r2).await.unwrap();
        tls1.write_all(b"\r\n0\r\n\r\n").await.unwrap();
        tls1.flush().await.unwrap();

        // Wait briefly for client to pool tls1, then close tls1 from server side to simulate stale keep-alive
        tokio::time::sleep(Duration::from_millis(30)).await;
        let _ = tls1.shutdown().await;
        drop(tls1);

        // Connection #2: triggered automatically when client discards stale stream & retries
        let (tcp2, _) = listener.accept().await.unwrap();
        tcp_accepts_srv.fetch_add(1, Ordering::Relaxed);
        let mut tls2 = acceptor.accept(tcp2).await.unwrap();
        let (_h3, q3) = read_one_http_request(&mut tls2).await.unwrap();
        let r3 = make_synthetic_dns_a_response(&q3, [93, 184, 216, 36]);
        let resp3 = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/dns-message\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                r3.len()
            );
        tls2.write_all(resp3.as_bytes()).await.unwrap();
        tls2.write_all(&r3).await.unwrap();
        tls2.flush().await.unwrap();
        let _ = tls2.shutdown().await;
    });

    let pool = DohConnPool::new();
    let key: DohPoolKey = (server_ip, port, "localhost".to_string());

    let target = DohRequestTarget {
        bootstrap_ip: server_ip,
        port,
        sni_host: "localhost",
        path: "/dns-query",
    };

    // Query 1 -> opens TCP+TLS #1, returns stream to pool
    let q1 = encode_dns_query("example.com", DNS_RECORD_TYPE_A, 0x1111).unwrap();
    let raw1 = send_doh_http_request(&connector, &pool, target, &q1, false)
        .await
        .unwrap();
    let (ips1, _) = decode_dns_response_doh(&raw1, 0x1111, "example.com").unwrap();
    assert_eq!(ips1, vec!["93.184.216.34".parse::<IpAddr>().unwrap()]);
    assert_eq!(tcp_accepts.load(Ordering::Relaxed), 1);
    assert_eq!(pool.idle_count(&key), 1);

    // Query 2 -> reuses pooled TLS stream #1 (still only 1 TCP accept!)
    let q2 = encode_dns_query("example.com", DNS_RECORD_TYPE_A, 0x2222).unwrap();
    let raw2 = send_doh_http_request(&connector, &pool, target, &q2, false)
        .await
        .unwrap();
    let (ips2, _) = decode_dns_response_doh(&raw2, 0x2222, "example.com").unwrap();
    assert_eq!(ips2, vec!["93.184.216.35".parse::<IpAddr>().unwrap()]);
    assert_eq!(tcp_accepts.load(Ordering::Relaxed), 1);
    assert_eq!(pool.idle_count(&key), 1);

    // Let server close idle stream #1 so it becomes stale
    tokio::time::sleep(Duration::from_millis(80)).await;

    // Query 3 -> takes stale stream, hits close/EOF, transparently retries on TCP+TLS #2!
    // Server responds with `Connection: close` -> NOT returned to pool.
    let q3 = encode_dns_query("example.com", DNS_RECORD_TYPE_A, 0x3333).unwrap();
    let raw3 = send_doh_http_request(&connector, &pool, target, &q3, false)
        .await
        .unwrap();
    let (ips3, _) = decode_dns_response_doh(&raw3, 0x3333, "example.com").unwrap();
    assert_eq!(ips3, vec!["93.184.216.36".parse::<IpAddr>().unwrap()]);
    assert_eq!(tcp_accepts.load(Ordering::Relaxed), 2);
    assert_eq!(pool.idle_count(&key), 0);

    srv_handle.await.unwrap();
}

#[tokio::test]
async fn doh_conn_pool_caps_at_4_idle_and_expires_after_45s() {
    let (connector, acceptor) = test_tls_connector_and_acceptor();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server_ip: IpAddr = "127.0.0.1".parse().unwrap();

    let srv_handle = tokio::spawn(async move {
        for _ in 0..5 {
            let (tcp, _) = listener.accept().await.unwrap();
            let tls = acceptor.accept(tcp).await.unwrap();
            tokio::spawn(async move {
                let _keep = tls;
                tokio::time::sleep(Duration::from_secs(2)).await;
            });
        }
    });

    let pool = DohConnPool::new();
    let key: DohPoolKey = (server_ip, port, "localhost".to_string());
    let t0 = Instant::now();

    for _ in 0..5 {
        let s = connect_doh_tls_stream(&connector, server_ip, port, "localhost")
            .await
            .unwrap();
        pool.put_at(key.clone(), s, t0);
    }
    assert_eq!(pool.idle_count_at(&key, t0 + Duration::from_secs(10)), 4);
    assert_eq!(pool.idle_count_at(&key, t0 + Duration::from_secs(45)), 0);
    assert!(pool.take_at(&key, t0 + Duration::from_secs(45)).is_none());

    srv_handle.abort();
}
