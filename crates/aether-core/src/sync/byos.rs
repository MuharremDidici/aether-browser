//! BYOS HTTPS endpoint validation, SSRF-pinned `ureq` client, and optimistic-lock sync loop.

use std::io::Read;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::time::Duration;

use rand::rngs::OsRng;
use rand::RngCore;

use crate::net::is_ssrf_blocked_ip;

use super::crypto::{
    derive_sync_subkeys, is_kdf_downgrade, open_envelope_with_root_key,
    parse_and_validate_envelope_bytes, seal_snapshot_with_root_key, validate_sync_kdf_meta,
};
use super::merge::{filter_snapshot_by_collections, merge_snapshots, prune_expired_tombstones};
use super::types::{SyncEnvelope, SyncKdfMeta, SyncLocalState, ValidatedSyncEndpoint};
use super::{
    BYOS_412_BACKOFF_MAX_MS, BYOS_412_BACKOFF_MIN_MS, BYOS_HTTP_TIMEOUT_SECS,
    BYOS_PUT_MAX_ATTEMPTS, MAX_SYNC_BUNDLE_BYTES, SYNC_KEY_LEN,
};

/// Validates syntax + scheme + userinfo + local/IP-literal SSRF rules for a BYOS endpoint URL
/// without performing blocking DNS resolution.
pub fn validate_sync_endpoint_syntax(raw_url: &str) -> Result<(url::Url, String, u16), String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err("Sync endpoint URL cannot be empty".to_string());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(
            "Sync endpoint URL contains invalid control or whitespace characters".to_string(),
        );
    }
    let parsed = url::Url::parse(trimmed).map_err(|e| format!("Invalid sync endpoint URL: {e}"))?;
    if !parsed.scheme().eq_ignore_ascii_case("https") {
        return Err("Sync endpoint URL must use https://".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Sync endpoint URL must not include embedded credentials".to_string());
    }
    let host = parsed
        .host_str()
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .ok_or_else(|| "Sync endpoint URL must include a hostname".to_string())?;
    let host_lower = host
        .trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".internal")
    {
        return Err("Sync endpoint hostname is blocked by SSRF guard".to_string());
    }
    if let Ok(ip) = host_lower.parse::<IpAddr>() {
        if is_ssrf_blocked_ip(ip) {
            return Err("Sync endpoint IP address is blocked by SSRF guard".to_string());
        }
    }
    let port = parsed.port_or_known_default().unwrap_or(443);
    let mut normalized = format!("https://{host}");
    if port != 443 {
        normalized.push_str(&format!(":{port}"));
    }
    let path = parsed.path().trim_end_matches('/');
    if !path.is_empty() && path != "/" {
        normalized.push_str(path);
    }
    Ok((parsed, normalized, port))
}

/// Validates a BYOS HTTPS endpoint URL, resolves DNS immediately before dialing, verifies EVERY
/// resolved IP against `aether_core::net::is_ssrf_blocked_ip`, and returns pinned `SocketAddr`s.
pub fn validate_sync_endpoint_url(raw_url: &str) -> Result<ValidatedSyncEndpoint, String> {
    let (parsed, base_url, port) = validate_sync_endpoint_syntax(raw_url)?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "Sync endpoint URL missing host".to_string())?
        .trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_string();

    let resolved: Vec<SocketAddr> = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("Failed to resolve sync endpoint DNS: {e}"))?
        .collect();
    if resolved.is_empty() {
        return Err("Sync endpoint DNS resolved to zero addresses".to_string());
    }
    for sock in &resolved {
        if is_ssrf_blocked_ip(sock.ip()) {
            return Err(format!(
                "Sync endpoint resolved to blocked IP {} (SSRF guard)",
                sock.ip()
            ));
        }
    }
    let mut v4: Vec<SocketAddr> = resolved.iter().copied().filter(|s| s.is_ipv4()).collect();
    let v6: Vec<SocketAddr> = resolved.iter().copied().filter(|s| s.is_ipv6()).collect();
    v4.extend(v6);
    Ok(ValidatedSyncEndpoint {
        base_url,
        host,
        port,
        pinned_addrs: v4,
    })
}

struct PinnedSyncResolver {
    expected_netloc: String,
    pinned_addrs: Vec<SocketAddr>,
}

impl ureq::Resolver for PinnedSyncResolver {
    fn resolve(&self, netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
        if !netloc.eq_ignore_ascii_case(&self.expected_netloc) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Unexpected redirect or netloc mismatch in pinned sync resolver",
            ));
        }
        Ok(self.pinned_addrs.clone())
    }
}

fn build_byos_ureq_agent(
    endpoint: &ValidatedSyncEndpoint,
    proxy_url: Option<&str>,
) -> Result<ureq::Agent, String> {
    let mut builder = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(BYOS_HTTP_TIMEOUT_SECS))
        .timeout_write(Duration::from_secs(8))
        .timeout(Duration::from_secs(BYOS_HTTP_TIMEOUT_SECS));

    if let Some(raw_proxy) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        let proxy = ureq::Proxy::new(raw_proxy).map_err(|e| {
            format!(
                "Invalid local tunnel proxy URL: {}",
                crate::byoc_sync::redact_proxy_error(&e.to_string(), raw_proxy)
            )
        })?;
        builder = builder.proxy(proxy);
    } else {
        let expected_netloc = if endpoint.host.contains(':') {
            format!("[{}]:{}", endpoint.host, endpoint.port)
        } else {
            format!("{}:{}", endpoint.host, endpoint.port)
        };
        builder = builder.resolver(PinnedSyncResolver {
            expected_netloc,
            pinned_addrs: endpoint.pinned_addrs.clone(),
        });
    }
    Ok(builder.build())
}

fn byos_get_envelope(
    agent: &ureq::Agent,
    url: &str,
    bearer_token: Option<&str>,
    no_lan_header: bool,
) -> Result<Option<(SyncEnvelope, Option<String>)>, String> {
    let mut req = agent.get(url);
    if no_lan_header {
        req = req.set("X-Aether-No-Lan", "1");
    }
    if let Some(tok) = bearer_token.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.set("Authorization", &format!("Bearer {tok}"));
    }
    match req.call() {
        Ok(resp) => {
            let status = resp.status();
            if status >= 300 {
                return Err(format!("BYOS endpoint returned unexpected HTTP {status}"));
            }
            let etag = resp.header("ETag").map(str::to_string);
            let mut body = Vec::new();
            resp.into_reader()
                .take((MAX_SYNC_BUNDLE_BYTES + 1) as u64)
                .read_to_end(&mut body)
                .map_err(|e| format!("Failed to read BYOS response body: {e}"))?;
            let env = parse_and_validate_envelope_bytes(&body)?;
            Ok(Some((env, etag)))
        }
        Err(ureq::Error::Status(404, _)) => Ok(None),
        Err(ureq::Error::Status(code, _)) => Err(format!("BYOS GET failed with HTTP {code}")),
        Err(ureq::Error::Transport(t)) => Err(format!("BYOS GET transport error: {t}")),
    }
}

enum ByosPutOutcome {
    Success(Option<String>),
    PreconditionFailed,
}

fn byos_put_envelope(
    agent: &ureq::Agent,
    url: &str,
    env: &SyncEnvelope,
    bearer_token: Option<&str>,
    if_match: Option<&str>,
    no_lan_header: bool,
) -> Result<ByosPutOutcome, String> {
    let payload =
        serde_json::to_vec(env).map_err(|e| format!("Failed to serialize sync envelope: {e}"))?;
    let mut req = agent.put(url).set("Content-Type", "application/json");
    if no_lan_header {
        req = req.set("X-Aether-No-Lan", "1");
    }
    if let Some(tok) = bearer_token.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.set("Authorization", &format!("Bearer {tok}"));
    }
    if let Some(etag) = if_match.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.set("If-Match", etag);
    }
    match req.send_bytes(&payload) {
        Ok(resp) => {
            let status = resp.status();
            if status >= 300 {
                return Err(format!("BYOS PUT returned unexpected HTTP {status}"));
            }
            Ok(ByosPutOutcome::Success(
                resp.header("ETag").map(str::to_string),
            ))
        }
        Err(ureq::Error::Status(412, _)) => Ok(ByosPutOutcome::PreconditionFailed),
        Err(ureq::Error::Status(code, _)) => Err(format!("BYOS PUT failed with HTTP {code}")),
        Err(ureq::Error::Transport(t)) => Err(format!("BYOS PUT transport error: {t}")),
    }
}

/// Validates that a remote envelope revision has not rolled back below `last_remote_revision`.
pub fn validate_remote_revision(
    remote_revision: u64,
    last_remote_revision: u64,
) -> Result<(), String> {
    if remote_revision < last_remote_revision {
        return Err(format!(
            "Sync anti-rollback error: remote revision {remote_revision} is older than last seen remote revision {last_remote_revision}"
        ));
    }
    Ok(())
}

/// Computes bounded jittered backoff within `150ms..=1200ms` for `412 Precondition Failed` retries.
pub(crate) fn compute_byos_412_backoff(attempt: usize, jitter_unit: u64) -> Duration {
    let shift = (attempt as u32).min(3);
    let low =
        (BYOS_412_BACKOFF_MIN_MS.saturating_mul(1u64 << shift)).min(BYOS_412_BACKOFF_MAX_MS / 2);
    let high = low.saturating_mul(2).min(BYOS_412_BACKOFF_MAX_MS);
    let span = high.saturating_sub(low);
    let ms = if span == 0 {
        low
    } else {
        low + (jitter_unit % (span + 1))
    };
    Duration::from_millis(ms.clamp(BYOS_412_BACKOFF_MIN_MS, BYOS_412_BACKOFF_MAX_MS))
}

/// Executes a full zero-knowledge BYOS sync cycle (`GET -> merge -> PUT` with `ETag` / `If-Match`,
/// monotonic revision anti-rollback, and up to 3 attempts with jittered backoff on `412 Precondition Failed`).
pub fn sync_with_byos(
    state: &mut SyncLocalState,
    sync_root_key: &[u8; SYNC_KEY_LEN],
    raw_endpoint_url: &str,
    bearer_token: Option<&str>,
    proxy_url: Option<&str>,
    now_ms: u64,
) -> Result<(), String> {
    let kdf = state
        .kdf
        .clone()
        .ok_or_else(|| "Sync key is not configured".to_string())?;
    let salt = validate_sync_kdf_meta(&kdf)?;
    let subkeys = derive_sync_subkeys(sync_root_key, &salt)?;
    let namespace_id = subkeys.namespace_id.clone();

    let active_proxy = proxy_url.map(str::trim).filter(|s| !s.is_empty());
    // Skip OS clearnet DNS resolution whenever ANY proxy is active so hostnames resolve
    // strictly inside the tunnel, while still rejecting literal private/loopback IPs locally.
    let validated = if active_proxy.is_some() {
        let (_, base_url, port) = validate_sync_endpoint_syntax(raw_endpoint_url)?;
        ValidatedSyncEndpoint {
            base_url,
            host: String::new(),
            port,
            pinned_addrs: Vec::new(),
        }
    } else {
        validate_sync_endpoint_url(raw_endpoint_url)?
    };
    let agent = build_byos_ureq_agent(&validated, active_proxy)?;
    let url = format!("{}/v1/sync/{namespace_id}", validated.base_url);

    sync_with_byos_with_agent_opts(
        state,
        sync_root_key,
        ByosSyncOpts {
            kdf: &kdf,
            agent: &agent,
            url: &url,
            bearer_token,
            no_lan_header: active_proxy.is_some(),
            now_ms,
        },
    )
}

#[cfg(test)]
pub(crate) fn sync_with_byos_with_agent(
    state: &mut SyncLocalState,
    sync_root_key: &[u8; SYNC_KEY_LEN],
    kdf: &SyncKdfMeta,
    agent: &ureq::Agent,
    url: &str,
    bearer_token: Option<&str>,
    now_ms: u64,
) -> Result<(), String> {
    sync_with_byos_with_agent_opts(
        state,
        sync_root_key,
        ByosSyncOpts {
            kdf,
            agent,
            url,
            bearer_token,
            no_lan_header: false,
            now_ms,
        },
    )
}

pub(crate) struct ByosSyncOpts<'a> {
    pub(crate) kdf: &'a SyncKdfMeta,
    pub(crate) agent: &'a ureq::Agent,
    pub(crate) url: &'a str,
    pub(crate) bearer_token: Option<&'a str>,
    pub(crate) no_lan_header: bool,
    pub(crate) now_ms: u64,
}

pub(crate) fn sync_with_byos_with_agent_opts(
    state: &mut SyncLocalState,
    sync_root_key: &[u8; SYNC_KEY_LEN],
    opts: ByosSyncOpts<'_>,
) -> Result<(), String> {
    let ByosSyncOpts {
        kdf,
        agent,
        url,
        bearer_token,
        no_lan_header,
        now_ms,
    } = opts;
    let mut effective_kdf = kdf.clone();
    for attempt in 0..BYOS_PUT_MAX_ATTEMPTS {
        let remote_res = byos_get_envelope(agent, url, bearer_token, no_lan_header)?;
        let (remote_rev, etag) = match remote_res {
            Some((remote_env, remote_etag)) => {
                validate_remote_revision(remote_env.revision, state.last_remote_revision)?;
                let remote_snap = open_envelope_with_root_key(&remote_env, sync_root_key)?;
                // Adopt remote KDF metadata only when it does not weaken scrypt cost parameters.
                if remote_env.kdf != effective_kdf {
                    if is_kdf_downgrade(&effective_kdf, &remote_env.kdf) {
                        return Err(
                            "Rejected downward sync KDF parameter change from remote envelope"
                                .to_string(),
                        );
                    }
                    effective_kdf = remote_env.kdf.clone();
                    state.kdf = Some(effective_kdf.clone());
                }
                state.last_remote_revision = state.last_remote_revision.max(remote_env.revision);
                state.records = merge_snapshots(&state.records, &remote_snap);
                prune_expired_tombstones(&mut state.records, now_ms);
                let effective_etag = remote_etag.or_else(|| state.remote_etag.clone());
                (remote_env.revision, effective_etag)
            }
            None => (0, None),
        };

        let next_rev = state.revision.max(remote_rev) + 1;
        let filtered = filter_snapshot_by_collections(&state.records, &state.collections);
        let env = seal_snapshot_with_root_key(
            &filtered,
            sync_root_key,
            effective_kdf.clone(),
            &state.device_id,
            next_rev,
            now_ms,
        )?;

        match byos_put_envelope(
            agent,
            url,
            &env,
            bearer_token,
            etag.as_deref(),
            no_lan_header,
        )? {
            ByosPutOutcome::Success(new_etag) => {
                state.revision = next_rev;
                state.last_remote_revision = state.last_remote_revision.max(next_rev);
                state.remote_etag = new_etag.or(etag);
                state.last_sync_at = Some(now_ms);
                state.last_error = None;
                return Ok(());
            }
            ByosPutOutcome::PreconditionFailed if attempt + 1 < BYOS_PUT_MAX_ATTEMPTS => {
                let backoff = compute_byos_412_backoff(attempt, OsRng.next_u64());
                std::thread::sleep(backoff);
                continue;
            }
            ByosPutOutcome::PreconditionFailed => {
                return Err(
                    "BYOS sync conflict persisted after 3 optimistic-lock retries".to_string(),
                );
            }
        }
    }
    Err("BYOS sync retries exhausted".to_string())
}
