#[cfg(not(target_os = "windows"))]
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::sync::watch;

use super::{bind_std_loopback_listener, spawn_listener_accept_loop, ProxySharedState};

impl ProxySharedState {
    pub fn add_bound_proxy_port(&self, port: u16) {
        if port == 0 {
            return;
        }
        if let Ok(mut guard) = self.bound_proxy_ports.write() {
            if !guard.contains(&port) {
                guard.push(port);
            }
        }
    }

    pub fn bound_proxy_ports_snapshot(&self) -> Vec<u16> {
        let mut ports = self
            .bound_proxy_ports
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();
        let primary = self.local_proxy_port.load(Ordering::Acquire);
        if primary != 0 && !ports.contains(&primary) {
            ports.push(primary);
        }
        ports
    }
}

pub(super) struct ActiveConnGuard {
    counter: Arc<ProxySharedState>,
}

impl ActiveConnGuard {
    pub(super) fn enter(state: Arc<ProxySharedState>) -> Self {
        state.active_connections.fetch_add(1, Ordering::Relaxed);
        Self { counter: state }
    }
}

impl Drop for ActiveConnGuard {
    fn drop(&mut self) {
        self.counter
            .active_connections
            .fetch_sub(1, Ordering::Relaxed);
    }
}

pub(super) async fn wait_for_shutdown(rx: &mut watch::Receiver<bool>) {
    while !*rx.borrow() {
        if rx.changed().await.is_err() {
            break;
        }
    }
}

pub(super) async fn wait_for_epoch_change(rx: &mut watch::Receiver<u64>, initial: u64) {
    while *rx.borrow() == initial {
        if rx.changed().await.is_err() {
            break;
        }
    }
}

/// Polls every 1.5s to adopt `port` on `127.0.0.1` once a prior browser instance exits and
/// releases it, seamlessly taking over shared loopback proxy traffic for existing tabs.
pub fn spawn_standby_port_adoption(
    port: u16,
    state: Arc<ProxySharedState>,
    mut shutdown_rx: watch::Receiver<bool>,
    on_adopted: Arc<dyn Fn(u16) + Send + Sync>,
) {
    if port == 0 {
        return;
    }
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = wait_for_shutdown(&mut shutdown_rx) => break,
                _ = tokio::time::sleep(Duration::from_millis(1500)) => {
                    if *shutdown_rx.borrow() || state.shutting_down.load(Ordering::Acquire) {
                        break;
                    }
                    let adopted = {
                        #[cfg(target_os = "windows")]
                        let res = super::win_sock_exclusive::bind_exclusive_loopback(port);
                        #[cfg(not(target_os = "windows"))]
                        let res = std::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port)));
                        res.and_then(|l| {
                            l.set_nonblocking(true)?;
                            TcpListener::from_std(l)
                        })
                    };
                    if let Ok(listener) = adopted {
                        on_adopted(port);
                        spawn_listener_accept_loop(listener, state, shutdown_rx);
                        break;
                    }
                }
            }
        }
    });
}

/// Binds the local loopback proxy strictly on `127.0.0.1:0` and spawns the accept loop.
pub async fn start_loopback_proxy(
    state: Arc<ProxySharedState>,
    shutdown_rx: watch::Receiver<bool>,
) -> Result<u16, String> {
    start_loopback_proxy_with_preferred_port(state, shutdown_rx, None).await
}

/// Binds the local loopback proxy strictly on `127.0.0.1`, trying `preferred_port` first if
/// provided and falling back to an ephemeral port (`127.0.0.1:0`) if that port is already in use.
pub async fn start_loopback_proxy_with_preferred_port(
    state: Arc<ProxySharedState>,
    shutdown_rx: watch::Receiver<bool>,
    preferred_port: Option<u16>,
) -> Result<u16, String> {
    let (std_listener, port) = bind_std_loopback_listener(preferred_port)?;
    let listener = TcpListener::from_std(std_listener)
        .map_err(|e| format!("failed to adopt loopback proxy listener: {e}"))?;

    spawn_listener_accept_loop(listener, state, shutdown_rx);

    Ok(port)
}
