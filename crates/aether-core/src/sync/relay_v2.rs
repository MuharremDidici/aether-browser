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
use hmac::{Hmac, Mac};
use rand::rngs::OsRng;
use rand::RngCore;
use scrypt::{scrypt, Params as ScryptParams};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, Zeroizing};

use crate::net::is_ssrf_blocked_ip;

use super::byos::{validate_sync_endpoint_syntax, validate_sync_endpoint_url};
use super::crypto::{
    constant_time_eq, derive_sync_format_key, derive_sync_subkeys, hkdf_sha256_expand,
    hkdf_sha256_extract, validate_sync_kdf_meta,
};
#[cfg(test)]
use super::delta_v2::validate_pairing_code;
use super::delta_v2::{SendTabPayload, CROCKFORD_BASE32_ALPHABET};
use super::persistence::hex_encode_bytes;
use super::sanitize::is_safe_synced_url;
use super::types::{SyncKdfMeta, ValidatedSyncEndpoint};
use super::{
    MAX_SYNC_BUNDLE_BYTES, SYNC_KEY_LEN, SYNC_NONCE_LEN, SYNC_SCRYPT_LOG_N, SYNC_SCRYPT_P,
    SYNC_SCRYPT_R,
};

type HmacSha256 = Hmac<Sha256>;

pub const PAIRING_SECRET_CHARS: usize = 16;

const RELAY_TIMEOUT_SECS: u64 = 15;
const MAX_RELAY_JSON_BYTES: usize = 8 * 1024 * 1024;
const MAX_RELAY_PAIR_MSG_BYTES: usize = 64 * 1024;
const MAX_RELAY_SEND_TAB_BYTES: usize = 128 * 1024;
const PAIRING_BUNDLE_VERSION: u32 = 1;
#[cfg(test)]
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

impl Drop for PairingKeyBundle {
    fn drop(&mut self) {
        self.root_key_b64.zeroize();
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SealedPairingEnvelope {
    v: u32,
    nonce_b64: String,
    ciphertext_b64: String,
}

#[cfg(test)]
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

#[cfg(test)]
fn pairing_room_aad(room_id: &str, normalized_code: &str) -> Vec<u8> {
    format!("aether-sync:v2:pair-room-aad:{room_id}:{normalized_code}").into_bytes()
}

/// Encrypts a [`PairingKeyBundle`] for opaque transit through `/v2/pair/{room_id}/msg`.
#[cfg(test)]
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
#[cfg(test)]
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

/// Generates a client-only 80-bit CSPRNG pairing secret formatted as 16 Crockford Base32 chars.
/// Never transmitted to the relay server.
pub fn generate_pairing_secret() -> Zeroizing<String> {
    let mut rnd = Zeroizing::new([0u8; PAIRING_SECRET_CHARS]);
    OsRng.fill_bytes(&mut *rnd);
    let mut out = Zeroizing::new(String::with_capacity(PAIRING_SECRET_CHARS));
    for b in rnd.iter() {
        out.push(CROCKFORD_BASE32_ALPHABET[(*b & 0x1F) as usize] as char);
    }
    out
}

/// Validates and canonicalizes a 16-character (80-bit) Crockford Base32 pairing secret.
pub fn validate_pairing_secret(raw: &str) -> Result<Zeroizing<String>, String> {
    let mut cleaned = Zeroizing::new(
        raw.chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .map(|c| c.to_ascii_uppercase())
            .collect::<String>(),
    );
    if cleaned.len() != PAIRING_SECRET_CHARS {
        return Err(
            "Pairing secret must be exactly 16 Crockford Base32 characters (80-bit entropy)"
                .to_string(),
        );
    }
    for b in cleaned.as_bytes() {
        if !CROCKFORD_BASE32_ALPHABET.contains(b) {
            return Err("Invalid Crockford Base32 character in pairing secret".to_string());
        }
    }
    let out = Zeroizing::new(std::mem::take(&mut *cleaned));
    Ok(out)
}

/// Ephemeral X25519 keypair bytes (`secret` zeroized on drop).
pub struct X25519KeypairBytes {
    pub secret: Zeroizing<[u8; 32]>,
    pub public: [u8; 32],
}

impl X25519KeypairBytes {
    pub fn generate() -> Self {
        let mut sk_bytes = Zeroizing::new([0u8; 32]);
        OsRng.fill_bytes(&mut *sk_bytes);
        let sk = StaticSecret::from(*sk_bytes);
        let pk = PublicKey::from(&sk);
        Self {
            secret: sk_bytes,
            public: pk.to_bytes(),
        }
    }
}

/// Derives `scrypt(pairing_secret, "aether-pair-auth:" || room_id)` for PAKE-like binding.
pub fn derive_pairing_auth_key(
    pairing_secret: &str,
    room_id: &str,
) -> Result<Zeroizing<[u8; SYNC_KEY_LEN]>, String> {
    let normalized = validate_pairing_secret(pairing_secret)?;
    let room = validate_relay_segment(room_id, "room_id")?;
    let mut salt = Vec::with_capacity(17 + room.len());
    salt.extend_from_slice(b"aether-pair-auth:");
    salt.extend_from_slice(room.as_bytes());
    let params = ScryptParams::new(
        SYNC_SCRYPT_LOG_N,
        SYNC_SCRYPT_R,
        SYNC_SCRYPT_P,
        SYNC_KEY_LEN,
    )
    .map_err(|e| format!("Invalid pairing scrypt parameters: {e}"))?;
    let mut key = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    scrypt(normalized.as_bytes(), &salt, &params, &mut *key)
        .map_err(|e| format!("Pairing auth key derivation failed: {e}"))?;
    Ok(key)
}

fn compute_joiner_pk_mac(scrypt_key: &[u8; SYNC_KEY_LEN], pk_b: &[u8; 32]) -> [u8; 32] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(scrypt_key)
        .expect("HMAC-SHA256 accepts 32-byte key");
    mac.update(b"joiner-pk:");
    mac.update(pk_b);
    let bytes = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    out
}

fn derive_x25519_wrap_key(
    shared_secret: &[u8; 32],
    scrypt_key: &[u8; SYNC_KEY_LEN],
    room_id: &str,
    pk_a: &[u8; 32],
    pk_b: &[u8; 32],
) -> Result<Zeroizing<[u8; SYNC_KEY_LEN]>, String> {
    let mut ikm = Zeroizing::new([0u8; 64]);
    ikm[..32].copy_from_slice(shared_secret);
    ikm[32..].copy_from_slice(scrypt_key);

    let mut salt_hasher = Sha256::new();
    salt_hasher.update(b"aether-sync:v2:x25519-salt:");
    salt_hasher.update(room_id.as_bytes());
    let salt: [u8; 32] = salt_hasher.finalize().into();

    let prk = hkdf_sha256_extract(&salt, &*ikm);
    let mut info = Vec::with_capacity(31 + 32 + 32);
    info.extend_from_slice(b"aether-sync:v2:pair-bundle-wrap");
    info.extend_from_slice(pk_a);
    info.extend_from_slice(pk_b);

    let mut wrap_key = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    hkdf_sha256_expand(&prk, &info, &mut *wrap_key)?;
    Ok(wrap_key)
}

fn x25519_bundle_aad(room_id: &str, pk_a: &[u8; 32], pk_b: &[u8; 32]) -> Vec<u8> {
    let mut aad = Vec::with_capacity(room_id.len() + 64);
    aad.extend_from_slice(room_id.as_bytes());
    aad.extend_from_slice(pk_a);
    aad.extend_from_slice(pk_b);
    aad
}

fn decode_32_b64(raw: &str, label: &str) -> Result<[u8; 32], String> {
    let bytes = B64
        .decode(raw.trim())
        .map_err(|e| format!("Invalid {label} base64: {e}"))?;
    if bytes.len() != 32 {
        return Err(format!("Invalid {label} length: expected 32 bytes"));
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Ok(out)
}

/// Wire payload posted by Device B (`role: "joiner_hello"`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinerHelloMessage {
    pub role: String,
    pub pk_b: String,
    pub mac_b: String,
}

/// Wire payload posted by Device A (`role: "initiator_bundle"`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitiatorBundleMessage {
    pub role: String,
    pub pk_a: String,
    pub nonce: String,
    pub ciphertext: String,
}

/// Device B step 1: generates ephemeral X25519 keypair and builds authenticated `joiner_hello`.
pub fn build_joiner_hello(
    pairing_secret: &str,
    room_id: &str,
) -> Result<(X25519KeypairBytes, String), String> {
    let scrypt_key = derive_pairing_auth_key(pairing_secret, room_id)?;
    let kp_b = X25519KeypairBytes::generate();
    let mac_b = compute_joiner_pk_mac(&scrypt_key, &kp_b.public);
    let msg = JoinerHelloMessage {
        role: "joiner_hello".to_string(),
        pk_b: B64.encode(kp_b.public),
        mac_b: B64.encode(mac_b),
    };
    let json = serde_json::to_vec(&msg)
        .map_err(|e| format!("Failed to serialize joiner_hello: {e}"))?;
    Ok((kp_b, B64.encode(json)))
}

/// Device A step 2a: parses and verifies Device B's `macB` in constant time.
pub fn verify_joiner_hello(
    payload_b64: &str,
    pairing_secret: &str,
    room_id: &str,
) -> Result<[u8; 32], String> {
    let env_bytes = B64
        .decode(payload_b64.trim())
        .map_err(|e| format!("Invalid joiner_hello payload base64: {e}"))?;
    if env_bytes.len() > MAX_RELAY_PAIR_MSG_BYTES {
        return Err("joiner_hello exceeds maximum allowed size".to_string());
    }
    let msg: JoinerHelloMessage = serde_json::from_slice(&env_bytes)
        .map_err(|e| format!("Invalid joiner_hello JSON: {e}"))?;
    if msg.role != "joiner_hello" {
        return Err("Unexpected pairing message role (expected joiner_hello)".to_string());
    }
    let pk_b = decode_32_b64(&msg.pk_b, "pkB")?;
    let mac_b = decode_32_b64(&msg.mac_b, "macB")?;
    let scrypt_key = derive_pairing_auth_key(pairing_secret, room_id)?;
    let expected_mac = compute_joiner_pk_mac(&scrypt_key, &pk_b);
    if !constant_time_eq(&mac_b, &expected_mac) {
        return Err("joiner_hello MAC verification failed".to_string());
    }
    Ok(pk_b)
}

/// Device A step 2b: verifies `joiner_hello`, performs X25519 DH, derives `wrap_key`,
/// and seals `PairingKeyBundle` with AES-256-GCM + AAD = `room_id || pkA || pkB`.
pub fn complete_initiator_bundle(
    bundle: &PairingKeyBundle,
    sk_a_bytes: &[u8; 32],
    joiner_hello_b64: &str,
    pairing_secret: &str,
    room_id: &str,
) -> Result<String, String> {
    let room = validate_relay_segment(room_id, "room_id")?;
    let salt = validate_sync_kdf_meta(&bundle.kdf)?;
    let rk = decode_pairing_bundle_root_key(bundle)?;
    let subkeys = derive_sync_subkeys(&rk, &salt)?;
    if subkeys.namespace_id != bundle.namespace_id {
        return Err("Pairing bundle namespaceId does not match derived root key".to_string());
    }

    let pk_b_bytes = verify_joiner_hello(joiner_hello_b64, pairing_secret, &room)?;
    let scrypt_key = derive_pairing_auth_key(pairing_secret, &room)?;

    let sk_a = StaticSecret::from(*sk_a_bytes);
    let pk_a_bytes = PublicKey::from(&sk_a).to_bytes();
    let shared = sk_a.diffie_hellman(&PublicKey::from(pk_b_bytes));
    if !shared.was_contributory() {
        return Err("Rejected non-contributory X25519 peer public key".to_string());
    }
    let wrap_key =
        derive_x25519_wrap_key(shared.as_bytes(), &scrypt_key, &room, &pk_a_bytes, &pk_b_bytes)?;

    let mut normalized = bundle.clone();
    normalized.version = PAIRING_BUNDLE_VERSION;
    let plaintext = Zeroizing::new(
        serde_json::to_vec(&normalized)
            .map_err(|e| format!("Failed to serialize pairing bundle: {e}"))?,
    );
    let cipher = Aes256Gcm::new_from_slice(&*wrap_key)
        .map_err(|e| format!("Failed to initialize pairing AES-256-GCM: {e}"))?;
    let mut nonce_bytes = [0u8; SYNC_NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let aad = x25519_bundle_aad(&room, &pk_a_bytes, &pk_b_bytes);
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: &plaintext,
                aad: &aad,
            },
        )
        .map_err(|e| format!("Pairing bundle encryption failed: {e}"))?;

    let msg = InitiatorBundleMessage {
        role: "initiator_bundle".to_string(),
        pk_a: B64.encode(pk_a_bytes),
        nonce: B64.encode(nonce_bytes),
        ciphertext: B64.encode(ciphertext),
    };
    let json = serde_json::to_vec(&msg)
        .map_err(|e| format!("Failed to serialize initiator_bundle: {e}"))?;
    Ok(B64.encode(json))
}

/// Device B step 3: performs X25519(skB, pkA), derives `wrap_key`, verifies AAD,
/// and unseals `PairingKeyBundle`.
pub fn open_initiator_bundle(
    payload_b64: &str,
    sk_b_bytes: &[u8; 32],
    pairing_secret: &str,
    room_id: &str,
) -> Result<PairingKeyBundle, String> {
    let room = validate_relay_segment(room_id, "room_id")?;
    let env_bytes = B64
        .decode(payload_b64.trim())
        .map_err(|e| format!("Invalid initiator_bundle payload base64: {e}"))?;
    if env_bytes.len() > MAX_RELAY_PAIR_MSG_BYTES {
        return Err("initiator_bundle exceeds maximum allowed size".to_string());
    }
    let msg: InitiatorBundleMessage = serde_json::from_slice(&env_bytes)
        .map_err(|e| format!("Invalid initiator_bundle JSON: {e}"))?;
    if msg.role != "initiator_bundle" {
        return Err("Unexpected pairing message role (expected initiator_bundle)".to_string());
    }
    let pk_a_bytes = decode_32_b64(&msg.pk_a, "pkA")?;
    let nonce_bytes = B64
        .decode(msg.nonce.trim())
        .map_err(|e| format!("Invalid pairing nonce base64: {e}"))?;
    if nonce_bytes.len() != SYNC_NONCE_LEN {
        return Err("Invalid pairing nonce length".to_string());
    }
    let ciphertext = B64
        .decode(msg.ciphertext.trim())
        .map_err(|e| format!("Invalid pairing ciphertext base64: {e}"))?;

    let scrypt_key = derive_pairing_auth_key(pairing_secret, &room)?;
    let sk_b = StaticSecret::from(*sk_b_bytes);
    let pk_b_bytes = PublicKey::from(&sk_b).to_bytes();
    let shared = sk_b.diffie_hellman(&PublicKey::from(pk_a_bytes));
    if !shared.was_contributory() {
        return Err("Rejected non-contributory X25519 initiator public key".to_string());
    }
    let wrap_key =
        derive_x25519_wrap_key(shared.as_bytes(), &scrypt_key, &room, &pk_a_bytes, &pk_b_bytes)?;

    let cipher = Aes256Gcm::new_from_slice(&*wrap_key)
        .map_err(|e| format!("Failed to initialize pairing AES-256-GCM: {e}"))?;
    let aad = x25519_bundle_aad(&room, &pk_a_bytes, &pk_b_bytes);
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
                "Pairing bundle decryption failed (wrong secret or tampered X25519 transcript)"
                    .to_string()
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
    let _ = decode_pairing_bundle_root_key(&bundle)?;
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
    pub room_token: String,
    pub ttl_secs: u64,
    pub expires_at_ms: u64,
    pub max_attempts: u32,
}

impl Drop for PairCreateResponse {
    fn drop(&mut self) {
        self.room_token.zeroize();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairDeleteResponse {
    pub deleted: bool,
    pub room_id: String,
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
    #[serde(default)]
    pub has_more: bool,
    #[serde(default)]
    pub next_since_seq: u64,
    #[serde(default)]
    pub missing_seqs: Vec<u64>,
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
    let send_tab_key = derive_sync_format_key(enc_key, b"aether-sync:v2:send-tab-key");
    let cipher = Aes256Gcm::new_from_slice(&*send_tab_key)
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

    let send_tab_key = derive_sync_format_key(enc_key, b"aether-sync:v2:send-tab-key");
    let cipher = Aes256Gcm::new_from_slice(&*send_tab_key)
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
        room_token: &str,
        sender_role: &str,
        payload_b64: &str,
    ) -> Result<PairPostMsgResponse, String> {
        let room = validate_relay_segment(room_id, "room_id")?;
        let token = room_token.trim();
        if token.is_empty() || token.len() > 256 {
            return Err("Pairing room token must be 1..=256 characters".to_string());
        }
        if payload_b64.trim().is_empty() {
            return Err("Pairing message payload_b64 cannot be empty".to_string());
        }
        let url = format!("{}/v2/pair/{room}/msg", self.base_url);
        let body = serde_json::to_vec(&serde_json::json!({
            "senderRole": sender_role,
            "payloadB64": payload_b64,
        }))
        .map_err(|e| format!("Failed to encode pair/msg JSON: {e}"))?;
        let req = self
            .apply_common_headers(self.agent.post(&url))
            .set("Content-Type", "application/json")
            .set("X-Pairing-Token", token);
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
        room_token: &str,
        since_seq: u64,
    ) -> Result<PairGetMsgResponse, String> {
        let room = validate_relay_segment(room_id, "room_id")?;
        let token = room_token.trim();
        if token.is_empty() || token.len() > 256 {
            return Err("Pairing room token must be 1..=256 characters".to_string());
        }
        let url = format!("{}/v2/pair/{room}/msg?since_seq={since_seq}", self.base_url);
        let req = self
            .apply_common_headers(self.agent.get(&url))
            .set("X-Pairing-Token", token);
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

    pub fn pair_delete_room(
        &self,
        room_id: &str,
        room_token: &str,
    ) -> Result<PairDeleteResponse, String> {
        let room = validate_relay_segment(room_id, "room_id")?;
        let token = room_token.trim();
        if token.is_empty() || token.len() > 256 {
            return Err("Pairing room token must be 1..=256 characters".to_string());
        }
        let url = format!("{}/v2/pair/{room}", self.base_url);
        let req = self
            .apply_common_headers(self.agent.delete(&url))
            .set("X-Pairing-Token", token);
        match req.call() {
            Ok(resp) => {
                let bytes = read_bounded_bytes(resp, 16 * 1024, "pair DELETE")?;
                serde_json::from_slice(&bytes)
                    .map_err(|e| format!("Invalid pair DELETE JSON: {e}"))
            }
            Err(ureq::Error::Status(code_http, resp)) => {
                Err(extract_error_message(resp, code_http, "pair DELETE"))
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("Relay pair DELETE transport error: {t}"))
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
#[path = "relay_v2_tests.rs"]
mod tests;
