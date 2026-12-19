use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::watch;

use super::copy_half_with_shutdown_timeout;
use super::listener::wait_for_epoch_change;

const RELAY_IDLE_TIMEOUT: Duration = Duration::from_secs(180);
pub(super) const RELAY_BUF_SIZE: usize = 16 * 1024;

pub(super) const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy)]
pub(super) struct RelayCopyConfig<'a> {
    pub(super) bytes_counter: &'a AtomicU64,
    pub(super) epoch: std::time::Instant,
    pub(super) last_activity_us: &'a AtomicU64,
    pub(super) shutdown_timeout: Duration,
    pub(super) flush_per_chunk: bool,
}

pub(super) async fn relay_until_mode_change<A, B>(
    client: &mut A,
    upstream: &mut B,
    bytes_counter: &AtomicU64,
    mode_rx: &mut watch::Receiver<u64>,
    initial_mode_epoch: u64,
    circuit_watch: Option<(&mut watch::Receiver<u64>, u64)>,
    flush_upstream_per_chunk: bool,
) -> std::io::Result<()>
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    match circuit_watch {
        Some((circuit_rx, initial_circuit)) => {
            tokio::select! {
                _ = wait_for_epoch_change(mode_rx, initial_mode_epoch) => Ok(()),
                _ = wait_for_epoch_change(circuit_rx, initial_circuit) => Ok(()),
                res = relay_bidirectional(client, upstream, bytes_counter, flush_upstream_per_chunk) => res,
            }
        }
        None => {
            tokio::select! {
                _ = wait_for_epoch_change(mode_rx, initial_mode_epoch) => Ok(()),
                res = relay_bidirectional(client, upstream, bytes_counter, flush_upstream_per_chunk) => res,
            }
        }
    }
}

async fn relay_bidirectional<A, B>(
    client: &mut A,
    upstream: &mut B,
    bytes_counter: &AtomicU64,
    flush_upstream_per_chunk: bool,
) -> std::io::Result<()>
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    relay_bidirectional_inner(
        client,
        upstream,
        bytes_counter,
        RELAY_IDLE_TIMEOUT,
        flush_upstream_per_chunk,
        false,
    )
    .await
}

/// Relays bytes bidirectionally using a single shared idle-deadline `tokio::time::timeout`
/// across both halves so active asymmetric streams never time out and idle keep-alive sockets
/// incur zero periodic wakeups.
pub async fn relay_bidirectional_with_timeout<A, B>(
    client: &mut A,
    upstream: &mut B,
    bytes_counter: &AtomicU64,
    idle_timeout: Duration,
) -> std::io::Result<()>
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    relay_bidirectional_inner(client, upstream, bytes_counter, idle_timeout, false, false).await
}

async fn relay_bidirectional_inner<A, B>(
    client: &mut A,
    upstream: &mut B,
    bytes_counter: &AtomicU64,
    idle_timeout: Duration,
    flush_upstream_per_chunk: bool,
    flush_client_per_chunk: bool,
) -> std::io::Result<()>
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    let epoch = std::time::Instant::now();
    let last_activity_us = AtomicU64::new(0);
    let (mut c_read, mut c_write) = tokio::io::split(client);
    let (mut u_read, mut u_write) = tokio::io::split(upstream);

    let relay_fut = async {
        tokio::try_join!(
            copy_half_with_shutdown_timeout(
                &mut c_read,
                &mut u_write,
                RelayCopyConfig {
                    bytes_counter,
                    epoch,
                    last_activity_us: &last_activity_us,
                    shutdown_timeout: SHUTDOWN_TIMEOUT,
                    flush_per_chunk: flush_upstream_per_chunk,
                },
            ),
            copy_half_with_shutdown_timeout(
                &mut u_read,
                &mut c_write,
                RelayCopyConfig {
                    bytes_counter,
                    epoch,
                    last_activity_us: &last_activity_us,
                    shutdown_timeout: SHUTDOWN_TIMEOUT,
                    flush_per_chunk: flush_client_per_chunk,
                },
            ),
        )
    };
    tokio::pin!(relay_fut);

    let res = loop {
        let now_us = epoch.elapsed().as_micros() as u64;
        let last_us = last_activity_us.load(Ordering::Acquire);
        let elapsed = Duration::from_micros(now_us.saturating_sub(last_us));
        if elapsed >= idle_timeout {
            break Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "proxy relay idle timeout",
            ));
        }
        let remaining = idle_timeout - elapsed;
        match tokio::time::timeout(remaining, &mut relay_fut).await {
            Ok(join_res) => break join_res,
            Err(_) => continue,
        }
    };

    match res {
        Ok(_) => Ok(()),
        Err(e) => {
            if matches!(
                e.kind(),
                std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::ConnectionAborted
                    | std::io::ErrorKind::BrokenPipe
                    | std::io::ErrorKind::UnexpectedEof
                    | std::io::ErrorKind::TimedOut
            ) {
                Ok(())
            } else {
                Err(e)
            }
        }
    }
}
