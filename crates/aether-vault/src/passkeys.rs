//! WebAuthn / FIDO2 Passkey (`ES256` P-256 & `EdDSA` Ed25519) keypair generation,
//! encrypted storage (`AES-256-GCM`, record-bound AAD `b"aether-vault:v4:passkey:{id}"` with legacy
//! `b"aether-vault:v4:passkey"` only for `aad_version == 0`), strict `rp_id`
//! validation, and monotonic `sign_count` assertion signing for `aether-vault` v4.

use std::collections::HashMap;
use std::fmt;
use std::net::IpAddr;
use std::str::FromStr;

use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64URL};
use base64::Engine as _;
use ed25519_dalek::{Signer as _, Verifier as _};
use p256::ecdsa::signature::{Signer as _, Verifier as _};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

use aether_core::models::now_millis;
use aether_core::net::registrable_domain;

use crate::crypto::{decrypt_bytes_with_aad, encrypt_bytes_with_aad, EncryptedBlob, KEY_LEN};

/// Legacy static AES-256-GCM AAD for pre-record-ID-bound passkey private keys (`aad_version == 0`).
pub const PASSKEY_PRIVATE_KEY_AAD: &[u8] = b"aether-vault:v4:passkey";

/// Inner AAD schema version indicating record-ID-bound AAD (never falls back to static AAD).
pub const PASSKEY_AAD_VERSION_RECORD_BOUND: u8 = 2;

pub(crate) fn passkey_inner_aad(id: &str) -> Vec<u8> {
    format!("aether-vault:v4:passkey:{id}").into_bytes()
}

fn decrypt_passkey_private_key_compat(
    blob: &EncryptedBlob,
    derived_key: &[u8; KEY_LEN],
    id: &str,
    aad_version: u8,
) -> Result<Zeroizing<Vec<u8>>, String> {
    let scoped_aad = passkey_inner_aad(id);
    if let Ok(pt) = decrypt_bytes_with_aad(blob, derived_key, &scoped_aad) {
        return Ok(Zeroizing::new(pt));
    }
    if aad_version != 0 {
        return Err("passkey private key failed record-bound AAD authentication".to_string());
    }
    // Backward-compatible fallback strictly for legacy aad_version == 0 records.
    decrypt_bytes_with_aad(blob, derived_key, PASSKEY_PRIVATE_KEY_AAD).map(Zeroizing::new)
}

/// WebAuthn authenticatorData flags: UP (0x01) | UV (0x04) | BE (0x08) | BS (0x10).
const AUTH_DATA_FLAGS_UP_UV_BE_BS: u8 = 0x1D;

/// Supported COSE/WebAuthn signature algorithms for software-backed Aether Passkeys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PasskeyAlgorithm {
    #[serde(rename = "ES256")]
    Es256,
    #[serde(rename = "EdDSA")]
    EdDsa,
}

impl PasskeyAlgorithm {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Es256 => "ES256",
            Self::EdDsa => "EdDSA",
        }
    }

    /// Standard COSE algorithm identifier (`-7` = ES256, `-8` = EdDSA).
    pub const fn cose_alg(&self) -> i32 {
        match self {
            Self::Es256 => -7,
            Self::EdDsa => -8,
        }
    }
}

impl fmt::Display for PasskeyAlgorithm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PasskeyAlgorithm {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "ES256" | "es256" | "P-256" | "p256" => Ok(Self::Es256),
            "EdDSA" | "eddsa" | "Ed25519" | "ed25519" => Ok(Self::EdDsa),
            other => Err(format!(
                "unsupported passkey algorithm '{other}' (expected ES256 or EdDSA)"
            )),
        }
    }
}

impl PartialEq<&str> for PasskeyAlgorithm {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

/// Encrypted WebAuthn passkey credential stored inside Aether Vault v4.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultPasskeyEntry {
    pub id: String,
    pub credential_id: String,
    pub rp_id: String,
    pub user_name: String,
    pub user_handle: String,
    pub algorithm: PasskeyAlgorithm,
    pub sign_count: u32,
    pub created_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<u64>,
    /// Base64-encoded public key (uncompressed 65-byte SEC1 point for `ES256`,
    /// or 32-byte verifying key for `EdDSA`).
    pub public_key_b64: String,
    /// Private key scalar/seed encrypted under `AES-256-GCM` with record-bound AAD.
    pub encrypted_private_key: EncryptedBlob,
    /// Inner AAD version (`0` = legacy static `PASSKEY_PRIVATE_KEY_AAD`, `2` = record-ID-bound AAD).
    #[serde(default)]
    pub aad_version: u8,
}

impl Zeroize for VaultPasskeyEntry {
    fn zeroize(&mut self) {
        self.id.zeroize();
        self.credential_id.zeroize();
        self.rp_id.zeroize();
        self.user_name.zeroize();
        self.user_handle.zeroize();
        self.sign_count = 0;
        self.created_at = 0;
        self.last_used_at = None;
        self.public_key_b64.zeroize();
        self.encrypted_private_key.zeroize();
        self.aad_version = 0;
    }
}

/// Non-secret summary of a stored passkey for UI pickers and WebAuthn credential lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultPasskeySummary {
    pub id: String,
    pub credential_id: String,
    pub rp_id: String,
    pub user_name: String,
    pub user_handle: String,
    pub algorithm: PasskeyAlgorithm,
    pub sign_count: u32,
    pub created_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<u64>,
    pub public_key_b64: String,
}

impl From<&VaultPasskeyEntry> for VaultPasskeySummary {
    fn from(entry: &VaultPasskeyEntry) -> Self {
        Self {
            id: entry.id.clone(),
            credential_id: entry.credential_id.clone(),
            rp_id: entry.rp_id.clone(),
            user_name: entry.user_name.clone(),
            user_handle: entry.user_handle.clone(),
            algorithm: entry.algorithm,
            sign_count: entry.sign_count,
            created_at: entry.created_at,
            last_used_at: entry.last_used_at,
            public_key_b64: entry.public_key_b64.clone(),
        }
    }
}

/// Signed WebAuthn assertion payload produced by `sign_assertion`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasskeyAssertion {
    pub credential_id: String,
    pub rp_id: String,
    pub user_handle: String,
    pub algorithm: PasskeyAlgorithm,
    pub authenticator_data: Vec<u8>,
    pub client_data_hash: [u8; 32],
    pub signature: Vec<u8>,
    pub sign_count: u32,
}

/// Validates and normalizes a WebAuthn Relying Party identifier (`rp_id`).
///
/// Rejects empty strings, whitespace/control chars, schemes, ports, paths, IP literals,
/// and bare public suffixes (e.g. `"com"`, `"co.uk"`, `"github.io"`).
pub fn validate_rp_id(raw_rp_id: &str) -> Result<String, String> {
    let trimmed = raw_rp_id.trim();
    if trimmed.is_empty() || trimmed.len() > 253 {
        return Err("invalid rp_id: empty or exceeds 253 characters".into());
    }
    if trimmed.chars().any(|c| {
        c.is_control() || c.is_whitespace() || matches!(c, '/' | '\\' | ':' | '?' | '#' | '@')
    }) {
        return Err(
            "invalid rp_id: must be a bare domain name without scheme, port, or path".into(),
        );
    }
    let normalized = trimmed.trim_end_matches('.').to_ascii_lowercase();
    if normalized.is_empty() || normalized.starts_with('.') {
        return Err("invalid rp_id: malformed domain".into());
    }
    if normalized.parse::<IpAddr>().is_ok() {
        return Err("invalid rp_id: IP address literals are not permitted".into());
    }
    for label in normalized.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(format!("invalid rp_id label in '{normalized}'"));
        }
    }
    if normalized != "localhost" {
        let Some(reg) = registrable_domain(&normalized) else {
            return Err(format!(
                "invalid rp_id '{normalized}': cannot be a bare TLD or public suffix"
            ));
        };
        if !(normalized == reg || normalized.ends_with(&format!(".{reg}"))) {
            return Err(format!(
                "invalid rp_id '{normalized}': must match or be a subdomain of a registrable domain"
            ));
        }
    }
    Ok(normalized)
}

/// Strictly validates that `rp_id` is authorized for the given WebAuthn caller `origin`
/// per WebAuthn Level 2/3 effective domain rules.
pub fn validate_rp_id_for_origin(raw_rp_id: &str, raw_origin: &str) -> Result<String, String> {
    let rp_id = validate_rp_id(raw_rp_id)?;
    let parsed = url::Url::parse(raw_origin.trim())
        .map_err(|_| "invalid WebAuthn caller origin URL".to_string())?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    let host = parsed
        .host_str()
        .ok_or_else(|| "WebAuthn origin missing host".to_string())?
        .trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_ascii_lowercase();

    if rp_id == "localhost" {
        if !(host == "localhost" || host.ends_with(".localhost")) {
            return Err("localhost rp_id does not match origin host".into());
        }
        if scheme != "https" && scheme != "http" {
            return Err("localhost origin must use http or https".into());
        }
        return Ok(rp_id);
    }

    if scheme != "https" {
        return Err("WebAuthn origins for non-localhost rp_id must use https://".into());
    }
    if host.parse::<IpAddr>().is_ok() {
        return Err("WebAuthn origin host cannot be an IP literal".into());
    }
    if !(host == rp_id || host.ends_with(&format!(".{rp_id}"))) {
        return Err(format!(
            "rp_id '{rp_id}' does not match caller origin host '{host}'"
        ));
    }
    if let Some(reg) = registrable_domain(&host) {
        if !(rp_id == reg || rp_id.ends_with(&format!(".{reg}"))) {
            return Err(format!(
                "rp_id '{rp_id}' is broader than registrable domain '{reg}'"
            ));
        }
    }
    Ok(rp_id)
}

/// Generates a fresh ES256 or EdDSA passkey keypair and seals the private key under `derived_key`
/// using `AES-256-GCM` with AAD `b"aether-vault:v4:passkey"`.
pub(crate) fn generate_passkey_entry(
    rp_id: &str,
    user_name: &str,
    user_handle: &str,
    algorithm: PasskeyAlgorithm,
    derived_key: &[u8; KEY_LEN],
) -> Result<VaultPasskeyEntry, String> {
    let clean_rp_id = validate_rp_id(rp_id)?;
    let clean_user_name = user_name.trim().to_string();
    if clean_user_name.is_empty() {
        return Err("passkey user_name cannot be empty".into());
    }
    let clean_user_handle = if user_handle.trim().is_empty() {
        let mut handle = [0u8; 32];
        OsRng.fill_bytes(&mut handle);
        B64URL.encode(handle)
    } else {
        user_handle.trim().to_string()
    };

    let mut cred_bytes = [0u8; 32];
    OsRng.fill_bytes(&mut cred_bytes);
    let credential_id = B64URL.encode(cred_bytes);

    let (public_key_b64, mut priv_bytes) = match algorithm {
        PasskeyAlgorithm::Es256 => {
            let signing_key = generate_p256_signing_key()?;
            let pub_point = signing_key.verifying_key().to_encoded_point(false);
            let pub_b64 = B64.encode(pub_point.as_bytes());
            let priv_vec = Zeroizing::new(signing_key.to_bytes().to_vec());
            (pub_b64, priv_vec)
        }
        PasskeyAlgorithm::EdDsa => {
            let mut seed = Zeroizing::new([0u8; 32]);
            OsRng.fill_bytes(&mut *seed);
            let signing_key = ed25519_dalek::SigningKey::from_bytes(&seed);
            let pub_b64 = B64.encode(signing_key.verifying_key().to_bytes());
            let priv_vec = Zeroizing::new(seed.to_vec());
            (pub_b64, priv_vec)
        }
    };

    let id = Uuid::new_v4().to_string();
    let aad = passkey_inner_aad(&id);
    let encrypted_private_key = encrypt_bytes_with_aad(&priv_bytes, derived_key, &aad)?;
    priv_bytes.zeroize();

    let now = now_millis();
    Ok(VaultPasskeyEntry {
        id,
        credential_id,
        rp_id: clean_rp_id,
        user_name: clean_user_name,
        user_handle: clean_user_handle,
        algorithm,
        sign_count: 0,
        created_at: now,
        last_used_at: None,
        public_key_b64,
        encrypted_private_key,
        aad_version: PASSKEY_AAD_VERSION_RECORD_BOUND,
    })
}

/// Re-encrypts a passkey's sealed private key material when rotating the vault master password.
pub(crate) fn reencrypt_passkey_private_key(
    entry: &mut VaultPasskeyEntry,
    old_key: &[u8; KEY_LEN],
    new_key: &[u8; KEY_LEN],
) -> Result<(), String> {
    let mut plain = decrypt_passkey_private_key_compat(
        &entry.encrypted_private_key,
        old_key,
        &entry.id,
        entry.aad_version,
    )?;
    let aad = passkey_inner_aad(&entry.id);
    let next_blob = encrypt_bytes_with_aad(&plain, new_key, &aad)?;
    plain.zeroize();
    entry.encrypted_private_key = next_blob;
    entry.aad_version = PASSKEY_AAD_VERSION_RECORD_BOUND;
    Ok(())
}

/// Builds WebAuthn `authenticatorData` and signs `authenticatorData || client_data_hash`
/// using the passkey's decrypted private key, returning `(PasskeyAssertion, next_sign_count)`.
pub(crate) fn sign_passkey_assertion_with_key(
    entry: &VaultPasskeyEntry,
    expected_rp_id: &str,
    client_data_hash: &[u8; 32],
    derived_key: &[u8; KEY_LEN],
) -> Result<(PasskeyAssertion, u32), String> {
    let clean_rp_id = validate_rp_id(expected_rp_id)?;
    if entry.rp_id != clean_rp_id {
        return Err(format!(
            "passkey rp_id mismatch: credential belongs to '{}', not '{}'",
            entry.rp_id, clean_rp_id
        ));
    }

    let next_sign_count = entry
        .sign_count
        .checked_add(1)
        .ok_or_else(|| "passkey sign_count overflow".to_string())?;

    let mut auth_data = Vec::with_capacity(37);
    let rp_hash: [u8; 32] = Sha256::digest(clean_rp_id.as_bytes()).into();
    auth_data.extend_from_slice(&rp_hash);
    auth_data.push(AUTH_DATA_FLAGS_UP_UV_BE_BS);
    auth_data.extend_from_slice(&next_sign_count.to_be_bytes());

    let mut signed_msg = Zeroizing::new(Vec::with_capacity(auth_data.len() + 32));
    signed_msg.extend_from_slice(&auth_data);
    signed_msg.extend_from_slice(client_data_hash);

    let mut priv_plain = decrypt_passkey_private_key_compat(
        &entry.encrypted_private_key,
        derived_key,
        &entry.id,
        entry.aad_version,
    )?;

    let signature = match entry.algorithm {
        PasskeyAlgorithm::Es256 => {
            let signing_key = p256::ecdsa::SigningKey::from_slice(&priv_plain)
                .map_err(|e| format!("invalid sealed ES256 private key: {e}"))?;
            let sig: p256::ecdsa::Signature = signing_key.sign(&signed_msg);
            sig.to_der().as_bytes().to_vec()
        }
        PasskeyAlgorithm::EdDsa => {
            let seed: [u8; 32] = priv_plain
                .as_slice()
                .try_into()
                .map_err(|_| "invalid sealed EdDSA private key length".to_string())?;
            let signing_key = ed25519_dalek::SigningKey::from_bytes(&seed);
            let sig: ed25519_dalek::Signature = signing_key.sign(&signed_msg);
            sig.to_bytes().to_vec()
        }
    };
    priv_plain.zeroize();

    Ok((
        PasskeyAssertion {
            credential_id: entry.credential_id.clone(),
            rp_id: clean_rp_id,
            user_handle: entry.user_handle.clone(),
            algorithm: entry.algorithm,
            authenticator_data: auth_data,
            client_data_hash: *client_data_hash,
            signature,
            sign_count: next_sign_count,
        },
        next_sign_count,
    ))
}

/// Cryptographically verifies a `PasskeyAssertion` against a base64-encoded public key.
pub fn verify_passkey_assertion(
    public_key_b64: &str,
    assertion: &PasskeyAssertion,
) -> Result<(), String> {
    if assertion.authenticator_data.len() < 37 {
        return Err("authenticatorData shorter than 37 bytes".into());
    }
    let expected_rp_hash: [u8; 32] = Sha256::digest(assertion.rp_id.as_bytes()).into();
    if assertion.authenticator_data[..32] != expected_rp_hash {
        return Err("authenticatorData rpIdHash mismatch".into());
    }

    let pub_bytes = B64
        .decode(public_key_b64.trim())
        .map_err(|e| format!("invalid base64 passkey public key: {e}"))?;

    let mut signed_msg = Vec::with_capacity(assertion.authenticator_data.len() + 32);
    signed_msg.extend_from_slice(&assertion.authenticator_data);
    signed_msg.extend_from_slice(&assertion.client_data_hash);

    match assertion.algorithm {
        PasskeyAlgorithm::Es256 => {
            let vk = p256::ecdsa::VerifyingKey::from_sec1_bytes(&pub_bytes)
                .map_err(|e| format!("invalid ES256 public key: {e}"))?;
            let sig = p256::ecdsa::Signature::from_der(&assertion.signature)
                .map_err(|e| format!("invalid DER ES256 signature: {e}"))?;
            vk.verify(&signed_msg, &sig)
                .map_err(|_| "ES256 assertion signature verification failed".to_string())
        }
        PasskeyAlgorithm::EdDsa => {
            let pk_arr: [u8; 32] = pub_bytes
                .as_slice()
                .try_into()
                .map_err(|_| "invalid EdDSA public key length".to_string())?;
            let vk = ed25519_dalek::VerifyingKey::from_bytes(&pk_arr)
                .map_err(|e| format!("invalid EdDSA public key: {e}"))?;
            let sig = ed25519_dalek::Signature::try_from(assertion.signature.as_slice())
                .map_err(|e| format!("invalid EdDSA signature: {e}"))?;
            vk.verify(&signed_msg, &sig)
                .map_err(|_| "EdDSA assertion signature verification failed".to_string())
        }
    }
}

pub(crate) fn zeroize_passkey(entry: &mut VaultPasskeyEntry) {
    entry.zeroize();
}

pub(crate) fn zeroize_passkeys_map(map: &mut HashMap<String, VaultPasskeyEntry>) {
    for (_, mut entry) in map.drain() {
        zeroize_passkey(&mut entry);
    }
}

fn generate_p256_signing_key() -> Result<p256::ecdsa::SigningKey, String> {
    let mut scalar = Zeroizing::new([0u8; 32]);
    for _ in 0..64 {
        OsRng.fill_bytes(&mut *scalar);
        if let Ok(sk) = p256::ecdsa::SigningKey::from_slice(&*scalar) {
            return Ok(sk);
        }
    }
    Err("failed to generate valid P-256 signing key".into())
}
