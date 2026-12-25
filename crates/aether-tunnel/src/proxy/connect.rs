use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use tokio::net::TcpStream;
use tokio::task::JoinSet;

use crate::doh::DohResolver;
use crate::security::{
    check_resolved_socket_addr_ports, is_lan_or_local_host, validate_non_tor_target, SecurityError,
};
use aether_core::net::is_ssrf_blocked_ip;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const HAPPY_EYEBALLS_DELAY: Duration = Duration::from_millis(250);
const MAX_CONNECT_CANDIDATES: usize = 6;

pub(super) enum TunnelConnectErr {
    DohFailed,
    Connect(ConnectError),
}

pub(super) async fn connect_doh_or_direct(
    host: &str,
    port: u16,
    local_ports: &[u16],
    doh: &DohResolver,
    use_doh_if_public: bool,
    block_private_ips: bool,
) -> Result<TcpStream, TunnelConnectErr> {
    if let Err(sec) = validate_non_tor_target(host) {
        return Err(TunnelConnectErr::Connect(ConnectError::Security(sec)));
    }
    let is_local_target = host.parse::<IpAddr>().is_ok() || is_lan_or_local_host(host);
    if use_doh_if_public && !is_local_target {
        let ips = doh
            .resolve_host(host)
            .await
            .map_err(|_| TunnelConnectErr::DohFailed)?;
        connect_via_addrs(&ips, port, local_ports, true)
            .await
            .map_err(TunnelConnectErr::Connect)
    } else {
        let effective_block_private = block_private_ips || !is_local_target;
        connect_direct(host, port, local_ports, effective_block_private)
            .await
            .map_err(TunnelConnectErr::Connect)
    }
}

pub(crate) async fn resolve_host_ipv4_first(host: &str, port: u16) -> std::io::Result<Vec<IpAddr>> {
    let trimmed = host.trim().trim_start_matches('[').trim_end_matches(']');
    if trimmed.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "empty host",
        ));
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return Ok(vec![ip]);
    }

    let addrs = tokio::time::timeout(CONNECT_TIMEOUT, tokio::net::lookup_host((trimmed, port)))
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "DNS lookup timeout"))??;
    let mut v4_ips = Vec::new();
    let mut v6_ips = Vec::new();
    for sa in addrs {
        let ip = sa.ip();
        if ip.is_ipv4() {
            if !v4_ips.contains(&ip) {
                v4_ips.push(ip);
            }
        } else if !v6_ips.contains(&ip) {
            v6_ips.push(ip);
        }
    }
    v4_ips.extend(v6_ips);
    if v4_ips.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AddrNotAvailable,
            "no IPs resolved",
        ));
    }
    Ok(v4_ips)
}

pub(super) enum ConnectError {
    Security(SecurityError),
    Io(std::io::Error),
}

pub(super) fn validate_resolved_ips(
    ips: &[IpAddr],
    port: u16,
    local_proxy_ports: &[u16],
    block_private_ips: bool,
) -> Result<(), SecurityError> {
    for &ip in ips {
        check_resolved_socket_addr_ports(SocketAddr::new(ip, port), local_proxy_ports)?;
        if block_private_ips && is_ssrf_blocked_ip(ip) {
            return Err(SecurityError::BlockedTarget(format!(
                "private/local resolved IP {} blocked by strict no-LAN policy",
                ip
            )));
        }
    }
    Ok(())
}

pub(super) async fn connect_direct(
    host: &str,
    port: u16,
    local_proxy_ports: &[u16],
    block_private_ips: bool,
) -> Result<TcpStream, ConnectError> {
    validate_non_tor_target(host).map_err(ConnectError::Security)?;
    let ips = resolve_host_ipv4_first(host, port)
        .await
        .map_err(ConnectError::Io)?;
    connect_via_addrs(&ips, port, local_proxy_ports, block_private_ips).await
}

pub(super) async fn connect_via_addrs(
    ips: &[IpAddr],
    port: u16,
    local_proxy_ports: &[u16],
    block_private_ips: bool,
) -> Result<TcpStream, ConnectError> {
    validate_resolved_ips(ips, port, local_proxy_ports, block_private_ips)
        .map_err(ConnectError::Security)?;
    connect_ips_happy_eyeballs_checked(ips, port, local_proxy_ports).await
}

/// Orders IP addresses for RFC 8305 Happy Eyeballs: interleaves IPv4 and IPv6
/// (starting with IPv4 so IPv4-only Windows networks never stall on IPv6 blackholes).
pub(crate) fn interleave_happy_eyeballs_ips(ips: &[IpAddr]) -> Vec<IpAddr> {
    let mut v4: Vec<IpAddr> = ips.iter().copied().filter(|ip| ip.is_ipv4()).collect();
    let mut v6: Vec<IpAddr> = ips.iter().copied().filter(|ip| ip.is_ipv6()).collect();
    v4.dedup();
    v6.dedup();

    let mut out = Vec::with_capacity((v4.len() + v6.len()).min(MAX_CONNECT_CANDIDATES));
    let mut i = 0usize;
    while out.len() < MAX_CONNECT_CANDIDATES && (i < v4.len() || i < v6.len()) {
        if i < v4.len() && out.len() < MAX_CONNECT_CANDIDATES {
            out.push(v4[i]);
        }
        if i < v6.len() && out.len() < MAX_CONNECT_CANDIDATES {
            out.push(v6[i]);
        }
        i += 1;
    }
    out
}

async fn connect_ips_happy_eyeballs_checked(
    ips: &[IpAddr],
    port: u16,
    local_proxy_ports: &[u16],
) -> Result<TcpStream, ConnectError> {
    let candidates = interleave_happy_eyeballs_ips(ips);
    if candidates.is_empty() {
        return Err(ConnectError::Io(std::io::Error::new(
            std::io::ErrorKind::AddrNotAvailable,
            "no IPs resolved",
        )));
    }

    if candidates.len() == 1 {
        let addr = SocketAddr::new(candidates[0], port);
        check_resolved_socket_addr_ports(addr, local_proxy_ports)
            .map_err(ConnectError::Security)?;
        let stream = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(addr))
            .await
            .map_err(|_| {
                ConnectError::Io(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "upstream connect timeout",
                ))
            })?
            .map_err(ConnectError::Io)?;
        let _ = stream.set_nodelay(true);
        return Ok(stream);
    }

    let mut set: JoinSet<Result<TcpStream, ConnectError>> = JoinSet::new();
    let mut idx = 0usize;
    let mut last_err = ConnectError::Io(std::io::Error::new(
        std::io::ErrorKind::AddrNotAvailable,
        "all upstream attempts failed",
    ));

    loop {
        if idx < candidates.len() {
            let addr = SocketAddr::new(candidates[idx], port);
            check_resolved_socket_addr_ports(addr, local_proxy_ports)
                .map_err(ConnectError::Security)?;
            idx += 1;
            set.spawn(async move {
                let stream = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(addr))
                    .await
                    .map_err(|_| {
                        ConnectError::Io(std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            "upstream connect timeout",
                        ))
                    })?
                    .map_err(ConnectError::Io)?;
                let _ = stream.set_nodelay(true);
                Ok(stream)
            });
        }

        if idx < candidates.len() {
            tokio::select! {
                maybe_res = set.join_next() => {
                    match maybe_res {
                        Some(Ok(Ok(stream))) => {
                            set.abort_all();
                            return Ok(stream);
                        }
                        Some(Ok(Err(e))) => last_err = e,
                        Some(Err(_)) => {}
                        None => break,
                    }
                }
                _ = tokio::time::sleep(HAPPY_EYEBALLS_DELAY) => {}
            }
        } else {
            match set.join_next().await {
                Some(Ok(Ok(stream))) => {
                    set.abort_all();
                    return Ok(stream);
                }
                Some(Ok(Err(e))) => last_err = e,
                Some(Err(_)) => {}
                None => break,
            }
        }
    }

    Err(last_err)
}
