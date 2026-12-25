use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use aether_sync_server::{run_server, SyncServerConfig};

fn env_usize(name: &str) -> Option<usize> {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|v| *v > 0)
}

fn env_u64(name: &str) -> Option<u64> {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|v| *v > 0)
}

fn run_healthcheck(bind_addr: SocketAddr) -> bool {
    let target = match bind_addr {
        SocketAddr::V4(v4) if v4.ip().is_unspecified() => {
            SocketAddr::from(([127, 0, 0, 1], v4.port()))
        }
        SocketAddr::V6(v6) if v6.ip().is_unspecified() => {
            SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], v6.port()))
        }
        other => other,
    };
    let Ok(mut stream) = TcpStream::connect_timeout(&target, Duration::from_secs(3)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
    if stream
        .write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .is_err()
    {
        return false;
    }
    let mut buf = [0u8; 64];
    let Ok(n) = stream.read(&mut buf) else {
        return false;
    };
    let head = std::str::from_utf8(&buf[..n]).unwrap_or("");
    head.starts_with("HTTP/1.1 200 ") || head.starts_with("HTTP/1.0 200 ")
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let addr_str =
        std::env::var("AETHER_SYNC_ADDR").unwrap_or_else(|_| "127.0.0.1:8787".to_string());
    let bind_addr: SocketAddr = addr_str.parse()?;
    if std::env::args().any(|a| a == "--healthcheck") {
        std::process::exit(if run_healthcheck(bind_addr) { 0 } else { 1 });
    }
    let data_dir = PathBuf::from(
        std::env::var("AETHER_SYNC_DATA_DIR").unwrap_or_else(|_| "./aether-sync-data".to_string()),
    );
    let capability_secret = std::env::var("AETHER_SYNC_CAPABILITY_SECRET")
        .ok()
        .map(|s| s.into_bytes())
        .filter(|b| !b.is_empty());

    let mut config = SyncServerConfig::new(bind_addr, data_dir);
    config.capability_secret = capability_secret;
    if let Some(v) = env_usize("AETHER_SYNC_MAX_DELTA_BYTES") {
        config.max_delta_bytes = v;
    }
    if let Some(v) = env_usize("AETHER_SYNC_MAX_CHECKPOINT_BYTES") {
        config.max_checkpoint_bytes = v;
    }
    if let Some(v) = env_usize("AETHER_SYNC_MAX_PULL_RAW_BYTES") {
        config.max_pull_raw_bytes = v;
    }
    if let Some(v) = env_usize("AETHER_SYNC_MAX_OPEN_NAMESPACES") {
        config.max_open_namespaces = v;
    }
    if let Some(v) = env_u64("AETHER_SYNC_OPEN_NAMESPACE_IDLE_TTL_SECS") {
        config.open_namespace_idle_ttl_secs = v;
    }
    if let Some(v) = env_u64("AETHER_SYNC_PAIR_TTL_SECS") {
        config.pair_ttl_secs = v;
    }
    if let Some(v) = env_u64("AETHER_SYNC_PAIR_MAX_ATTEMPTS") {
        config.pair_max_attempts = v.min(u32::MAX as u64) as u32;
    }
    if let Some(v) = env_usize("AETHER_SYNC_MAX_PAIR_MSG_BYTES") {
        config.max_pair_msg_bytes = v;
    }
    if let Some(v) = env_usize("AETHER_SYNC_MAX_ACTIVE_PAIR_ROOMS") {
        config.max_active_pair_rooms = v;
    }
    if let Some(v) = env_usize("AETHER_SYNC_PAIR_CREATE_PER_IP_LIMIT") {
        config.pair_create_per_ip_limit = v;
    }
    if let Some(v) = env_u64("AETHER_SYNC_PAIR_CREATE_RATE_WINDOW_SECS") {
        config.pair_create_rate_window_secs = v;
    }
    if let Some(v) = env_usize("AETHER_SYNC_PAIR_OPS_PER_IP_LIMIT") {
        config.pair_ops_per_ip_limit = v;
    }
    if let Some(v) = env_u64("AETHER_SYNC_PAIR_OPS_RATE_WINDOW_SECS") {
        config.pair_ops_rate_window_secs = v;
    }
    if let Some(v) = env_usize("AETHER_SYNC_MAX_NS_DELTAS") {
        config.max_ns_deltas = v;
    }
    if let Some(v) = env_usize("AETHER_SYNC_MAX_NS_BYTES") {
        config.max_ns_bytes = v;
    }
    if let Some(v) = env_usize("AETHER_SYNC_NS_RATE_PER_IP_LIMIT") {
        config.ns_rate_per_ip_limit = v;
    }
    if let Some(v) = env_u64("AETHER_SYNC_NS_RATE_WINDOW_SECS") {
        config.ns_rate_window_secs = v;
    }
    if let Some(v) = env_usize("AETHER_SYNC_MAX_SEND_TAB_BYTES") {
        config.max_send_tab_bytes = v;
    }
    if let Some(v) = env_usize("AETHER_SYNC_MAX_SEND_TAB_INBOX") {
        config.max_send_tab_inbox = v;
    }
    if let Some(v) = env_usize("AETHER_SYNC_MAX_CONNS_PER_IP") {
        config.max_conns_per_ip = v;
    }
    if let Ok(raw) = std::env::var("AETHER_SYNC_TRUSTED_PROXIES") {
        for part in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let ip: std::net::IpAddr = part.parse().map_err(|e| {
                format!("invalid IP in AETHER_SYNC_TRUSTED_PROXIES ('{part}'): {e}")
            })?;
            config.trusted_proxies.push(ip);
        }
    }

    run_server(config).await
}
