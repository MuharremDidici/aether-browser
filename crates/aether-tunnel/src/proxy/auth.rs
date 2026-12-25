use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use subtle::ConstantTimeEq;
use tokio::net::TcpStream;

use super::handlers::write_with_handshake_timeout;
use super::ProxySharedState;

const AUTH_FAILURE_WINDOW: Duration = Duration::from_secs(30);
const AUTH_FAILURE_QUIET_DECAY: Duration = Duration::from_secs(5);
const AUTH_LOCKOUT_DURATION: Duration = Duration::from_secs(10);
const AUTH_MAX_FAILURES_BEFORE_CLOSE: u32 = 5;
const AUTH_MAX_TRACKED_SOURCES: usize = 1024;

/// Maximum concurrent unauthenticated `ProxyAuthCheck::Missing` 407 challenge writers
/// so a local flood cannot exhaust `MAX_CONCURRENT_CONNECTIONS` (512) while still handling
/// legitimate WebView2 cold-start bursts cleanly.
pub(super) const MAX_CONCURRENT_MISSING_AUTH: usize = 64;

/// Maximum concurrent sleeping `ProxyAuthCheck::Invalid` backoff tasks after releasing
/// their main connection semaphore permit.
pub(super) const MAX_CONCURRENT_INVALID_BACKOFF: usize = 64;

const MISSING_AUTH_WINDOW: Duration = Duration::from_secs(2);
const MISSING_AUTH_MAX_PER_WINDOW: u32 = 256;
const MISSING_AUTH_MAX_TRACKED_SOURCES: usize = 1024;

#[derive(Debug, Clone, Copy)]
pub struct AuthFailureEntry {
    failures: u32,
    window_started: Instant,
    last_failure: Instant,
    locked_until: Option<Instant>,
}

#[derive(Debug, Clone, Copy)]
struct MissingAuthWindowEntry {
    count: u32,
    window_started: Instant,
}

/// Soft per-peer rate budget for `ProxyAuthCheck::Missing` (407 challenge) requests.
/// Sheds unauthenticated local floods without EVER incrementing `auth_failures` or
/// triggering brute-force lockout for legitimate WebView2 cold-start handshakes.
pub(super) struct MissingAuthRateBudget {
    entries: Mutex<HashMap<IpAddr, MissingAuthWindowEntry>>,
    max_per_window: u32,
    window: Duration,
}

impl MissingAuthRateBudget {
    pub(super) fn new() -> Self {
        Self::with_limits(MISSING_AUTH_MAX_PER_WINDOW, MISSING_AUTH_WINDOW)
    }

    pub(super) fn with_limits(max_per_window: u32, window: Duration) -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            max_per_window,
            window,
        }
    }

    pub(super) fn allow_at(&self, peer_ip: IpAddr, now: Instant) -> bool {
        let Ok(mut guard) = self.entries.lock() else {
            return true;
        };
        if guard.len() >= MISSING_AUTH_MAX_TRACKED_SOURCES && !guard.contains_key(&peer_ip) {
            guard.retain(|_, v| now.saturating_duration_since(v.window_started) < self.window);
            if guard.len() >= MISSING_AUTH_MAX_TRACKED_SOURCES {
                guard.clear();
            }
        }
        let entry = guard.entry(peer_ip).or_insert(MissingAuthWindowEntry {
            count: 0,
            window_started: now,
        });
        if now.saturating_duration_since(entry.window_started) >= self.window {
            entry.count = 0;
            entry.window_started = now;
        }
        if entry.count >= self.max_per_window {
            return false;
        }
        entry.count = entry.count.saturating_add(1);
        true
    }

    pub(super) fn allow(&self, peer_ip: IpAddr) -> bool {
        self.allow_at(peer_ip, Instant::now())
    }
}

impl ProxySharedState {
    pub fn current_proxy_auth_token(&self) -> Option<String> {
        self.proxy_auth_token
            .read()
            .ok()
            .and_then(|g| g.clone())
            .filter(|t| !t.is_empty())
    }

    pub fn set_proxy_auth_token(&self, token: Option<String>) {
        if let Ok(mut guard) = self.proxy_auth_token.write() {
            *guard = token.filter(|t| !t.is_empty());
        }
        if let Ok(mut failures) = self.auth_failures.lock() {
            failures.clear();
        }
    }

    pub(crate) fn check_auth_rate_limit(&self, peer_ip: IpAddr) -> Option<Duration> {
        self.check_auth_rate_limit_at(peer_ip, Instant::now())
    }

    pub(crate) fn check_auth_rate_limit_at(
        &self,
        peer_ip: IpAddr,
        now: Instant,
    ) -> Option<Duration> {
        let mut guard = self.auth_failures.lock().ok()?;
        let entry = guard.get_mut(&peer_ip)?;
        if let Some(until) = entry.locked_until {
            if until > now {
                return Some(Duration::from_millis(150));
            }
            if now.saturating_duration_since(entry.window_started) >= AUTH_FAILURE_WINDOW {
                guard.remove(&peer_ip);
            } else {
                // Keep failure count at the threshold across the active 30s window so another
                // invalid credential immediately re-engages lockout instead of granting free tries.
                entry.locked_until = None;
                entry.failures = entry.failures.min(AUTH_MAX_FAILURES_BEFORE_CLOSE);
            }
        }
        None
    }

    pub(crate) fn record_auth_failure(&self, peer_ip: IpAddr) -> (bool, Duration) {
        self.record_auth_failure_at(peer_ip, Instant::now())
    }

    pub(crate) fn record_auth_failure_at(&self, peer_ip: IpAddr, now: Instant) -> (bool, Duration) {
        let Ok(mut guard) = self.auth_failures.lock() else {
            return (false, Duration::ZERO);
        };
        if guard.len() >= AUTH_MAX_TRACKED_SOURCES && !guard.contains_key(&peer_ip) {
            guard.retain(|_, v| {
                v.locked_until.is_some_and(|u| u > now)
                    || now.saturating_duration_since(v.window_started) < AUTH_FAILURE_WINDOW
            });
            if guard.len() >= AUTH_MAX_TRACKED_SOURCES {
                // Acceptable only because the switchboard proxy binds strictly to loopback
                // (127.0.0.1). If ever exposed beyond loopback, replace with LRU/oldest
                // non-locked eviction instead of clearing all tracked sources.
                guard.clear();
            }
        }
        let entry = guard.entry(peer_ip).or_insert(AuthFailureEntry {
            failures: 0,
            window_started: now,
            last_failure: now,
            locked_until: None,
        });
        if now.saturating_duration_since(entry.window_started) >= AUTH_FAILURE_WINDOW {
            entry.failures = 0;
            entry.window_started = now;
            entry.locked_until = None;
        }
        entry.last_failure = now;
        entry.failures = entry.failures.saturating_add(1);
        if entry.failures > AUTH_MAX_FAILURES_BEFORE_CLOSE {
            entry.locked_until = Some(now + AUTH_LOCKOUT_DURATION);
            (true, Duration::from_millis(150))
        } else {
            let backoff = if entry.failures <= 2 {
                Duration::ZERO
            } else {
                Duration::from_millis(50 * u64::from(entry.failures - 2))
                    .min(Duration::from_millis(250))
            };
            (false, backoff)
        }
    }

    /// Records a valid authentication without letting a single valid loopback request
    /// trivially wipe an ongoing brute-force failure window back to zero.
    ///
    /// Clears any active `locked_until` deadline (so legitimate rescue traffic is never
    /// wedged) while preserving `failures` up to `AUTH_MAX_FAILURES_BEFORE_CLOSE` during
    /// active brute-force attempts; failures decay only after `AUTH_FAILURE_QUIET_DECAY`
    /// without new failures or once `AUTH_FAILURE_WINDOW` expires.
    pub(crate) fn record_auth_success(&self, peer_ip: IpAddr) {
        self.record_auth_success_at(peer_ip, Instant::now());
    }

    pub(crate) fn record_auth_success_at(&self, peer_ip: IpAddr, now: Instant) {
        let Ok(mut guard) = self.auth_failures.lock() else {
            return;
        };
        let Some(entry) = guard.get_mut(&peer_ip) else {
            return;
        };
        if now.saturating_duration_since(entry.window_started) >= AUTH_FAILURE_WINDOW {
            guard.remove(&peer_ip);
            return;
        }
        entry.locked_until = None;
        entry.failures = entry.failures.min(AUTH_MAX_FAILURES_BEFORE_CLOSE);
        if now.saturating_duration_since(entry.last_failure) >= AUTH_FAILURE_QUIET_DECAY {
            entry.failures = entry.failures.saturating_sub(1);
            entry.last_failure = now;
            if entry.failures == 0 {
                guard.remove(&peer_ip);
            }
        }
    }

    pub fn set_proxy_auth_credentials(&self, token: Option<String>, realm: Option<String>) {
        self.set_proxy_auth_token(token);
        let sanitized_realm = realm
            .map(|r| {
                r.chars()
                    .filter(|&c| !c.is_control() && c != '"' && c != '\\')
                    .collect::<String>()
            })
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty());
        if let Ok(mut guard) = self.proxy_auth_realm.write() {
            *guard = sanitized_realm;
        }
    }

    pub fn current_proxy_auth_realm(&self) -> Option<String> {
        self.proxy_auth_realm
            .read()
            .ok()
            .and_then(|g| g.clone())
            .filter(|r| !r.is_empty())
    }
}

pub(super) async fn write_proxy_auth_required(
    stream: &mut TcpStream,
    realm: Option<&str>,
) -> std::io::Result<()> {
    let effective_realm = realm
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .unwrap_or("Aether Proxy");
    let body = "Proxy authentication required";
    let resp = format!(
        "HTTP/1.1 407 Proxy Authentication Required\r\n\
         Proxy-Authenticate: Basic realm=\"{effective_realm}\"\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    write_with_handshake_timeout(stream, resp.as_bytes(), true).await
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    bool::from(a.ct_eq(b))
}

fn decode_base64(input: &str) -> Option<zeroize::Zeroizing<Vec<u8>>> {
    use base64::Engine as _;
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .ok()
        .map(zeroize::Zeroizing::new)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProxyAuthCheck {
    Valid,
    Missing,
    Invalid,
}

fn is_valid_workspace_auth_user(user_bytes: &[u8]) -> bool {
    std::str::from_utf8(user_bytes)
        .ok()
        .and_then(crate::lanes::parse_workspace_isolation_key)
        .is_some()
}

pub(crate) fn check_proxy_auth_header(
    header_lines: &[&str],
    expected_token: &str,
) -> ProxyAuthCheck {
    let mut auth_value: Option<&str> = None;
    for line in header_lines {
        if let Some((name, val)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("proxy-authorization") {
                if auth_value.is_some() {
                    return ProxyAuthCheck::Invalid;
                }
                auth_value = Some(val.trim());
            }
        }
    }
    let Some(raw) = auth_value else {
        return ProxyAuthCheck::Missing;
    };
    let Some((scheme, b64)) = raw.split_once(char::is_whitespace) else {
        return ProxyAuthCheck::Invalid;
    };
    if !scheme.eq_ignore_ascii_case("basic") {
        return ProxyAuthCheck::Invalid;
    }
    let Some(decoded) = decode_base64(b64) else {
        return ProxyAuthCheck::Invalid;
    };
    let expected = expected_token.as_bytes();
    let ok = if let Some((exp_user, exp_pass)) = expected_token.split_once(':') {
        if exp_pass.is_empty() {
            constant_time_eq(&decoded, expected)
        } else if let Some(pos) = decoded.iter().position(|&b| b == b':') {
            let user_bytes = &decoded[..pos];
            let pass_bytes = &decoded[pos + 1..];
            // Always compare the password in constant time before combining with username checks.
            let pass_ok = constant_time_eq(pass_bytes, exp_pass.as_bytes());
            let exact_user = constant_time_eq(user_bytes, exp_user.as_bytes());
            let ws_user = is_valid_workspace_auth_user(user_bytes);
            pass_ok & (exact_user | ws_user)
        } else {
            false
        }
    } else {
        let exact_match = constant_time_eq(&decoded, expected);
        let pass_match = match decoded.iter().position(|&b| b == b':') {
            Some(pos) => {
                let user_bytes = &decoded[..pos];
                let pass_bytes = &decoded[pos + 1..];
                let pass_ok = constant_time_eq(pass_bytes, expected);
                let user_ok = user_bytes.is_empty()
                    | constant_time_eq(user_bytes, b"aether")
                    | is_valid_workspace_auth_user(user_bytes);
                pass_ok & user_ok
            }
            None => false,
        };
        exact_match | pass_match
    };
    if ok {
        ProxyAuthCheck::Valid
    } else {
        ProxyAuthCheck::Invalid
    }
}

#[cfg(test)]
pub(crate) fn verify_proxy_auth_header(header_lines: &[&str], expected_token: &str) -> bool {
    check_proxy_auth_header(header_lines, expected_token) == ProxyAuthCheck::Valid
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use base64::Engine as _;
    use std::net::Ipv4Addr;

    fn basic_hdr(creds: &str) -> String {
        format!(
            "Proxy-Authorization: Basic {}",
            base64::engine::general_purpose::STANDARD.encode(creds)
        )
    }

    #[test]
    fn check_proxy_auth_accepts_aether_and_valid_ws_usernames_with_same_password() {
        let expected = "aether:s3cr3t-pw";
        for good in [
            "aether:s3cr3t-pw",
            "ws-work:s3cr3t-pw",
            "ws-ws-research:s3cr3t-pw",
            "WS-Alpha_1:s3cr3t-pw",
        ] {
            let hdr = basic_hdr(good);
            assert_eq!(
                check_proxy_auth_header(&[hdr.as_str()], expected),
                ProxyAuthCheck::Valid,
                "expected valid for {good}"
            );
        }
        for bad in [
            "aether:wrong",
            "ws-work:wrong",
            "other:s3cr3t-pw",
            "ws-:s3cr3t-pw",
            "ws-bad user:s3cr3t-pw",
            "s3cr3t-pw",
        ] {
            let hdr = basic_hdr(bad);
            assert_eq!(
                check_proxy_auth_header(&[hdr.as_str()], expected),
                ProxyAuthCheck::Invalid,
                "expected invalid for {bad}"
            );
        }
    }

    #[test]
    fn missing_auth_rate_budget_sheds_flood_without_locking_out() {
        let budget = MissingAuthRateBudget::with_limits(4, Duration::from_secs(2));
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let t0 = Instant::now();
        for _ in 0..4 {
            assert!(budget.allow_at(ip, t0));
        }
        assert!(!budget.allow_at(ip, t0 + Duration::from_millis(500)));
        assert!(budget.allow_at(ip, t0 + Duration::from_secs(2)));
    }

    #[test]
    fn valid_auth_does_not_wipe_active_brute_force_window_and_decays_after_quiet() {
        use crate::doh::DohResolver;
        use crate::lanes::WorkspaceLaneRouter;
        use crate::tor::TorEngine;
        use crate::{TunnelMode, TunnelRuntimeConfig};
        use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64};
        use std::sync::{Arc, RwLock};
        use tokio::sync::watch;

        let (tx, _) = watch::channel(0u64);
        let state = ProxySharedState {
            mode: RwLock::new(TunnelMode::Off),
            config: RwLock::new(TunnelRuntimeConfig::default()),
            doh: Arc::new(DohResolver::new("cloudflare", "")),
            tor: Arc::new(TorEngine::new(
                std::env::temp_dir().join("aether-auth-decay-unit"),
            )),
            lane_router: Arc::new(WorkspaceLaneRouter::new()),
            active_connections: AtomicU32::new(0),
            bytes_proxied: AtomicU64::new(0),
            blocked_leaks: AtomicU64::new(0),
            shutting_down: AtomicBool::new(false),
            mode_epoch: AtomicU64::new(0),
            mode_epoch_tx: tx,
            local_proxy_port: AtomicU16::new(0),
            bound_proxy_ports: RwLock::new(Vec::new()),
            proxy_auth_token: RwLock::new(Some("aether:pw".into())),
            proxy_auth_realm: RwLock::new(Some("realm".into())),
            proxy_config_error: RwLock::new(None),
            auth_failures: Mutex::new(HashMap::new()),
        };

        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let t0 = Instant::now();
        // 5 invalid attempts bring us right to the lockout threshold.
        for i in 0..5 {
            let (should_close, _) =
                state.record_auth_failure_at(ip, t0 + Duration::from_millis(i * 10));
            assert!(!should_close);
        }
        // A valid loopback request 50ms later MUST NOT wipe the 5 accumulated failures.
        state.record_auth_success_at(ip, t0 + Duration::from_millis(100));
        // The very next invalid attempt immediately triggers close + lockout!
        let (should_close, backoff) =
            state.record_auth_failure_at(ip, t0 + Duration::from_millis(120));
        assert!(should_close);
        assert!(!backoff.is_zero());
        assert!(state
            .check_auth_rate_limit_at(ip, t0 + Duration::from_millis(130))
            .is_some());

        // Valid rescue clears locked_until so rescue succeeds, while keeping threshold failures.
        state.record_auth_success_at(ip, t0 + Duration::from_millis(140));
        assert!(state
            .check_auth_rate_limit_at(ip, t0 + Duration::from_millis(150))
            .is_none());
        let (re_locked, _) = state.record_auth_failure_at(ip, t0 + Duration::from_millis(160));
        assert!(re_locked);

        // After quiet period (>= AUTH_FAILURE_QUIET_DECAY), valid auth decays failures by 1.
        state.record_auth_success_at(ip, t0 + Duration::from_secs(6));
        let (not_locked_yet, _) = state.record_auth_failure_at(ip, t0 + Duration::from_secs(7));
        assert!(!not_locked_yet);

        // After full AUTH_FAILURE_WINDOW expires, valid auth removes the entry cleanly.
        state.record_auth_success_at(ip, t0 + AUTH_FAILURE_WINDOW + Duration::from_secs(1));
        assert!(state.auth_failures.lock().unwrap().get(&ip).is_none());
    }
}
