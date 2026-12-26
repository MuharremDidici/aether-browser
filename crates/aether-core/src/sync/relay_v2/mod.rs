//! Tier-1 Sync v2 Relay HTTP client matching `crates/aether-sync-server` and `workers/sync-relay`.
//!
//! Endpoints:
//! - `GET  /health`
//! - `POST /v2/pair/create`
//! - `POST /v2/pair/{room_id}/msg`
//! - `GET  /v2/pair/{room_id}/msg?since_seq=N`
//! - `POST /v2/ns/{ns}/deltas`
//! - `GET  /v2/ns/{ns}/deltas?since_seq=N&limit=M`
//! - `PUT  /v2/ns/{ns}/checkpoint` (`If-Match` CAS + delta pruning)
//! - `GET  /v2/ns/{ns}/checkpoint`
//! - `POST /v2/ns/{ns}/send-tab`
//! - `GET  /v2/ns/{ns}/send-tab?since_seq=N&target_device_id=...&consume=...`
//!
//! Pairing key transfer uses zero-knowledge client-side X25519 + `scrypt` + `AES-256-GCM`
//! bound to `room_id`. The relay never sees the sync root key or namespace ID.

mod client;
mod pairing;

use std::net::{IpAddr, SocketAddr, ToSocketAddrs};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use crate::net::is_ssrf_blocked_ip;

use super::byos::{validate_sync_endpoint_syntax, validate_sync_endpoint_url};
use super::crypto::{
    derive_sync_subkeys, hkdf_sha256_expand, hkdf_sha256_extract, validate_sync_kdf_meta,
};
use super::types::{SyncKdfMeta, ValidatedSyncEndpoint};
use super::SYNC_KEY_LEN;
use crate::crypto_util::hex_encode;

pub use client::{
    open_send_tab_payload, seal_send_tab_payload, PairCreateResponse, PairDeleteResponse,
    PairGetMsgResponse, PairPostMsgResponse, PollSentTabsResponse, PullDeltasResponse,
    PushDeltaResponse, PutCheckpointOutcome, PutCheckpointResponse, RelayCheckpoint,
    RelayDeltaRecord, RelayHealthResponse, RelayPairingMessage, RelaySendTabItem,
    RelaySendTabUpload, SendTabUploadResponse, SyncRelayV2Client,
};
pub use pairing::{
    build_joiner_hello, complete_initiator_bundle, derive_pairing_auth_key,
    generate_pairing_secret, open_initiator_bundle, validate_pairing_secret, verify_joiner_hello,
    InitiatorBundleMessage, JoinerHelloMessage, X25519KeypairBytes,
};
#[cfg(test)]
pub use pairing::{open_pairing_bundle, seal_pairing_bundle};

pub const PAIRING_SECRET_CHARS: usize = 16;

pub(super) const RELAY_TIMEOUT_SECS: u64 = 15;
pub(super) const MAX_RELAY_JSON_BYTES: usize = 8 * 1024 * 1024;
pub(super) const MAX_RELAY_PAIR_MSG_BYTES: usize = 64 * 1024;
pub(super) const MAX_RELAY_SEND_TAB_BYTES: usize = 128 * 1024;
pub(super) const PAIRING_BUNDLE_VERSION: u32 = 1;

fn is_loopback_hostname(host: &str) -> bool {
    let clean = host
        .trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if clean == "localhost" {
        return true;
    }
    clean.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn is_windows_reserved_name(seg: &str) -> bool {
    let base = seg.split('.').next().unwrap_or(seg);
    let upper = base.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CLOCK$"
            | "CONIN$"
            | "CONOUT$"
            | "COM0"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT0"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub(super) fn validate_relay_segment(seg: &str, label: &str) -> Result<String, String> {
    let trimmed = seg.trim();
    if trimmed.len() < 4
        || trimmed.len() > 128
        || is_windows_reserved_name(trimmed)
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!(
            "Invalid relay {label}: expected 4..=128 [A-Za-z0-9_-] non-reserved chars"
        ));
    }
    Ok(trimmed.to_string())
}

/// Validates relay server URL syntax without DNS resolution.
///
/// HTTPS is strictly required for all remote hosts. When `allow_loopback_http` is `true`,
/// plaintext `http://` is permitted exclusively for loopback (`127.0.0.1`, `::1`, `localhost`)
/// self-hosted `aether-sync-server` instances and tests.
pub fn validate_relay_url_syntax(
    raw_url: &str,
    allow_loopback_http: bool,
) -> Result<(url::Url, String, u16), String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err("Relay URL cannot be empty".to_string());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Relay URL contains invalid control or whitespace characters".to_string());
    }
    let parsed = url::Url::parse(trimmed).map_err(|e| format!("Invalid relay URL: {e}"))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Relay URL must not include embedded credentials".to_string());
    }
    let host = parsed
        .host_str()
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .ok_or_else(|| "Relay URL must include a hostname".to_string())?;

    let is_loopback = is_loopback_hostname(host);
    let scheme = parsed.scheme().to_ascii_lowercase();
    if allow_loopback_http && is_loopback && (scheme == "http" || scheme == "https") {
        let default_port = if scheme == "https" { 443 } else { 80 };
        let port = parsed.port_or_known_default().unwrap_or(default_port);
        let mut normalized = format!("{scheme}://{host}");
        if port != default_port {
            normalized.push_str(&format!(":{port}"));
        }
        let path = parsed.path().trim_end_matches('/');
        if !path.is_empty() && path != "/" {
            normalized.push_str(path);
        }
        return Ok((parsed, normalized, port));
    }

    validate_sync_endpoint_syntax(trimmed)
}

/// Validates relay URL syntax, resolves DNS immediately, applies SSRF checks, and pins `SocketAddr`s.
pub fn validate_relay_url(
    raw_url: &str,
    allow_loopback_http: bool,
) -> Result<ValidatedSyncEndpoint, String> {
    let (parsed, base_url, port) = validate_relay_url_syntax(raw_url, allow_loopback_http)?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "Relay URL missing host".to_string())?
        .trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_string();

    if allow_loopback_http && is_loopback_hostname(&host) {
        let resolved: Vec<SocketAddr> = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|e| format!("Failed to resolve loopback relay host: {e}"))?
            .collect();
        if resolved.is_empty() {
            return Err("Loopback relay DNS resolved to zero addresses".to_string());
        }
        for sock in &resolved {
            if !sock.ip().is_loopback() {
                return Err(format!(
                    "Loopback relay host resolved to non-loopback IP {} (SSRF guard)",
                    sock.ip()
                ));
            }
        }
        let mut v4: Vec<SocketAddr> = resolved.iter().copied().filter(|s| s.is_ipv4()).collect();
        let v6: Vec<SocketAddr> = resolved.iter().copied().filter(|s| s.is_ipv6()).collect();
        v4.extend(v6);
        return Ok(ValidatedSyncEndpoint {
            base_url,
            host,
            port,
            pinned_addrs: v4,
        });
    }

    let validated = validate_sync_endpoint_url(raw_url)?;
    for sock in &validated.pinned_addrs {
        if is_ssrf_blocked_ip(sock.ip()) {
            return Err(format!(
                "Relay endpoint resolved to blocked IP {} (SSRF guard)",
                sock.ip()
            ));
        }
    }
    Ok(validated)
}

pub(super) struct PinnedRelayResolver {
    pub(super) expected_netloc: String,
    pub(super) pinned_addrs: Vec<SocketAddr>,
}

impl ureq::Resolver for PinnedRelayResolver {
    fn resolve(&self, netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
        if !netloc.eq_ignore_ascii_case(&self.expected_netloc) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Unexpected redirect or netloc mismatch in pinned relay resolver",
            ));
        }
        Ok(self.pinned_addrs.clone())
    }
}

/// Derives a deterministic namespace bearer credential for open Sync v2 relays from `(root_key, salt)`.
///
/// The relay only stores `HMAC-SHA256(server_pepper, "aether-sync:v2:bearer:" || ns || ":" || token)`,
/// so neither `root_key`, `enc_key`, nor `mac_key` is ever transmitted to the server.
pub fn derive_relay_bearer_token(
    sync_root_key: &[u8; SYNC_KEY_LEN],
    sync_salt: &[u8],
) -> Result<Zeroizing<String>, String> {
    if sync_salt.len() < 16 {
        return Err("Sync salt too short for relay bearer token derivation".to_string());
    }
    let prk = hkdf_sha256_extract(sync_salt, sync_root_key);
    let mut raw = Zeroizing::new([0u8; 32]);
    hkdf_sha256_expand(&prk, b"aether-sync:v2:relay-bearer-cap", &mut *raw)?;
    Ok(Zeroizing::new(hex_encode(&*raw)))
}

/// Generates a cryptographically random 32-byte `sync_root_key` wrapped in `Zeroizing`.
pub fn random_sync_root_key() -> Zeroizing<[u8; SYNC_KEY_LEN]> {
    let mut key = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    OsRng.fill_bytes(&mut *key);
    key
}

/// Decodes and validates a [`PairingKeyBundle`]'s 32-byte `root_key_b64` against its `kdf` and `namespace_id`.
pub fn decode_pairing_bundle_root_key(
    bundle: &PairingKeyBundle,
) -> Result<Zeroizing<[u8; SYNC_KEY_LEN]>, String> {
    let salt = validate_sync_kdf_meta(&bundle.kdf)?;
    let root_bytes = Zeroizing::new(
        B64.decode(bundle.root_key_b64.trim())
            .map_err(|e| format!("Invalid root key encoding in pairing bundle: {e}"))?,
    );
    if root_bytes.len() != SYNC_KEY_LEN {
        return Err("Pairing bundle root key must be 32 bytes".to_string());
    }
    let mut rk = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    rk.copy_from_slice(&root_bytes);
    let subkeys = derive_sync_subkeys(&rk, &salt)?;
    if subkeys.namespace_id != bundle.namespace_id {
        return Err("Pairing bundle namespaceId mismatch".to_string());
    }
    Ok(rk)
}

/// Plaintext payload transferred inside an E2EE pairing code-room envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingKeyBundle {
    pub version: u32,
    pub namespace_id: String,
    pub kdf: SyncKdfMeta,
    pub root_key_b64: String,
    pub sender_device_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_url: Option<String>,
    pub created_at_ms: u64,
}

impl Drop for PairingKeyBundle {
    fn drop(&mut self) {
        self.root_key_b64.zeroize();
    }
}

#[cfg(test)]
#[path = "../relay_v2_tests.rs"]
mod tests;
