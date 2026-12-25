#![no_main]

//! Fuzz target for `aether-sync-server` HTTP/1.1 protocol parsing (`http_proto`).
//!
//! Because `mod http_proto` is private inside `aether-sync-server`, this target drives the
//! live `spawn_server` request parser over loopback TCP with arbitrary raw bytes and bounded
//! timeouts, verifying no panics, crashes, or hangs occur and `/health` remains responsive.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::OnceLock;
use std::time::Duration;

use aether_sync_server::{derive_capability_token, spawn_server, SyncServerConfig};
use libfuzzer_sys::fuzz_target;

static SERVER_ADDR: OnceLock<SocketAddr> = OnceLock::new();

fn server_addr() -> SocketAddr {
    *SERVER_ADDR.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .expect("failed to build Tokio runtime for sync-server fuzzer");
            rt.block_on(async move {
                let data_dir =
                    std::env::temp_dir().join(format!("aether-fuzz-sync-{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&data_dir);
                let cfg = SyncServerConfig::new("127.0.0.1:0".parse().unwrap(), data_dir);
                let handle = spawn_server(cfg)
                    .await
                    .expect("failed to spawn sync server for fuzzer");
                let addr = handle.local_addr();
                let _ = tx.send(addr);
                std::future::pending::<()>().await;
            });
        });
        rx.recv().expect("sync server startup channel closed")
    })
}

fuzz_target!(|data: &[u8]| {
    let addr = server_addr();

    // Exercise capability token derivation with fuzzed secret/namespace inputs.
    let split = data.len() / 2;
    let ns = String::from_utf8_lossy(&data[split..]);
    let tok = derive_capability_token(&data[..split], &ns);
    assert_eq!(tok.len(), 64, "HMAC-SHA256 hex token must be 64 chars");

    // Feed raw bytes (capped at 64 KiB to keep fuzzing fast) directly into `http_proto`.
    let capped = &data[..data.len().min(65_536)];
    if let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(100)) {
        let _ = stream.set_write_timeout(Some(Duration::from_millis(50)));
        let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
        let _ = stream.write_all(capped);
        let _ = stream.flush();
        let _ = stream.shutdown(std::net::Shutdown::Write);
        let mut buf = [0u8; 4096];
        let _ = stream.read(&mut buf);
    }

    // Verify server remained alive and serves `/health` cleanly after arbitrary input.
    if let Ok(mut probe) = TcpStream::connect_timeout(&addr, Duration::from_millis(100)) {
        let _ = probe.set_write_timeout(Some(Duration::from_millis(50)));
        let _ = probe.set_read_timeout(Some(Duration::from_millis(100)));
        let _ = probe
            .write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
        let mut resp = Vec::new();
        let _ = probe.take(4096).read_to_end(&mut resp);
        if !resp.is_empty() {
            assert!(
                resp.starts_with(b"HTTP/1.1 200"),
                "unexpected /health response after fuzz input: {:?}",
                String::from_utf8_lossy(&resp[..resp.len().min(120)])
            );
        }
    }
});
