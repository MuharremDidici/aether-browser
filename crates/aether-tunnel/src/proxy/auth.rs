use std::net::IpAddr;
use std::time::{Duration, Instant};

use subtle::ConstantTimeEq;
use tokio::net::TcpStream;

use super::handlers::write_with_handshake_timeout;
use super::ProxySharedState;

const AUTH_FAILURE_WINDOW: Duration = Duration::from_secs(30);
const AUTH_LOCKOUT_DURATION: Duration = Duration::from_secs(10);
const AUTH_MAX_FAILURES_BEFORE_CLOSE: u32 = 5;
const AUTH_MAX_TRACKED_SOURCES: usize = 1024;

#[derive(Debug, Clone, Copy)]
pub struct AuthFailureEntry {
    failures: u32,
    window_started: Instant,
    locked_until: Option<Instant>,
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
        let now = Instant::now();
        let mut guard = self.auth_failures.lock().ok()?;
        let entry = guard.get(&peer_ip).copied()?;
        if let Some(until) = entry.locked_until {
            if until > now {
                return Some(Duration::from_millis(150));
            }
            guard.remove(&peer_ip);
        }
        None
    }

    pub(crate) fn record_auth_failure(&self, peer_ip: IpAddr) -> (bool, Duration) {
        let now = Instant::now();
        let Ok(mut guard) = self.auth_failures.lock() else {
            return (false, Duration::ZERO);
        };
        if guard.len() >= AUTH_MAX_TRACKED_SOURCES && !guard.contains_key(&peer_ip) {
            guard.retain(|_, v| {
                v.locked_until.is_some_and(|u| u > now)
                    || now.saturating_duration_since(v.window_started) < AUTH_FAILURE_WINDOW
            });
            if guard.len() >= AUTH_MAX_TRACKED_SOURCES {
                guard.clear();
            }
        }
        let entry = guard.entry(peer_ip).or_insert(AuthFailureEntry {
            failures: 0,
            window_started: now,
            locked_until: None,
        });
        if now.saturating_duration_since(entry.window_started) >= AUTH_FAILURE_WINDOW {
            entry.failures = 0;
            entry.window_started = now;
            entry.locked_until = None;
        }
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

    pub(crate) fn clear_auth_failures(&self, peer_ip: IpAddr) {
        if let Ok(mut guard) = self.auth_failures.lock() {
            guard.remove(&peer_ip);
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
    let ok = if expected.contains(&b':') {
        constant_time_eq(&decoded, expected)
    } else {
        let exact_match = constant_time_eq(&decoded, expected);
        let pass_match = match decoded.iter().position(|&b| b == b':') {
            Some(pos) => constant_time_eq(&decoded[pos + 1..], expected),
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
