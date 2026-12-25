//! Per-IP rate limiting, per-IP connection slot guards, and opt-in trusted-proxy IP extraction.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;

use http::HeaderMap;

pub(crate) const MAX_RATE_ENTRIES: usize = 4096;

/// Extracts the effective client IP for rate limiting.
///
/// By default (`trusted_proxies` empty) or when the TCP peer is not in `trusted_proxies`,
/// strictly returns `peer_ip` and ignores all proxy headers (`X-Forwarded-For`,
/// `CF-Connecting-IP`, `X-Real-IP`). When `peer_ip` is explicitly trusted, prefers
/// `CF-Connecting-IP`, then walks `X-Forwarded-For` right-to-left skipping trusted proxies,
/// then `X-Real-IP`, falling back to `peer_ip`.
pub(crate) fn extract_client_ip(
    peer_ip: IpAddr,
    headers: &HeaderMap,
    trusted_proxies: &[IpAddr],
) -> IpAddr {
    let is_trusted = |ip: IpAddr| {
        let canon = ip.to_canonical();
        trusted_proxies.iter().any(|p| p.to_canonical() == canon)
    };
    if trusted_proxies.is_empty() || !is_trusted(peer_ip) {
        return peer_ip;
    }

    if let Some(cf_ip) = headers
        .get("cf-connecting-ip")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<IpAddr>().ok())
    {
        return cf_ip.to_canonical();
    }

    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        for raw in xff.rsplit(',') {
            if let Ok(ip) = raw.trim().parse::<IpAddr>() {
                if !is_trusted(ip) {
                    return ip.to_canonical();
                }
            }
        }
    }

    if let Some(real_ip) = headers
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<IpAddr>().ok())
    {
        return real_ip.to_canonical();
    }

    peer_ip
}

pub(crate) fn check_ip_rate_limit_table(
    buckets: &std::sync::Mutex<HashMap<IpAddr, (u64, usize)>>,
    client_ip: IpAddr,
    now_ms: u64,
    window_secs: u64,
    limit: usize,
) -> Result<(), u64> {
    let window_secs = window_secs.max(1);
    let window_ms = window_secs.saturating_mul(1000);
    let limit = limit.max(1);
    let mut map = buckets.lock().unwrap_or_else(|e| e.into_inner());
    if !map.contains_key(&client_ip) && map.len() >= MAX_RATE_ENTRIES {
        map.retain(|_, (ws, _)| now_ms >= *ws && now_ms.saturating_sub(*ws) < window_ms);
        if map.len() >= MAX_RATE_ENTRIES {
            // Fail-closed for new IPs when table is saturated so spoofed churn cannot reset active limits.
            return Err(window_secs);
        }
    }
    let entry = map.entry(client_ip).or_insert((now_ms, 0));
    if now_ms < entry.0 || now_ms.saturating_sub(entry.0) >= window_ms {
        *entry = (now_ms, 1);
        return Ok(());
    }
    if entry.1 >= limit {
        let rem_ms = window_ms
            .saturating_sub(now_ms.saturating_sub(entry.0))
            .max(1000);
        return Err(rem_ms.div_ceil(1000));
    }
    entry.1 += 1;
    Ok(())
}

pub(crate) struct IpConnGuard {
    map: Arc<std::sync::Mutex<HashMap<IpAddr, usize>>>,
    ip: IpAddr,
}

impl Drop for IpConnGuard {
    fn drop(&mut self) {
        let mut guard = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cnt) = guard.get_mut(&self.ip) {
            *cnt = cnt.saturating_sub(1);
            if *cnt == 0 {
                guard.remove(&self.ip);
            }
        }
    }
}

pub(crate) fn try_acquire_ip_conn(
    map: &Arc<std::sync::Mutex<HashMap<IpAddr, usize>>>,
    ip: IpAddr,
    max_per_ip: usize,
) -> Option<IpConnGuard> {
    let cap = max_per_ip.max(1);
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    let cur = guard.get(&ip).copied().unwrap_or(0);
    if cur >= cap {
        return None;
    }
    guard.insert(ip, cur + 1);
    Some(IpConnGuard {
        map: Arc::clone(map),
        ip,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::HeaderValue;
    use std::net::Ipv4Addr;

    #[test]
    fn extract_client_ip_defaults_strictly_to_peer_ip_and_respects_trusted_proxy_list() {
        let peer = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 10));
        let proxy = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1));
        let mut headers = HeaderMap::new();
        headers.insert("cf-connecting-ip", HeaderValue::from_static("203.0.113.5"));
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("192.0.2.99, 203.0.113.7, 127.0.0.1"),
        );

        // No trusted proxies -> strictly peer_ip.
        assert_eq!(extract_client_ip(peer, &headers, &[]), peer);
        assert_eq!(extract_client_ip(proxy, &headers, &[]), proxy);

        // Untrusted peer cannot spoof headers even when trusted list is non-empty.
        assert_eq!(extract_client_ip(peer, &headers, &[proxy]), peer);

        // Trusted proxy uses CF-Connecting-IP when present.
        assert_eq!(
            extract_client_ip(proxy, &headers, &[proxy]),
            IpAddr::V4(Ipv4Addr::new(203, 0, 113, 5))
        );

        // Without CF-Connecting-IP, walks X-Forwarded-For right-to-left skipping trusted proxies.
        headers.remove("cf-connecting-ip");
        assert_eq!(
            extract_client_ip(proxy, &headers, &[proxy]),
            IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7))
        );
    }
}
