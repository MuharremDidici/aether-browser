use std::net::SocketAddr;
use std::path::PathBuf;

use aether_sync_server::{run_server, SyncServerConfig};

fn env_usize(name: &str) -> Option<usize> {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|v| *v > 0)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let addr_str =
        std::env::var("AETHER_SYNC_ADDR").unwrap_or_else(|_| "127.0.0.1:8787".to_string());
    let bind_addr: SocketAddr = addr_str.parse()?;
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

    run_server(config).await
}
