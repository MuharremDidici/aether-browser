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
//! Pairing key transfer uses zero-knowledge client-side E2EE (`scrypt` + `AES-256-GCM` keyed from
//! the 6-char Crockford Base32 pairing code with `room_id` as domain-separated salt/AAD). The relay
//! never sees the sync root key or namespace ID. Note: this is E2EE code-room key transfer, not a
//! mathematical SPAKE2 PAKE handshake.

use std::io::Read;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use rand::rngs::OsRng;
use rand::RngCore;
use scrypt::{scrypt, Params as ScryptParams};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::net::is_ssrf_blocked_ip;

use super::byos::{validate_sync_endpoint_syntax, validate_sync_endpoint_url};
use super::crypto::{
    derive_sync_subkeys, hkdf_sha256_expand, hkdf_sha256_extract, validate_sync_kdf_meta,
};
use super::delta_v2::{validate_pairing_code, SendTabPayload};
use super::persistence::hex_encode_bytes;
use super::sanitize::is_safe_synced_url;
use super::types::{SyncKdfMeta, ValidatedSyncEndpoint};
use super::{
    MAX_SYNC_BUNDLE_BYTES, SYNC_KEY_LEN, SYNC_NONCE_LEN, SYNC_SCRYPT_LOG_N, SYNC_SCRYPT_P,
    SYNC_SCRYPT_R,
};

const RELAY_TIMEOUT_SECS: u64 = 15;
const MAX_RELAY_JSON_BYTES: usize = 8 * 1024 * 1024;
const MAX_RELAY_PAIR_MSG_BYTES: usize = 64 * 1024;
const MAX_RELAY_SEND_TAB_BYTES: usize = 128 * 1024;
const PAIRING_BUNDLE_VERSION: u32 = 1;
const PAIRING_ENVELOPE_VERSION: u32 = 1;

fn is_loopback_hostname(host: &str) -> bool {
    let clean = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if clean == "localhost" {
        return true;
    }
    clean.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn validate_relay_segment(seg: &str, label: &str) -> Result<String, String> {
    let trimmed = seg.trim();
    if trimmed.len() < 4
        || trimmed.len() > 128
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!(
            "Invalid relay {label}: expected 4..=128 [A-Za-z0-9_-] chars"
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

struct PinnedRelayResolver {
    expected_netloc: String,
    pinned_addrs: Vec<SocketAddr>,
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
    Ok(Zeroizing::new(hex_encode_bytes(&*raw)))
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SealedPairingEnvelope {
    v: u32,
    nonce_b64: String,
    ciphertext_b64: String,
}

fn derive_pairing_room_key(
    normalized_code: &str,
    room_id: &str,
) -> Result<Zeroizing<[u8; SYNC_KEY_LEN]>, String> {
    let salt = Sha256::digest(format!("aether-sync:v2:pair-room-salt:{room_id}").as_bytes());
    let params = ScryptParams::new(
        SYNC_SCRYPT_LOG_N,
        SYNC_SCRYPT_R,
        SYNC_SCRYPT_P,
        SYNC_KEY_LEN,
    )
    .map_err(|e| format!("Invalid pairing scrypt parameters: {e}"))?;
    let mut key = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    scrypt(normalized_code.as_bytes(), &salt, &params, &mut *key)
        .map_err(|e| format!("Pairing key derivation failed: {e}"))?;
    Ok(key)
}

fn pairing_room_aad(room_id: &str, normalized_code: &str) -> Vec<u8> {
    format!("aether-sync:v2:pair-room-aad:{room_id}:{normalized_code}").into_bytes()
}

/// Encrypts a [`PairingKeyBundle`] for opaque transit through `/v2/pair/{room_id}/msg`.
pub fn seal_pairing_bundle(
    bundle: &PairingKeyBundle,
    pairing_code: &str,
    room_id: &str,
) -> Result<String, String> {
    let normalized_code = validate_pairing_code(pairing_code)?;
    let room = validate_relay_segment(room_id, "room_id")?;
    let salt = validate_sync_kdf_meta(&bundle.kdf)?;
    let root_bytes = Zeroizing::new(
        B64.decode(bundle.root_key_b64.trim())
            .map_err(|e| format!("Invalid root_key_b64: {e}"))?,
    );
    if root_bytes.len() != SYNC_KEY_LEN {
        return Err("Pairing bundle root key must be 32 bytes".to_string());
    }
    let mut rk = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    rk.copy_from_slice(&root_bytes);
    let subkeys = derive_sync_subkeys(&rk, &salt)?;
    if subkeys.namespace_id != bundle.namespace_id {
        return Err("Pairing bundle namespaceId does not match derived root key".to_string());
    }

    let mut normalized = bundle.clone();
    normalized.version = PAIRING_BUNDLE_VERSION;
    let plaintext = Zeroizing::new(
        serde_json::to_vec(&normalized)
            .map_err(|e| format!("Failed to serialize pairing bundle: {e}"))?,
    );

    let room_key = derive_pairing_room_key(&normalized_code, &room)?;
    let cipher = Aes256Gcm::new_from_slice(&*room_key)
        .map_err(|e| format!("Failed to initialize pairing AES-256-GCM: {e}"))?;
    let mut nonce_bytes = [0u8; SYNC_NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let aad = pairing_room_aad(&room, &normalized_code);
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: &plaintext,
                aad: &aad,
            },
        )
        .map_err(|e| format!("Pairing bundle encryption failed: {e}"))?;

    let env = SealedPairingEnvelope {
        v: PAIRING_ENVELOPE_VERSION,
        nonce_b64: B64.encode(nonce_bytes),
        ciphertext_b64: B64.encode(ciphertext),
    };
    let env_json = serde_json::to_vec(&env)
        .map_err(|e| format!("Failed to serialize pairing envelope: {e}"))?;
    Ok(B64.encode(env_json))
}

/// Decrypts and validates an opaque pairing mailbox payload into a [`PairingKeyBundle`].
pub fn open_pairing_bundle(
    payload_b64: &str,
    pairing_code: &str,
    room_id: &str,
) -> Result<PairingKeyBundle, String> {
    let normalized_code = validate_pairing_code(pairing_code)?;
    let room = validate_relay_segment(room_id, "room_id")?;
    let env_bytes = B64
        .decode(payload_b64.trim())
        .map_err(|e| format!("Invalid pairing payload base64: {e}"))?;
    if env_bytes.len() > MAX_RELAY_PAIR_MSG_BYTES {
        return Err("Pairing payload exceeds maximum allowed size".to_string());
    }
    let env: SealedPairingEnvelope = serde_json::from_slice(&env_bytes)
        .map_err(|e| format!("Invalid pairing envelope JSON: {e}"))?;
    if env.v != PAIRING_ENVELOPE_VERSION {
        return Err(format!("Unsupported pairing envelope version: {}", env.v));
    }
    let nonce_bytes = B64
        .decode(env.nonce_b64.trim())
        .map_err(|e| format!("Invalid pairing nonce base64: {e}"))?;
    if nonce_bytes.len() != SYNC_NONCE_LEN {
        return Err("Invalid pairing nonce length".to_string());
    }
    let ciphertext = B64
        .decode(env.ciphertext_b64.trim())
        .map_err(|e| format!("Invalid pairing ciphertext base64: {e}"))?;

    let room_key = derive_pairing_room_key(&normalized_code, &room)?;
    let cipher = Aes256Gcm::new_from_slice(&*room_key)
        .map_err(|e| format!("Failed to initialize pairing AES-256-GCM: {e}"))?;
    let aad = pairing_room_aad(&room, &normalized_code);
    let plaintext = Zeroizing::new(
        cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: &ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| {
                "Pairing bundle decryption failed (wrong code or tampered payload)".to_string()
            })?,
    );

    let bundle: PairingKeyBundle = serde_json::from_slice(&plaintext)
        .map_err(|e| format!("Invalid decrypted pairing bundle JSON: {e}"))?;
    if bundle.version != PAIRING_BUNDLE_VERSION {
        return Err(format!(
            "Unsupported pairing bundle version: {}",
            bundle.version
        ));
    }
    let salt = validate_sync_kdf_meta(&bundle.kdf)?;
    let root_bytes = Zeroizing::new(
        B64.decode(bundle.root_key_b64.trim())
            .map_err(|e| format!("Invalid decrypted root_key_b64: {e}"))?,
    );
    if root_bytes.len() != SYNC_KEY_LEN {
        return Err("Decrypted pairing bundle root key must be 32 bytes".to_string());
    }
    let mut rk = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    rk.copy_from_slice(&root_bytes);
    let subkeys = derive_sync_subkeys(&rk, &salt)?;
    if subkeys.namespace_id != bundle.namespace_id {
        return Err("Decrypted pairing bundle namespaceId mismatch".to_string());
    }
    Ok(bundle)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayHealthResponse {
    pub status: String,
    pub service: String,
    pub version: u32,
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairCreateResponse {
    pub room_id: String,
    pub pairing_code: String,
    pub ttl_secs: u64,
    pub expires_at_ms: u64,
    pub max_attempts: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairPostMsgResponse {
    pub room_id: String,
    pub seq: u64,
    pub expires_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayPairingMessage {
    pub seq: u64,
    pub sender_role: String,
    pub payload_b64: String,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairGetMsgResponse {
    pub room_id: String,
    pub expires_at_ms: u64,
    pub messages: Vec<RelayPairingMessage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushDeltaResponse {
    pub namespace_id: String,
    pub seq: u64,
    pub bytes: usize,
    pub sha256: String,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayDeltaRecord {
    pub seq: u64,
    pub bytes: usize,
    pub sha256: String,
    pub created_at_ms: u64,
    pub payload_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullDeltasResponse {
    pub namespace_id: String,
    pub since_seq: u64,
    pub head_seq: u64,
    pub compacted_before_seq: u64,
    pub deltas: Vec<RelayDeltaRecord>,
}

#[derive(Debug, Clone)]
pub struct RelayCheckpoint {
    pub bytes: Vec<u8>,
    pub etag: Option<String>,
    pub checkpoint_seq: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PutCheckpointResponse {
    pub namespace_id: String,
    pub etag: String,
    pub compacted_through_seq: u64,
    pub pruned_deltas: usize,
    pub bytes: usize,
}

#[derive(Debug, Clone)]
pub enum PutCheckpointOutcome {
    Success(PutCheckpointResponse),
    PreconditionFailed { current_etag: Option<String> },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelaySendTabUpload {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_device_id: Option<String>,
    pub encrypted_payload_b64: String,
    pub nonce_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendTabUploadResponse {
    pub namespace_id: String,
    pub id: String,
    pub seq: u64,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelaySendTabItem {
    pub seq: u64,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_device_id: Option<String>,
    pub payload: serde_json::Value,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PollSentTabsResponse {
    pub namespace_id: String,
    pub head_seq: u64,
    pub items: Vec<RelaySendTabItem>,
}

/// Encrypts a [`SendTabPayload`] into an opaque relay upload envelope using `enc_key`.
pub fn seal_send_tab_payload(
    payload: &SendTabPayload,
    enc_key: &[u8; SYNC_KEY_LEN],
) -> Result<RelaySendTabUpload, String> {
    if payload.id.trim().is_empty() || !is_safe_synced_url(&payload.url, true) {
        return Err("Send-Tab URL is empty or unsafe".to_string());
    }
    let plaintext = Zeroizing::new(
        serde_json::to_vec(payload).map_err(|e| format!("Failed to serialize Send-Tab: {e}"))?,
    );
    let cipher = Aes256Gcm::new_from_slice(enc_key)
        .map_err(|e| format!("Failed to initialize Send-Tab AES-256-GCM: {e}"))?;
    let mut nonce_bytes = [0u8; SYNC_NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let aad = format!("aether-sync:v2:send-tab:{}", payload.id);
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: &plaintext,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|e| format!("Send-Tab encryption failed: {e}"))?;

    Ok(RelaySendTabUpload {
        id: payload.id.clone(),
        target_device_id: payload.target_device_id.clone(),
        encrypted_payload_b64: B64.encode(ciphertext),
        nonce_b64: B64.encode(nonce_bytes),
    })
}

/// Decrypts and URL-sanitizes a [`RelaySendTabItem`] received from `/v2/ns/{ns}/send-tab`.
pub fn open_send_tab_payload(
    item: &RelaySendTabItem,
    enc_key: &[u8; SYNC_KEY_LEN],
) -> Result<SendTabPayload, String> {
    let upload: RelaySendTabUpload = serde_json::from_value(item.payload.clone())
        .map_err(|e| format!("Invalid Send-Tab relay envelope: {e}"))?;
    let nonce_bytes = B64
        .decode(upload.nonce_b64.trim())
        .map_err(|e| format!("Invalid Send-Tab nonce base64: {e}"))?;
    if nonce_bytes.len() != SYNC_NONCE_LEN {
        return Err("Invalid Send-Tab nonce length".to_string());
    }
    let ciphertext = B64
        .decode(upload.encrypted_payload_b64.trim())
        .map_err(|e| format!("Invalid Send-Tab ciphertext base64: {e}"))?;

    let cipher = Aes256Gcm::new_from_slice(enc_key)
        .map_err(|e| format!("Failed to initialize Send-Tab AES-256-GCM: {e}"))?;
    let aad = format!("aether-sync:v2:send-tab:{}", upload.id);
    let plaintext = Zeroizing::new(
        cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: &ciphertext,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| "Send-Tab decryption failed".to_string())?,
    );
    let parsed: SendTabPayload = serde_json::from_slice(&plaintext)
        .map_err(|e| format!("Invalid decrypted Send-Tab JSON: {e}"))?;
    if parsed.id != upload.id || !is_safe_synced_url(&parsed.url, true) {
        return Err("Decrypted Send-Tab failed ID or URL safety check".to_string());
    }
    Ok(parsed)
}

fn read_bounded_bytes(
    resp: ureq::Response,
    max_bytes: usize,
    label: &str,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    resp.into_reader()
        .take((max_bytes + 1) as u64)
        .read_to_end(&mut out)
        .map_err(|e| format!("Failed to read relay {label} response: {e}"))?;
    if out.len() > max_bytes {
        return Err(format!("Relay {label} response exceeds size cap"));
    }
    Ok(out)
}

fn extract_error_message(resp: ureq::Response, code: u16, label: &str) -> String {
    let mut buf = Vec::new();
    let _ = resp.into_reader().take(4096).read_to_end(&mut buf);
    if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&buf) {
        if let Some(msg) = val.get("error").and_then(|v| v.as_str()) {
            return format!("Relay {label} failed (HTTP {code}): {msg}");
        }
    }
    format!("Relay {label} failed with HTTP {code}")
}

/// Sync v2 Relay HTTP client speaking the exact protocol of `aether-sync-server` and `workers/sync-relay`.
pub struct SyncRelayV2Client {
    base_url: String,
    agent: ureq::Agent,
    no_lan_header: bool,
}

impl SyncRelayV2Client {
    /// Creates a new SSRF-protected Sync v2 relay client with DNS pinning and `redirects(0)`.
    pub fn new(
        raw_relay_url: &str,
        allow_loopback_http: bool,
        proxy_url: Option<&str>,
    ) -> Result<Self, String> {
        let active_proxy = proxy_url.map(str::trim).filter(|s| !s.is_empty());
        let mut builder = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(Duration::from_secs(8))
            .timeout_read(Duration::from_secs(RELAY_TIMEOUT_SECS))
            .timeout_write(Duration::from_secs(10))
            .timeout(Duration::from_secs(RELAY_TIMEOUT_SECS));

        let base_url = if let Some(raw_proxy) = active_proxy {
            let (_, normalized, _) = validate_relay_url_syntax(raw_relay_url, allow_loopback_http)?;
            let proxy =
                ureq::Proxy::new(raw_proxy).map_err(|e| format!("Invalid relay proxy URL: {e}"))?;
            builder = builder.proxy(proxy);
            normalized
        } else {
            let validated = validate_relay_url(raw_relay_url, allow_loopback_http)?;
            let expected_netloc = if validated.host.contains(':') {
                format!("[{}]:{}", validated.host, validated.port)
            } else {
                format!("{}:{}", validated.host, validated.port)
            };
            builder = builder.resolver(PinnedRelayResolver {
                expected_netloc,
                pinned_addrs: validated.pinned_addrs,
            });
            validated.base_url
        };

        Ok(Self {
            base_url,
            agent: builder.build(),
            no_lan_header: active_proxy.is_some(),
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn apply_common_headers(&self, mut req: ureq::Request) -> ureq::Request {
        if self.no_lan_header {
            req = req.set("X-Aether-No-Lan", "1");
        }
        req
    }

    fn apply_bearer(
        &self,
        req: ureq::Request,
        bearer_token: &str,
    ) -> Result<ureq::Request, String> {
        let tok = bearer_token.trim();
        if tok.is_empty() || tok.len() > 512 {
            return Err("Relay bearer token must be 1..=512 characters".to_string());
        }
        Ok(self
            .apply_common_headers(req)
            .set("Authorization", &format!("Bearer {tok}")))
    }

    pub fn health(&self) -> Result<RelayHealthResponse, String> {
        let url = format!("{}/health", self.base_url);
        let req = self.apply_common_headers(self.agent.get(&url));
        match req.call() {
            Ok(resp) => {
                let bytes = read_bounded_bytes(resp, 16 * 1024, "health")?;
                serde_json::from_slice(&bytes)
                    .map_err(|e| format!("Invalid relay health JSON: {e}"))
            }
            Err(ureq::Error::Status(code, resp)) => {
                Err(extract_error_message(resp, code, "health"))
            }
            Err(ureq::Error::Transport(t)) => Err(format!("Relay health transport error: {t}")),
        }
    }

    pub fn pair_create(&self, ttl_secs: Option<u64>) -> Result<PairCreateResponse, String> {
        let url = format!("{}/v2/pair/create", self.base_url);
        let body = match ttl_secs {
            Some(ttl) => serde_json::to_vec(&serde_json::json!({ "ttlSecs": ttl })),
            None => Ok(b"{}".to_vec()),
        }
        .map_err(|e| format!("Failed to encode pair_create JSON: {e}"))?;
        let req = self
            .apply_common_headers(self.agent.post(&url))
            .set("Content-Type", "application/json");
        match req.send_bytes(&body) {
            Ok(resp) => {
                let bytes = read_bounded_bytes(resp, MAX_RELAY_PAIR_MSG_BYTES, "pair/create")?;
                serde_json::from_slice(&bytes).map_err(|e| format!("Invalid pair/create JSON: {e}"))
            }
            Err(ureq::Error::Status(code, resp)) => {
                Err(extract_error_message(resp, code, "pair/create"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("Relay pair/create transport error: {t}"))
            }
        }
    }

    pub fn pair_post_msg(
        &self,
        room_id: &str,
        pairing_code: &str,
        sender_role: &str,
        payload_b64: &str,
    ) -> Result<PairPostMsgResponse, String> {
        let room = validate_relay_segment(room_id, "room_id")?;
        let code = validate_pairing_code(pairing_code)?;
        if payload_b64.trim().is_empty() {
            return Err("Pairing message payload_b64 cannot be empty".to_string());
        }
        let url = format!("{}/v2/pair/{room}/msg", self.base_url);
        let body = serde_json::to_vec(&serde_json::json!({
            "pairingCode": code,
            "senderRole": sender_role,
            "payloadB64": payload_b64,
        }))
        .map_err(|e| format!("Failed to encode pair/msg JSON: {e}"))?;
        let req = self
            .apply_common_headers(self.agent.post(&url))
            .set("Content-Type", "application/json")
            .set("X-Pairing-Code", &code);
        match req.send_bytes(&body) {
            Ok(resp) => {
                let bytes = read_bounded_bytes(resp, MAX_RELAY_PAIR_MSG_BYTES, "pair/msg POST")?;
                serde_json::from_slice(&bytes)
                    .map_err(|e| format!("Invalid pair/msg POST JSON: {e}"))
            }
            Err(ureq::Error::Status(code_http, resp)) => {
                Err(extract_error_message(resp, code_http, "pair/msg POST"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("Relay pair/msg POST transport error: {t}"))
            }
        }
    }

    pub fn pair_get_msg(
        &self,
        room_id: &str,
        pairing_code: &str,
        since_seq: u64,
    ) -> Result<PairGetMsgResponse, String> {
        let room = validate_relay_segment(room_id, "room_id")?;
        let code = validate_pairing_code(pairing_code)?;
        let url = format!("{}/v2/pair/{room}/msg?since_seq={since_seq}", self.base_url);
        let req = self
            .apply_common_headers(self.agent.get(&url))
            .set("X-Pairing-Code", &code);
        match req.call() {
            Ok(resp) => {
                let bytes = read_bounded_bytes(resp, MAX_RELAY_PAIR_MSG_BYTES, "pair/msg GET")?;
                serde_json::from_slice(&bytes)
                    .map_err(|e| format!("Invalid pair/msg GET JSON: {e}"))
            }
            Err(ureq::Error::Status(code_http, resp)) => {
                Err(extract_error_message(resp, code_http, "pair/msg GET"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("Relay pair/msg GET transport error: {t}"))
            }
        }
    }

    pub fn push_deltas(
        &self,
        namespace_id: &str,
        bearer_token: &str,
        delta_bytes: &[u8],
    ) -> Result<PushDeltaResponse, String> {
        let ns = validate_relay_segment(namespace_id, "namespace_id")?;
        if delta_bytes.is_empty() {
            return Err("Cannot push empty delta payload".to_string());
        }
        if delta_bytes.len() > MAX_SYNC_BUNDLE_BYTES {
            return Err("Delta payload exceeds MAX_SYNC_BUNDLE_BYTES".to_string());
        }
        let url = format!("{}/v2/ns/{ns}/deltas", self.base_url);
        let req = self
            .apply_bearer(self.agent.post(&url), bearer_token)?
            .set("Content-Type", "application/octet-stream");
        match req.send_bytes(delta_bytes) {
            Ok(resp) => {
                let bytes = read_bounded_bytes(resp, MAX_RELAY_JSON_BYTES, "deltas POST")?;
                serde_json::from_slice(&bytes).map_err(|e| format!("Invalid deltas POST JSON: {e}"))
            }
            Err(ureq::Error::Status(code, resp)) => {
                Err(extract_error_message(resp, code, "deltas POST"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("Relay deltas POST transport error: {t}"))
            }
        }
    }

    pub fn pull_deltas(
        &self,
        namespace_id: &str,
        bearer_token: &str,
        since_seq: u64,
        limit: Option<usize>,
    ) -> Result<PullDeltasResponse, String> {
        let ns = validate_relay_segment(namespace_id, "namespace_id")?;
        let lim = limit.unwrap_or(100).clamp(1, 500);
        let url = format!(
            "{}/v2/ns/{ns}/deltas?since_seq={since_seq}&limit={lim}",
            self.base_url
        );
        let req = self.apply_bearer(self.agent.get(&url), bearer_token)?;
        match req.call() {
            Ok(resp) => {
                let bytes = read_bounded_bytes(resp, MAX_SYNC_BUNDLE_BYTES, "deltas GET")?;
                serde_json::from_slice(&bytes).map_err(|e| format!("Invalid deltas GET JSON: {e}"))
            }
            Err(ureq::Error::Status(code, resp)) => {
                Err(extract_error_message(resp, code, "deltas GET"))
            }
            Err(ureq::Error::Transport(t)) => Err(format!("Relay deltas GET transport error: {t}")),
        }
    }

    pub fn get_checkpoint(
        &self,
        namespace_id: &str,
        bearer_token: &str,
    ) -> Result<Option<RelayCheckpoint>, String> {
        let ns = validate_relay_segment(namespace_id, "namespace_id")?;
        let url = format!("{}/v2/ns/{ns}/checkpoint", self.base_url);
        let req = self.apply_bearer(self.agent.get(&url), bearer_token)?;
        match req.call() {
            Ok(resp) => {
                let etag = resp.header("ETag").map(str::to_string);
                let checkpoint_seq = resp
                    .header("X-Checkpoint-Seq")
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .unwrap_or(0);
                let bytes = read_bounded_bytes(resp, MAX_SYNC_BUNDLE_BYTES, "checkpoint GET")?;
                Ok(Some(RelayCheckpoint {
                    bytes,
                    etag,
                    checkpoint_seq,
                }))
            }
            Err(ureq::Error::Status(404, _)) => Ok(None),
            Err(ureq::Error::Status(code, resp)) => {
                Err(extract_error_message(resp, code, "checkpoint GET"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("Relay checkpoint GET transport error: {t}"))
            }
        }
    }

    pub fn put_checkpoint(
        &self,
        namespace_id: &str,
        bearer_token: &str,
        checkpoint_bytes: &[u8],
        if_match: Option<&str>,
        compacted_through_seq: Option<u64>,
    ) -> Result<PutCheckpointOutcome, String> {
        let ns = validate_relay_segment(namespace_id, "namespace_id")?;
        if checkpoint_bytes.is_empty() {
            return Err("Cannot upload empty checkpoint".to_string());
        }
        if checkpoint_bytes.len() > MAX_SYNC_BUNDLE_BYTES {
            return Err("Checkpoint exceeds MAX_SYNC_BUNDLE_BYTES".to_string());
        }
        let url = format!("{}/v2/ns/{ns}/checkpoint", self.base_url);
        let mut req = self
            .apply_bearer(self.agent.put(&url), bearer_token)?
            .set("Content-Type", "application/octet-stream");
        if let Some(etag) = if_match.map(str::trim).filter(|s| !s.is_empty()) {
            req = req.set("If-Match", etag);
        }
        if let Some(through) = compacted_through_seq {
            req = req.set("X-Compacted-Through-Seq", &through.to_string());
        }
        match req.send_bytes(checkpoint_bytes) {
            Ok(resp) => {
                let header_etag = resp.header("ETag").map(str::to_string);
                let bytes = read_bounded_bytes(resp, 64 * 1024, "checkpoint PUT")?;
                let mut parsed: PutCheckpointResponse = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("Invalid checkpoint PUT JSON: {e}"))?;
                if parsed.etag.is_empty() {
                    if let Some(h) = header_etag {
                        parsed.etag = h;
                    }
                }
                Ok(PutCheckpointOutcome::Success(parsed))
            }
            Err(ureq::Error::Status(412, resp)) => {
                let current_etag = resp.header("ETag").map(str::to_string);
                Ok(PutCheckpointOutcome::PreconditionFailed { current_etag })
            }
            Err(ureq::Error::Status(code, resp)) => {
                Err(extract_error_message(resp, code, "checkpoint PUT"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("Relay checkpoint PUT transport error: {t}"))
            }
        }
    }

    pub fn send_tab(
        &self,
        namespace_id: &str,
        bearer_token: &str,
        upload: &RelaySendTabUpload,
    ) -> Result<SendTabUploadResponse, String> {
        let ns = validate_relay_segment(namespace_id, "namespace_id")?;
        let url = format!("{}/v2/ns/{ns}/send-tab", self.base_url);
        let body = serde_json::to_vec(upload)
            .map_err(|e| format!("Failed to encode send-tab JSON: {e}"))?;
        if body.len() > MAX_RELAY_SEND_TAB_BYTES {
            return Err("Send-Tab payload exceeds size cap".to_string());
        }
        let req = self
            .apply_bearer(self.agent.post(&url), bearer_token)?
            .set("Content-Type", "application/json");
        match req.send_bytes(&body) {
            Ok(resp) => {
                let bytes = read_bounded_bytes(resp, 64 * 1024, "send-tab POST")?;
                serde_json::from_slice(&bytes)
                    .map_err(|e| format!("Invalid send-tab POST JSON: {e}"))
            }
            Err(ureq::Error::Status(code, resp)) => {
                Err(extract_error_message(resp, code, "send-tab POST"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("Relay send-tab POST transport error: {t}"))
            }
        }
    }

    pub fn poll_sent_tabs(
        &self,
        namespace_id: &str,
        bearer_token: &str,
        since_seq: u64,
        target_device_id: Option<&str>,
        consume: bool,
    ) -> Result<PollSentTabsResponse, String> {
        let ns = validate_relay_segment(namespace_id, "namespace_id")?;
        let mut qs = format!("since_seq={since_seq}");
        if let Some(dev) = target_device_id.map(str::trim).filter(|s| !s.is_empty()) {
            let encoded: String = url::form_urlencoded::byte_serialize(dev.as_bytes()).collect();
            qs.push_str(&format!("&target_device_id={encoded}"));
        }
        if consume {
            qs.push_str("&consume=true");
        }
        let url = format!("{}/v2/ns/{ns}/send-tab?{qs}", self.base_url);
        let req = self.apply_bearer(self.agent.get(&url), bearer_token)?;
        match req.call() {
            Ok(resp) => {
                let bytes = read_bounded_bytes(resp, MAX_RELAY_JSON_BYTES, "send-tab GET")?;
                serde_json::from_slice(&bytes)
                    .map_err(|e| format!("Invalid send-tab GET JSON: {e}"))
            }
            Err(ureq::Error::Status(code, resp)) => {
                Err(extract_error_message(resp, code, "send-tab GET"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("Relay send-tab GET transport error: {t}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    use crate::sync::crypto::{derive_sync_pairing_keys, derive_sync_subkeys};
    use crate::sync::delta_v2::generate_pairing_code;

    #[test]
    fn relay_url_ssrf_guard_blocks_remote_http_and_private_ips_allows_loopback_when_opted_in() {
        // Default: HTTPS-only, loopback blocked
        assert!(validate_relay_url_syntax("http://relay.example.com", false).is_err());
        assert!(validate_relay_url_syntax("http://127.0.0.1:8787", false).is_err());
        assert!(validate_relay_url_syntax("https://127.0.0.1:8787", false).is_err());
        assert!(validate_relay_url_syntax("https://localhost:8787", false).is_err());
        assert!(validate_relay_url_syntax("https://169.254.169.254", false).is_err());
        assert!(validate_relay_url_syntax("https://user:pass@relay.example.com", false).is_err());
        assert_eq!(
            validate_relay_url_syntax("https://relay.example.com:8443/sync/", false)
                .unwrap()
                .1,
            "https://relay.example.com:8443/sync"
        );

        // Opt-in loopback HTTP: allowed ONLY for loopback, still blocks remote HTTP & private non-loopback
        assert_eq!(
            validate_relay_url_syntax("http://127.0.0.1:8787/", true)
                .unwrap()
                .1,
            "http://127.0.0.1:8787"
        );
        assert_eq!(
            validate_relay_url_syntax("http://localhost:8787", true)
                .unwrap()
                .1,
            "http://localhost:8787"
        );
        assert!(validate_relay_url_syntax("http://192.168.1.5:8787", true).is_err());
        assert!(validate_relay_url_syntax("http://relay.example.com", true).is_err());
        assert!(validate_relay_url_syntax("http://user:pass@127.0.0.1:8787", true).is_err());
    }

    #[test]
    fn pairing_bundle_e2ee_roundtrip_rejects_wrong_code_or_room() {
        let (kdf, root_key, ns) =
            derive_sync_pairing_keys("super-secret-relay-passphrase", false).unwrap();
        let bundle = PairingKeyBundle {
            version: 1,
            namespace_id: ns.clone(),
            kdf: kdf.clone(),
            root_key_b64: B64.encode(*root_key),
            sender_device_id: "dev-alpha".into(),
            relay_url: Some("https://relay.example.com".into()),
            created_at_ms: 1_700_000_000_000,
        };
        let code = "AE7H9R";
        let room = "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6";
        let sealed = seal_pairing_bundle(&bundle, code, room).unwrap();
        assert!(!sealed.contains(&ns));
        assert!(!sealed.contains(&bundle.root_key_b64));

        // Works with lowercase/hyphenated code input
        let opened = open_pairing_bundle(&sealed, "ae7-h9r", room).unwrap();
        assert_eq!(opened, bundle);
        assert!(validate_sync_kdf_meta(&opened.kdf).is_ok());

        // Rejects wrong code & wrong room ID (AAD + scrypt key mismatch)
        assert!(open_pairing_bundle(&sealed, "ZZZZZZ", room).is_err());
        assert!(open_pairing_bundle(&sealed, code, "f1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6").is_err());
    }

    #[test]
    fn send_tab_envelope_encrypts_and_validates_url() {
        let key = [0x42u8; SYNC_KEY_LEN];
        let payload = SendTabPayload {
            id: "tab-123".into(),
            url: "https://doc.rust-lang.org/".into(),
            title: "Rust Docs".into(),
            sender_device_id: "dev-a".into(),
            target_device_id: Some("dev-b".into()),
            target_workspace_id: None,
            sent_at_ms: 5000,
        };
        let upload = seal_send_tab_payload(&payload, &key).unwrap();
        assert!(!upload.encrypted_payload_b64.contains("rust-lang.org"));

        let item = RelaySendTabItem {
            seq: 1,
            id: upload.id.clone(),
            target_device_id: upload.target_device_id.clone(),
            payload: serde_json::to_value(&upload).unwrap(),
            created_at_ms: 5001,
        };
        let opened = open_send_tab_payload(&item, &key).unwrap();
        assert_eq!(opened, payload);

        // Rejects unsafe URLs before encryption
        let mut bad = payload;
        bad.url = "javascript:alert(1)".into();
        assert!(seal_send_tab_payload(&bad, &key).is_err());
    }

    #[derive(Default)]
    struct MockRelayState {
        rooms: BTreeMap<String, (String, Vec<RelayPairingMessage>)>,
        deltas: BTreeMap<String, Vec<(u64, Vec<u8>)>>,
        checkpoints: BTreeMap<String, (String, u64, Vec<u8>)>,
        send_tabs: BTreeMap<String, Vec<RelaySendTabItem>>,
    }

    fn spawn_mock_relay() -> (String, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let state = Arc::new(Mutex::new(MockRelayState::default()));

        let handle = std::thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let mut reader = BufReader::new(stream.try_clone().unwrap());
                        let mut req_line = String::new();
                        if reader.read_line(&mut req_line).is_err() || req_line.is_empty() {
                            continue;
                        }
                        let mut parts = req_line.split_whitespace();
                        let method = parts.next().unwrap_or("");
                        let target = parts.next().unwrap_or("/");
                        let (path, query) = target.split_once('?').unwrap_or((target, ""));
                        let mut content_len = 0usize;
                        let mut headers = BTreeMap::<String, String>::new();
                        loop {
                            let mut line = String::new();
                            if reader.read_line(&mut line).is_err() {
                                break;
                            }
                            let trimmed = line.trim_end_matches(['\r', '\n']);
                            if trimmed.is_empty() {
                                break;
                            }
                            if let Some((k, v)) = trimmed.split_once(':') {
                                let kl = k.trim().to_ascii_lowercase();
                                if kl == "content-length" {
                                    content_len = v.trim().parse().unwrap_or(0);
                                }
                                headers.insert(kl, v.trim().to_string());
                            }
                        }
                        let mut body = vec![0u8; content_len];
                        if content_len > 0 {
                            let _ = std::io::Read::read_exact(&mut reader, &mut body);
                        }

                        let mut st = state.lock().unwrap();
                        let (status, extra_hdrs, resp_body): (u16, Vec<(&str, String)>, Vec<u8>) =
                            if method == "GET" && path == "/health" {
                                (
                                    200,
                                    vec![("Content-Type", "application/json".into())],
                                    serde_json::to_vec(&serde_json::json!({
                                        "status": "ok",
                                        "service": "aether-sync-server",
                                        "version": 2,
                                        "timestampMs": 123456
                                    }))
                                    .unwrap(),
                                )
                            } else if method == "POST" && path == "/v2/pair/create" {
                                let code = generate_pairing_code();
                                let room = "room0123456789abcdef".to_string();
                                st.rooms.insert(room.clone(), (code.clone(), Vec::new()));
                                (
                                    201,
                                    vec![("Content-Type", "application/json".into())],
                                    serde_json::to_vec(&serde_json::json!({
                                        "roomId": room,
                                        "pairingCode": code,
                                        "ttlSecs": 180,
                                        "expiresAtMs": 9999999,
                                        "maxAttempts": 3
                                    }))
                                    .unwrap(),
                                )
                            } else if let Some(rest) = path.strip_prefix("/v2/pair/") {
                                let room = rest.trim_end_matches("/msg");
                                let supplied =
                                    headers.get("x-pairing-code").cloned().unwrap_or_default();
                                match st.rooms.get_mut(room) {
                                    Some((expected_code, msgs)) if expected_code == &supplied => {
                                        if method == "POST" {
                                            let v: serde_json::Value =
                                                serde_json::from_slice(&body).unwrap();
                                            let seq = msgs.len() as u64 + 1;
                                            msgs.push(RelayPairingMessage {
                                                seq,
                                                sender_role: v["senderRole"]
                                                    .as_str()
                                                    .unwrap_or("peer")
                                                    .into(),
                                                payload_b64: v["payloadB64"]
                                                    .as_str()
                                                    .unwrap_or("")
                                                    .into(),
                                                created_at_ms: 1000 + seq,
                                            });
                                            (
                                                201,
                                                vec![("Content-Type", "application/json".into())],
                                                serde_json::to_vec(&serde_json::json!({
                                                    "roomId": room,
                                                    "seq": seq,
                                                    "expiresAtMs": 9999999
                                                }))
                                                .unwrap(),
                                            )
                                        } else {
                                            (
                                                200,
                                                vec![("Content-Type", "application/json".into())],
                                                serde_json::to_vec(&serde_json::json!({
                                                    "roomId": room,
                                                    "expiresAtMs": 9999999,
                                                    "messages": msgs
                                                }))
                                                .unwrap(),
                                            )
                                        }
                                    }
                                    Some(_) => (
                                        403,
                                        vec![("Content-Type", "application/json".into())],
                                        br#"{"error":"invalid pairing code"}"#.to_vec(),
                                    ),
                                    None => (
                                        404,
                                        vec![("Content-Type", "application/json".into())],
                                        br#"{"error":"room not found"}"#.to_vec(),
                                    ),
                                }
                            } else if let Some(rest) = path.strip_prefix("/v2/ns/") {
                                let auth_ok = headers
                                    .get("authorization")
                                    .is_some_and(|a| a.starts_with("Bearer "));
                                if !auth_ok {
                                    (401, vec![], br#"{"error":"unauthorized"}"#.to_vec())
                                } else {
                                    let (ns, resource) = rest.split_once('/').unwrap_or((rest, ""));
                                    match (resource, method) {
                                        ("deltas", "POST") => {
                                            let list = st.deltas.entry(ns.to_string()).or_default();
                                            let seq = list.len() as u64 + 1;
                                            let digest = hex_encode_bytes(&Sha256::digest(&body));
                                            list.push((seq, body.clone()));
                                            (
                                                201,
                                                vec![("Content-Type", "application/json".into())],
                                                serde_json::to_vec(&serde_json::json!({
                                                    "namespaceId": ns,
                                                    "seq": seq,
                                                    "bytes": body.len(),
                                                    "sha256": digest,
                                                    "createdAtMs": 2000 + seq
                                                }))
                                                .unwrap(),
                                            )
                                        }
                                        ("deltas", "GET") => {
                                            let since = query
                                                .split('&')
                                                .find_map(|p| p.strip_prefix("since_seq="))
                                                .and_then(|s| s.parse::<u64>().ok())
                                                .unwrap_or(0);
                                            let list =
                                                st.deltas.get(ns).cloned().unwrap_or_default();
                                            let head = list.last().map_or(0, |(s, _)| *s);
                                            let out: Vec<_> = list
                                                .into_iter()
                                                .filter(|(s, _)| *s > since)
                                                .map(|(s, b)| {
                                                    serde_json::json!({
                                                        "seq": s,
                                                        "bytes": b.len(),
                                                        "sha256": hex_encode_bytes(&Sha256::digest(&b)),
                                                        "createdAtMs": 2000 + s,
                                                        "payloadB64": B64.encode(b)
                                                    })
                                                })
                                                .collect();
                                            (
                                                200,
                                                vec![("Content-Type", "application/json".into())],
                                                serde_json::to_vec(&serde_json::json!({
                                                    "namespaceId": ns,
                                                    "sinceSeq": since,
                                                    "headSeq": head,
                                                    "compactedBeforeSeq": 0,
                                                    "deltas": out
                                                }))
                                                .unwrap(),
                                            )
                                        }
                                        ("checkpoint", "GET") => match st.checkpoints.get(ns) {
                                            Some((etag, seq, data)) => (
                                                200,
                                                vec![
                                                    (
                                                        "Content-Type",
                                                        "application/octet-stream".into(),
                                                    ),
                                                    ("ETag", etag.clone()),
                                                    ("X-Checkpoint-Seq", seq.to_string()),
                                                ],
                                                data.clone(),
                                            ),
                                            None => {
                                                (404, vec![], br#"{"error":"not found"}"#.to_vec())
                                            }
                                        },
                                        ("checkpoint", "PUT") => {
                                            let if_match =
                                                headers.get("if-match").map(String::as_str);
                                            let through = headers
                                                .get("x-compacted-through-seq")
                                                .and_then(|s| s.parse::<u64>().ok())
                                                .unwrap_or(0);
                                            let conflict = st.checkpoints.get(ns).is_some_and(
                                                |(cur, _, _)| if_match != Some(cur.as_str()),
                                            );
                                            if conflict {
                                                let cur = st.checkpoints[ns].0.clone();
                                                (
                                                    412,
                                                    vec![
                                                        ("Content-Type", "application/json".into()),
                                                        ("ETag", cur.clone()),
                                                    ],
                                                    serde_json::to_vec(&serde_json::json!({
                                                        "error": "etag mismatch",
                                                        "currentEtag": cur
                                                    }))
                                                    .unwrap(),
                                                )
                                            } else {
                                                let next_etag =
                                                    format!("\"ckpt-{through}-{}\"", body.len());
                                                st.checkpoints.insert(
                                                    ns.to_string(),
                                                    (next_etag.clone(), through, body.clone()),
                                                );
                                                (
                                                    200,
                                                    vec![
                                                        ("Content-Type", "application/json".into()),
                                                        ("ETag", next_etag.clone()),
                                                    ],
                                                    serde_json::to_vec(&serde_json::json!({
                                                        "namespaceId": ns,
                                                        "etag": next_etag,
                                                        "compactedThroughSeq": through,
                                                        "prunedDeltas": 1,
                                                        "bytes": body.len()
                                                    }))
                                                    .unwrap(),
                                                )
                                            }
                                        }
                                        ("send-tab", "POST") => {
                                            let v: serde_json::Value =
                                                serde_json::from_slice(&body).unwrap();
                                            let inbox =
                                                st.send_tabs.entry(ns.to_string()).or_default();
                                            let seq = inbox.len() as u64 + 1;
                                            let id = v["id"].as_str().unwrap_or("tab").to_string();
                                            inbox.push(RelaySendTabItem {
                                                seq,
                                                id: id.clone(),
                                                target_device_id: v
                                                    .get("targetDeviceId")
                                                    .and_then(|t| t.as_str())
                                                    .map(str::to_string),
                                                payload: v,
                                                created_at_ms: 3000 + seq,
                                            });
                                            (
                                                201,
                                                vec![("Content-Type", "application/json".into())],
                                                serde_json::to_vec(&serde_json::json!({
                                                    "namespaceId": ns,
                                                    "id": id,
                                                    "seq": seq,
                                                    "createdAtMs": 3000 + seq
                                                }))
                                                .unwrap(),
                                            )
                                        }
                                        ("send-tab", "GET") => {
                                            let consume = query.contains("consume=true");
                                            let inbox = st.send_tabs.get_mut(ns);
                                            let items = match inbox {
                                                Some(list) => {
                                                    let cloned = list.clone();
                                                    if consume {
                                                        list.clear();
                                                    }
                                                    cloned
                                                }
                                                None => Vec::new(),
                                            };
                                            let head = items.last().map_or(0, |i| i.seq);
                                            (
                                                200,
                                                vec![("Content-Type", "application/json".into())],
                                                serde_json::to_vec(&serde_json::json!({
                                                    "namespaceId": ns,
                                                    "headSeq": head,
                                                    "items": items
                                                }))
                                                .unwrap(),
                                            )
                                        }
                                        _ => (404, vec![], br#"{"error":"not found"}"#.to_vec()),
                                    }
                                }
                            } else {
                                (404, vec![], br#"{"error":"not found"}"#.to_vec())
                            };

                        let mut head = format!(
                            "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n",
                            resp_body.len()
                        );
                        for (k, v) in extra_hdrs {
                            head.push_str(&format!("{k}: {v}\r\n"));
                        }
                        head.push_str("\r\n");
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&resp_body);
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        (format!("http://{addr}"), stop, handle)
    }

    #[test]
    fn relay_v2_client_exercises_full_wire_protocol_against_mock_server() {
        let (base_url, stop, handle) = spawn_mock_relay();
        // Default client must reject loopback HTTP!
        assert!(SyncRelayV2Client::new(&base_url, false, None).is_err());

        let client = SyncRelayV2Client::new(&base_url, true, None).unwrap();
        let health = client.health().unwrap();
        assert_eq!(health.status, "ok");
        assert_eq!(health.version, 2);

        // Full E2EE pairing code-room exchange
        let (kdf, root_key, ns) =
            derive_sync_pairing_keys("pair-relay-full-roundtrip", false).unwrap();
        let salt = validate_sync_kdf_meta(&kdf).unwrap();
        let subkeys = derive_sync_subkeys(&root_key, &salt).unwrap();
        let bearer = derive_relay_bearer_token(&root_key, &salt).unwrap();

        let room = client.pair_create(Some(120)).unwrap();
        let bundle = PairingKeyBundle {
            version: 1,
            namespace_id: ns.clone(),
            kdf: kdf.clone(),
            root_key_b64: B64.encode(*root_key),
            sender_device_id: "dev-a".into(),
            relay_url: Some(base_url.clone()),
            created_at_ms: 1000,
        };
        let sealed = seal_pairing_bundle(&bundle, &room.pairing_code, &room.room_id).unwrap();
        let posted = client
            .pair_post_msg(&room.room_id, &room.pairing_code, "initiator", &sealed)
            .unwrap();
        assert_eq!(posted.seq, 1);

        let fetched = client
            .pair_get_msg(&room.room_id, &room.pairing_code, 0)
            .unwrap();
        assert_eq!(fetched.messages.len(), 1);
        let recovered = open_pairing_bundle(
            &fetched.messages[0].payload_b64,
            &room.pairing_code,
            &room.room_id,
        )
        .unwrap();
        assert_eq!(recovered.namespace_id, ns);

        // Wrong pairing code rejected by server
        assert!(client.pair_get_msg(&room.room_id, "ZZZZZZ", 0).is_err());

        // Delta push + pull
        let pushed = client
            .push_deltas(&ns, &bearer, b"AED2-encrypted-blob")
            .unwrap();
        assert_eq!(pushed.seq, 1);
        let pulled = client.pull_deltas(&ns, &bearer, 0, Some(50)).unwrap();
        assert_eq!(pulled.head_seq, 1);
        assert_eq!(pulled.deltas.len(), 1);
        assert_eq!(
            B64.decode(&pulled.deltas[0].payload_b64).unwrap(),
            b"AED2-encrypted-blob"
        );

        // Checkpoint ETag CAS
        assert!(client.get_checkpoint(&ns, &bearer).unwrap().is_none());
        let PutCheckpointOutcome::Success(ck1) = client
            .put_checkpoint(&ns, &bearer, b"CKPT-1", None, Some(1))
            .unwrap()
        else {
            panic!("expected initial checkpoint success");
        };
        let got_ck = client.get_checkpoint(&ns, &bearer).unwrap().unwrap();
        assert_eq!(got_ck.bytes, b"CKPT-1");
        assert_eq!(got_ck.etag.as_deref(), Some(ck1.etag.as_str()));

        // Stale ETag -> 412 PreconditionFailed
        match client
            .put_checkpoint(&ns, &bearer, b"CKPT-2", Some("\"stale\""), Some(1))
            .unwrap()
        {
            PutCheckpointOutcome::PreconditionFailed { current_etag } => {
                assert_eq!(current_etag.as_deref(), Some(ck1.etag.as_str()));
            }
            other => panic!("expected 412 conflict, got {other:?}"),
        }

        // Send-Tab push + consume poll
        let st_upload = seal_send_tab_payload(
            &SendTabPayload {
                id: "st-1".into(),
                url: "https://example.org/article".into(),
                title: "Article".into(),
                sender_device_id: "dev-a".into(),
                target_device_id: Some("dev-b".into()),
                target_workspace_id: None,
                sent_at_ms: 4000,
            },
            &subkeys.enc_key,
        )
        .unwrap();
        let st_res = client.send_tab(&ns, &bearer, &st_upload).unwrap();
        assert_eq!(st_res.seq, 1);

        let polled = client
            .poll_sent_tabs(&ns, &bearer, 0, Some("dev-b"), true)
            .unwrap();
        assert_eq!(polled.items.len(), 1);
        let opened_tab = open_send_tab_payload(&polled.items[0], &subkeys.enc_key).unwrap();
        assert_eq!(opened_tab.url, "https://example.org/article");

        let polled_again = client
            .poll_sent_tabs(&ns, &bearer, 0, Some("dev-b"), false)
            .unwrap();
        assert!(polled_again.items.is_empty());

        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap();
    }
}
