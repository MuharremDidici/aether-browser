//! Vault v4 Developer Secrets: SSH Signing Keys (`VaultSshKey`, record-bound AAD
//! `b"aether-vault:v4:ssh:{id}"` with legacy `b"aether-vault:v4:ssh"` only for `aad_version == 0`)
//! and workspace-scoped API/environment secrets (`VaultApiSecret`, record-bound AAD
//! `b"aether-vault:v4:api-secret:{id}"` with legacy `b"aether-vault:v4:api-secret"` only for `aad_version == 0`).

use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;

use base64::engine::general_purpose::{STANDARD as B64, STANDARD_NO_PAD as B64_NOPAD};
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

use crate::crypto::{decrypt_bytes_with_aad, encrypt_bytes_with_aad, EncryptedBlob, KEY_LEN};

/// Legacy static AES-256-GCM AAD for pre-record-ID-bound SSH private keys (`aad_version == 0`).
pub const SSH_KEY_AAD: &[u8] = b"aether-vault:v4:ssh";

/// Legacy static AES-256-GCM AAD for pre-record-ID-bound workspace API secrets (`aad_version == 0`).
pub const API_SECRET_AAD: &[u8] = b"aether-vault:v4:api-secret";

/// Inner AAD schema version indicating record-ID-bound AAD (never falls back to static AAD).
pub const INNER_AAD_VERSION_RECORD_BOUND: u8 = 2;

pub(crate) fn ssh_key_inner_aad(id: &str) -> Vec<u8> {
    format!("aether-vault:v4:ssh:{id}").into_bytes()
}

pub(crate) fn api_secret_inner_aad(id: &str) -> Vec<u8> {
    format!("aether-vault:v4:api-secret:{id}").into_bytes()
}

fn decrypt_ssh_private_key_compat(
    blob: &EncryptedBlob,
    derived_key: &[u8; KEY_LEN],
    id: &str,
    aad_version: u8,
) -> Result<Zeroizing<Vec<u8>>, String> {
    let scoped_aad = ssh_key_inner_aad(id);
    if let Ok(pt) = decrypt_bytes_with_aad(blob, derived_key, &scoped_aad) {
        return Ok(Zeroizing::new(pt));
    }
    if aad_version != 0 {
        return Err("SSH private key failed record-bound AAD authentication".to_string());
    }
    // Backward-compatible fallback strictly for legacy aad_version == 0 records.
    decrypt_bytes_with_aad(blob, derived_key, SSH_KEY_AAD).map(Zeroizing::new)
}

fn decrypt_api_secret_compat(
    blob: &EncryptedBlob,
    derived_key: &[u8; KEY_LEN],
    id: &str,
    aad_version: u8,
) -> Result<Zeroizing<Vec<u8>>, String> {
    let scoped_aad = api_secret_inner_aad(id);
    if let Ok(pt) = decrypt_bytes_with_aad(blob, derived_key, &scoped_aad) {
        return Ok(Zeroizing::new(pt));
    }
    if aad_version != 0 {
        return Err("API secret failed record-bound AAD authentication".to_string());
    }
    // Backward-compatible fallback strictly for legacy aad_version == 0 records.
    decrypt_bytes_with_aad(blob, derived_key, API_SECRET_AAD).map(Zeroizing::new)
}

/// Supported SSH signing key algorithms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SshKeyAlgorithm {
    #[serde(rename = "ssh-ed25519")]
    Ed25519,
    #[serde(rename = "ecdsa-sha2-nistp256")]
    EcdsaP256,
}

impl SshKeyAlgorithm {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Ed25519 => "ssh-ed25519",
            Self::EcdsaP256 => "ecdsa-sha2-nistp256",
        }
    }
}

impl fmt::Display for SshKeyAlgorithm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SshKeyAlgorithm {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "ssh-ed25519" | "ed25519" => Ok(Self::Ed25519),
            "ecdsa-sha2-nistp256" | "nistp256" | "p256" | "ecdsa-p256" => Ok(Self::EcdsaP256),
            other => Err(format!("unsupported SSH key algorithm '{other}'")),
        }
    }
}

/// Encrypted SSH signing key stored in Aether Vault v4.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultSshKey {
    pub id: String,
    pub label: String,
    pub algorithm: SshKeyAlgorithm,
    pub public_key_openssh: String,
    pub fingerprint_sha256: String,
    pub comment: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_scope: Option<String>,
    /// Private key scalar/seed encrypted under `AES-256-GCM` with record-bound AAD.
    pub encrypted_private_key: EncryptedBlob,
    /// Inner AAD version (`0` = legacy static `SSH_KEY_AAD`, `2` = record-ID-bound AAD).
    #[serde(default)]
    pub aad_version: u8,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<u64>,
}

impl Zeroize for VaultSshKey {
    fn zeroize(&mut self) {
        self.id.zeroize();
        self.label.zeroize();
        self.public_key_openssh.zeroize();
        self.fingerprint_sha256.zeroize();
        self.comment.zeroize();
        if let Some(ref mut ws) = self.workspace_scope {
            ws.zeroize();
        }
        self.encrypted_private_key.zeroize();
        self.aad_version = 0;
        self.created_at = 0;
        self.updated_at = 0;
        self.last_used_at = None;
    }
}

/// Non-secret summary of a stored SSH key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultSshKeySummary {
    pub id: String,
    pub label: String,
    pub algorithm: SshKeyAlgorithm,
    pub public_key_openssh: String,
    pub fingerprint_sha256: String,
    pub comment: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_scope: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<u64>,
}

impl From<&VaultSshKey> for VaultSshKeySummary {
    fn from(k: &VaultSshKey) -> Self {
        Self {
            id: k.id.clone(),
            label: k.label.clone(),
            algorithm: k.algorithm,
            public_key_openssh: k.public_key_openssh.clone(),
            fingerprint_sha256: k.fingerprint_sha256.clone(),
            comment: k.comment.clone(),
            workspace_scope: k.workspace_scope.clone(),
            created_at: k.created_at,
            updated_at: k.updated_at,
            last_used_at: k.last_used_at,
        }
    }
}

/// Signed SSH signature payload returned by `sign_ssh_challenge`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshSignature {
    pub key_id: String,
    pub algorithm: SshKeyAlgorithm,
    pub fingerprint_sha256: String,
    /// Raw signature bytes (`64` bytes for `ssh-ed25519`; `64`-byte `(r || s)` or DER? Wait: raw 64-byte `(r || s)` for `ecdsa-sha2-nistp256`).
    pub signature: Vec<u8>,
}

/// Workspace-scoped API key / `.env` developer secret stored in Aether Vault v4.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultApiSecret {
    pub id: String,
    pub workspace_id: String,
    pub name: String,
    pub service: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_var_name: Option<String>,
    /// Secret value encrypted under `AES-256-GCM` with record-bound AAD.
    pub encrypted_value: EncryptedBlob,
    /// Inner AAD version (`0` = legacy static `API_SECRET_AAD`, `2` = record-ID-bound AAD).
    #[serde(default)]
    pub aad_version: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<u64>,
}

impl Zeroize for VaultApiSecret {
    fn zeroize(&mut self) {
        self.id.zeroize();
        self.workspace_id.zeroize();
        self.name.zeroize();
        self.service.zeroize();
        if let Some(ref mut env_name) = self.env_var_name {
            env_name.zeroize();
        }
        self.encrypted_value.zeroize();
        self.aad_version = 0;
        if let Some(ref mut notes) = self.notes {
            notes.zeroize();
        }
        self.created_at = 0;
        self.updated_at = 0;
        self.last_used_at = None;
    }
}

/// Non-secret summary of a workspace-scoped API secret (never contains secret plaintext/ciphertext).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultApiSecretSummary {
    pub id: String,
    pub workspace_id: String,
    pub name: String,
    pub service: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_var_name: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<u64>,
}

impl From<&VaultApiSecret> for VaultApiSecretSummary {
    fn from(s: &VaultApiSecret) -> Self {
        Self {
            id: s.id.clone(),
            workspace_id: s.workspace_id.clone(),
            name: s.name.clone(),
            service: s.service.clone(),
            env_var_name: s.env_var_name.clone(),
            created_at: s.created_at,
            updated_at: s.updated_at,
            last_used_at: s.last_used_at,
        }
    }
}

pub(crate) fn normalize_workspace_scope(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err("workspace_id must be between 1 and 64 characters".into());
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err("workspace_id contains invalid characters".into());
    }
    Ok(trimmed.to_ascii_lowercase())
}

fn push_ssh_string(buf: &mut Vec<u8>, bytes: &[u8]) {
    buf.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    buf.extend_from_slice(bytes);
}

fn format_openssh_public_key(alg: &str, wire_blob: &[u8], comment: &str) -> (String, String) {
    let digest: [u8; 32] = Sha256::digest(wire_blob).into();
    let fp = format!("SHA256:{}", B64_NOPAD.encode(digest));
    let key_b64 = B64.encode(wire_blob);
    let line = if comment.is_empty() {
        format!("{alg} {key_b64}")
    } else {
        format!("{alg} {key_b64} {comment}")
    };
    (line, fp)
}

fn parse_openssh_public_key_wire(openssh_line: &str) -> Result<(String, Vec<u8>), String> {
    let mut parts = openssh_line.split_whitespace();
    let alg = parts
        .next()
        .ok_or_else(|| "missing SSH key algorithm".to_string())?;
    let b64 = parts
        .next()
        .ok_or_else(|| "missing SSH key blob".to_string())?;
    let wire = B64
        .decode(b64)
        .map_err(|e| format!("invalid base64 SSH public key: {e}"))?;
    Ok((alg.to_string(), wire))
}

pub(crate) fn read_ssh_string(wire: &[u8], pos: &mut usize) -> Result<Vec<u8>, String> {
    if *pos + 4 > wire.len() {
        return Err("truncated SSH wire string length".into());
    }
    let len =
        u32::from_be_bytes([wire[*pos], wire[*pos + 1], wire[*pos + 2], wire[*pos + 3]]) as usize;
    *pos += 4;
    if *pos + len > wire.len() {
        return Err("truncated SSH wire string payload".into());
    }
    let slice = wire[*pos..*pos + len].to_vec();
    *pos += len;
    Ok(slice)
}

fn read_ssh_u32(wire: &[u8], pos: &mut usize) -> Result<u32, String> {
    if *pos + 4 > wire.len() {
        return Err("truncated SSH wire u32".into());
    }
    let val = u32::from_be_bytes([wire[*pos], wire[*pos + 1], wire[*pos + 2], wire[*pos + 3]]);
    *pos += 4;
    Ok(val)
}

fn parse_mpint_fixed32(bytes: &[u8]) -> Result<Zeroizing<[u8; 32]>, String> {
    let trimmed = if bytes.first() == Some(&0) {
        &bytes[1..]
    } else {
        bytes
    };
    if trimmed.is_empty() || trimmed.len() > 32 {
        return Err("invalid P-256 private scalar length".into());
    }
    let mut out = Zeroizing::new([0u8; 32]);
    let start = 32 - trimmed.len();
    out[start..].copy_from_slice(trimmed);
    Ok(out)
}

fn decode_hex_bytes(input: &str) -> Option<Zeroizing<Vec<u8>>> {
    let clean = input.trim();
    if clean.is_empty()
        || !clean.len().is_multiple_of(2)
        || !clean.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let mut out = Zeroizing::new(Vec::with_capacity(clean.len() / 2));
    for chunk in clean.as_bytes().as_chunks::<2>().0 {
        let pair = std::str::from_utf8(chunk).ok()?;
        out.push(u8::from_str_radix(pair, 16).ok()?);
    }
    Some(out)
}

fn parse_openssh_private_key_pem(
    pem: &str,
) -> Result<(SshKeyAlgorithm, Zeroizing<Vec<u8>>, String), String> {
    const BEGIN: &str = "-----BEGIN OPENSSH PRIVATE KEY-----";
    const END: &str = "-----END OPENSSH PRIVATE KEY-----";
    let start_idx = pem
        .find(BEGIN)
        .ok_or_else(|| "missing OPENSSH PRIVATE KEY header".to_string())?;
    let body_start = start_idx + BEGIN.len();
    let end_idx = pem[body_start..]
        .find(END)
        .map(|off| body_start + off)
        .ok_or_else(|| "missing OPENSSH PRIVATE KEY footer".to_string())?;
    let b64: Zeroizing<String> = Zeroizing::new(
        pem[body_start..end_idx]
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect(),
    );
    let wire = Zeroizing::new(
        B64.decode(b64.as_str())
            .map_err(|e| format!("invalid base64 in OpenSSH private key: {e}"))?,
    );
    const MAGIC: &[u8] = b"openssh-key-v1\0";
    if wire.len() < MAGIC.len() || &wire[..MAGIC.len()] != MAGIC {
        return Err("invalid openssh-key-v1 magic header".into());
    }
    let mut pos = MAGIC.len();
    let cipher = read_ssh_string(&wire, &mut pos)?;
    let kdf = read_ssh_string(&wire, &mut pos)?;
    let _kdf_opts = read_ssh_string(&wire, &mut pos)?;
    if cipher != b"none" || kdf != b"none" {
        return Err(
            "encrypted OpenSSH private keys are not supported; decrypt locally before importing"
                .into(),
        );
    }
    let key_count = read_ssh_u32(&wire, &mut pos)?;
    if key_count != 1 {
        return Err(format!(
            "OpenSSH key file must contain exactly 1 key (found {key_count})"
        ));
    }
    let _pub_blob = read_ssh_string(&wire, &mut pos)?;
    let priv_section = Zeroizing::new(read_ssh_string(&wire, &mut pos)?);
    let mut ppos = 0usize;
    let check1 = read_ssh_u32(&priv_section, &mut ppos)?;
    let check2 = read_ssh_u32(&priv_section, &mut ppos)?;
    if check1 != check2 {
        return Err("corrupted OpenSSH private key check bytes".into());
    }
    let alg_bytes = read_ssh_string(&priv_section, &mut ppos)?;
    match alg_bytes.as_slice() {
        b"ssh-ed25519" => {
            let pub_bytes = read_ssh_string(&priv_section, &mut ppos)?;
            let priv_bytes = Zeroizing::new(read_ssh_string(&priv_section, &mut ppos)?);
            let comment_bytes = read_ssh_string(&priv_section, &mut ppos)?;
            if pub_bytes.len() != 32 || priv_bytes.len() != 64 {
                return Err("invalid Ed25519 key material length in OpenSSH file".into());
            }
            let mut seed = Zeroizing::new([0u8; 32]);
            seed.copy_from_slice(&priv_bytes[..32]);
            let sk = ed25519_dalek::SigningKey::from_bytes(&seed);
            if sk.verifying_key().to_bytes().as_slice() != pub_bytes.as_slice()
                || &priv_bytes[32..] != pub_bytes.as_slice()
            {
                return Err("Ed25519 private key does not match embedded public key".into());
            }
            let comment = String::from_utf8_lossy(&comment_bytes)
                .chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                .trim()
                .to_string();
            Ok((
                SshKeyAlgorithm::Ed25519,
                Zeroizing::new(seed.to_vec()),
                comment,
            ))
        }
        b"ecdsa-sha2-nistp256" => {
            let curve = read_ssh_string(&priv_section, &mut ppos)?;
            if curve != b"nistp256" {
                return Err("unsupported ECDSA curve (expected nistp256)".into());
            }
            let pub_sec1 = read_ssh_string(&priv_section, &mut ppos)?;
            let priv_mpint = Zeroizing::new(read_ssh_string(&priv_section, &mut ppos)?);
            let comment_bytes = read_ssh_string(&priv_section, &mut ppos)?;
            let scalar = parse_mpint_fixed32(&priv_mpint)?;
            let sk = p256::ecdsa::SigningKey::from_slice(&*scalar)
                .map_err(|e| format!("invalid P-256 private scalar: {e}"))?;
            let derived_sec1 = sk.verifying_key().to_encoded_point(false);
            if derived_sec1.as_bytes() != pub_sec1.as_slice() {
                return Err("P-256 private scalar does not match embedded public key".into());
            }
            let comment = String::from_utf8_lossy(&comment_bytes)
                .chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                .trim()
                .to_string();
            Ok((
                SshKeyAlgorithm::EcdsaP256,
                Zeroizing::new(scalar.to_vec()),
                comment,
            ))
        }
        other => Err(format!(
            "unsupported OpenSSH key algorithm '{}'",
            String::from_utf8_lossy(other)
        )),
    }
}

fn build_ssh_entry_from_private_bytes(
    label: &str,
    algorithm: SshKeyAlgorithm,
    mut priv_bytes: Zeroizing<Vec<u8>>,
    comment: &str,
    workspace_scope: Option<&str>,
    derived_key: &[u8; KEY_LEN],
) -> Result<VaultSshKey, String> {
    let clean_label = label.trim().to_string();
    if clean_label.is_empty() {
        return Err("SSH key label cannot be empty".into());
    }
    let clean_comment = comment
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string();
    let clean_scope = match workspace_scope {
        Some(ws) if !ws.trim().is_empty() => Some(normalize_workspace_scope(ws)?),
        _ => None,
    };

    let wire_blob = match algorithm {
        SshKeyAlgorithm::Ed25519 => {
            let seed: [u8; 32] = priv_bytes
                .as_slice()
                .try_into()
                .map_err(|_| "Ed25519 private seed must be 32 bytes".to_string())?;
            let sk = ed25519_dalek::SigningKey::from_bytes(&seed);
            let vk_bytes = sk.verifying_key().to_bytes();
            let mut wire = Vec::with_capacity(51);
            push_ssh_string(&mut wire, b"ssh-ed25519");
            push_ssh_string(&mut wire, &vk_bytes);
            wire
        }
        SshKeyAlgorithm::EcdsaP256 => {
            let sk = p256::ecdsa::SigningKey::from_slice(&priv_bytes)
                .map_err(|e| format!("invalid P-256 private scalar: {e}"))?;
            let pub_point = sk.verifying_key().to_encoded_point(false);
            let mut wire = Vec::with_capacity(104);
            push_ssh_string(&mut wire, b"ecdsa-sha2-nistp256");
            push_ssh_string(&mut wire, b"nistp256");
            push_ssh_string(&mut wire, pub_point.as_bytes());
            wire
        }
    };

    let id = Uuid::new_v4().to_string();
    let (public_key_openssh, fingerprint_sha256) =
        format_openssh_public_key(algorithm.as_str(), &wire_blob, &clean_comment);
    let aad = ssh_key_inner_aad(&id);
    let encrypted_private_key = encrypt_bytes_with_aad(&priv_bytes, derived_key, &aad)?;
    priv_bytes.zeroize();

    let now = now_millis();
    Ok(VaultSshKey {
        id,
        label: clean_label,
        algorithm,
        public_key_openssh,
        fingerprint_sha256,
        comment: clean_comment,
        workspace_scope: clean_scope,
        encrypted_private_key,
        aad_version: INNER_AAD_VERSION_RECORD_BOUND,
        created_at: now,
        updated_at: now,
        last_used_at: None,
    })
}

/// Imports an unencrypted OpenSSH private key (`ssh-ed25519` or `ecdsa-sha2-nistp256`) or raw
/// 32-byte base64/hex private key seed/scalar, sealing it with `SSH_KEY_AAD`.
pub(crate) fn import_ssh_key_entry(
    label: &str,
    private_key_material: &str,
    algorithm_hint: Option<SshKeyAlgorithm>,
    comment_override: &str,
    workspace_scope: Option<&str>,
    derived_key: &[u8; KEY_LEN],
) -> Result<VaultSshKey, String> {
    let trimmed = private_key_material.trim();
    if trimmed.is_empty() {
        return Err("SSH private key material cannot be empty".into());
    }
    if trimmed.contains("BEGIN OPENSSH PRIVATE KEY") {
        let (detected_alg, priv_bytes, embedded_comment) = parse_openssh_private_key_pem(trimmed)?;
        if let Some(hint) = algorithm_hint {
            if hint != detected_alg {
                return Err(format!(
                    "OpenSSH key algorithm '{}' does not match requested '{}'",
                    detected_alg, hint
                ));
            }
        }
        let comment = if comment_override.trim().is_empty() {
            embedded_comment
        } else {
            comment_override.to_string()
        };
        return build_ssh_entry_from_private_bytes(
            label,
            detected_alg,
            priv_bytes,
            &comment,
            workspace_scope,
            derived_key,
        );
    }

    let alg = algorithm_hint.unwrap_or(SshKeyAlgorithm::Ed25519);
    let raw = if let Some(hex_bytes) = decode_hex_bytes(trimmed) {
        hex_bytes
    } else {
        Zeroizing::new(B64.decode(trimmed).map_err(|e| {
            format!("invalid SSH private key encoding (expected OpenSSH PEM, hex, or base64): {e}")
        })?)
    };
    if raw.len() != 32 {
        return Err(format!(
            "raw SSH private key must be 32 bytes (got {})",
            raw.len()
        ));
    }
    build_ssh_entry_from_private_bytes(
        label,
        alg,
        raw,
        comment_override,
        workspace_scope,
        derived_key,
    )
}

pub(crate) fn generate_ssh_key_entry(
    label: &str,
    algorithm: SshKeyAlgorithm,
    comment: &str,
    workspace_scope: Option<&str>,
    derived_key: &[u8; KEY_LEN],
) -> Result<VaultSshKey, String> {
    let clean_label = label.trim().to_string();
    if clean_label.is_empty() {
        return Err("SSH key label cannot be empty".into());
    }
    let clean_comment = comment
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string();
    let clean_scope = match workspace_scope {
        Some(ws) if !ws.trim().is_empty() => Some(normalize_workspace_scope(ws)?),
        _ => None,
    };

    let (wire_blob, mut priv_bytes) = match algorithm {
        SshKeyAlgorithm::Ed25519 => {
            let mut seed = Zeroizing::new([0u8; 32]);
            OsRng.fill_bytes(&mut *seed);
            let sk = ed25519_dalek::SigningKey::from_bytes(&seed);
            let vk_bytes = sk.verifying_key().to_bytes();

            let mut wire = Vec::with_capacity(51);
            push_ssh_string(&mut wire, b"ssh-ed25519");
            push_ssh_string(&mut wire, &vk_bytes);
            (wire, Zeroizing::new(seed.to_vec()))
        }
        SshKeyAlgorithm::EcdsaP256 => {
            let mut scalar = Zeroizing::new([0u8; 32]);
            let mut signing_key = None;
            for _ in 0..64 {
                OsRng.fill_bytes(&mut *scalar);
                if let Ok(sk) = p256::ecdsa::SigningKey::from_slice(&*scalar) {
                    signing_key = Some(sk);
                    break;
                }
            }
            let sk = signing_key.ok_or_else(|| "failed to generate P-256 SSH key".to_string())?;
            let pub_point = sk.verifying_key().to_encoded_point(false);

            let mut wire = Vec::with_capacity(104);
            push_ssh_string(&mut wire, b"ecdsa-sha2-nistp256");
            push_ssh_string(&mut wire, b"nistp256");
            push_ssh_string(&mut wire, pub_point.as_bytes());
            let priv_vec = Zeroizing::new(sk.to_bytes().to_vec());
            (wire, priv_vec)
        }
    };

    let id = Uuid::new_v4().to_string();
    let (public_key_openssh, fingerprint_sha256) =
        format_openssh_public_key(algorithm.as_str(), &wire_blob, &clean_comment);
    let aad = ssh_key_inner_aad(&id);
    let encrypted_private_key = encrypt_bytes_with_aad(&priv_bytes, derived_key, &aad)?;
    priv_bytes.zeroize();

    let now = now_millis();
    Ok(VaultSshKey {
        id,
        label: clean_label,
        algorithm,
        public_key_openssh,
        fingerprint_sha256,
        comment: clean_comment,
        workspace_scope: clean_scope,
        encrypted_private_key,
        aad_version: INNER_AAD_VERSION_RECORD_BOUND,
        created_at: now,
        updated_at: now,
        last_used_at: None,
    })
}

pub(crate) fn reencrypt_ssh_private_key(
    key_entry: &mut VaultSshKey,
    old_key: &[u8; KEY_LEN],
    new_key: &[u8; KEY_LEN],
) -> Result<(), String> {
    let mut plain = decrypt_ssh_private_key_compat(
        &key_entry.encrypted_private_key,
        old_key,
        &key_entry.id,
        key_entry.aad_version,
    )?;
    let aad = ssh_key_inner_aad(&key_entry.id);
    let next_blob = encrypt_bytes_with_aad(&plain, new_key, &aad)?;
    plain.zeroize();
    key_entry.encrypted_private_key = next_blob;
    key_entry.aad_version = INNER_AAD_VERSION_RECORD_BOUND;
    Ok(())
}

pub(crate) fn sign_ssh_with_key(
    key_entry: &VaultSshKey,
    data: &[u8],
    derived_key: &[u8; KEY_LEN],
) -> Result<SshSignature, String> {
    let mut priv_plain = decrypt_ssh_private_key_compat(
        &key_entry.encrypted_private_key,
        derived_key,
        &key_entry.id,
        key_entry.aad_version,
    )?;

    let sig_bytes = match key_entry.algorithm {
        SshKeyAlgorithm::Ed25519 => {
            let seed: [u8; 32] = priv_plain
                .as_slice()
                .try_into()
                .map_err(|_| "invalid sealed Ed25519 SSH key length".to_string())?;
            let sk = ed25519_dalek::SigningKey::from_bytes(&seed);
            let sig: ed25519_dalek::Signature = sk.sign(data);
            sig.to_bytes().to_vec()
        }
        SshKeyAlgorithm::EcdsaP256 => {
            let sk = p256::ecdsa::SigningKey::from_slice(&priv_plain)
                .map_err(|e| format!("invalid sealed P-256 SSH key: {e}"))?;
            let sig: p256::ecdsa::Signature = sk.sign(data);
            sig.to_bytes().to_vec()
        }
    };
    priv_plain.zeroize();

    Ok(SshSignature {
        key_id: key_entry.id.clone(),
        algorithm: key_entry.algorithm,
        fingerprint_sha256: key_entry.fingerprint_sha256.clone(),
        signature: sig_bytes,
    })
}

/// Verifies an `SshSignature` against an OpenSSH public key line.
pub fn verify_ssh_signature(
    public_key_openssh: &str,
    data: &[u8],
    sig: &SshSignature,
) -> Result<(), String> {
    let (alg_str, wire) = parse_openssh_public_key_wire(public_key_openssh)?;
    if alg_str != sig.algorithm.as_str() {
        return Err("SSH public key algorithm mismatch".into());
    }
    let mut pos = 0usize;
    let wire_alg = read_ssh_string(&wire, &mut pos)?;
    if wire_alg != alg_str.as_bytes() {
        return Err("SSH wire key header algorithm mismatch".into());
    }

    match sig.algorithm {
        SshKeyAlgorithm::Ed25519 => {
            let pk_bytes = read_ssh_string(&wire, &mut pos)?;
            let pk_arr: [u8; 32] = pk_bytes
                .as_slice()
                .try_into()
                .map_err(|_| "invalid Ed25519 SSH public key length".to_string())?;
            let vk = ed25519_dalek::VerifyingKey::from_bytes(&pk_arr)
                .map_err(|e| format!("invalid Ed25519 SSH public key: {e}"))?;
            let ed_sig = ed25519_dalek::Signature::try_from(sig.signature.as_slice())
                .map_err(|e| format!("invalid Ed25519 SSH signature: {e}"))?;
            vk.verify(data, &ed_sig)
                .map_err(|_| "Ed25519 SSH signature verification failed".to_string())
        }
        SshKeyAlgorithm::EcdsaP256 => {
            let curve = read_ssh_string(&wire, &mut pos)?;
            if curve != b"nistp256" {
                return Err("unexpected ECDSA curve in SSH public key".into());
            }
            let sec1_bytes = read_ssh_string(&wire, &mut pos)?;
            let vk = p256::ecdsa::VerifyingKey::from_sec1_bytes(&sec1_bytes)
                .map_err(|e| format!("invalid P-256 SSH public key: {e}"))?;
            let p256_sig = p256::ecdsa::Signature::from_slice(&sig.signature)
                .map_err(|e| format!("invalid P-256 SSH signature: {e}"))?;
            vk.verify(data, &p256_sig)
                .map_err(|_| "P-256 SSH signature verification failed".to_string())
        }
    }
}

pub(crate) struct ApiSecretInput<'a> {
    pub(crate) id: Option<&'a str>,
    pub(crate) workspace_id: &'a str,
    pub(crate) name: &'a str,
    pub(crate) service: &'a str,
    pub(crate) env_var_name: Option<&'a str>,
    pub(crate) secret_value: &'a str,
    pub(crate) notes: Option<&'a str>,
    pub(crate) existing_created_at: Option<u64>,
}

pub(crate) fn build_api_secret_entry(
    input: ApiSecretInput<'_>,
    derived_key: &[u8; KEY_LEN],
) -> Result<VaultApiSecret, String> {
    let clean_ws = normalize_workspace_scope(input.workspace_id)?;
    let clean_name = input.name.trim().to_string();
    if clean_name.is_empty() {
        return Err("API secret name cannot be empty".into());
    }
    if input.secret_value.is_empty() {
        return Err("API secret value cannot be empty".into());
    }
    let clean_service = input.service.trim().to_string();
    let clean_env = input
        .env_var_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let starts_valid = s
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_');
            if !starts_valid || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                return Err(
                    "env_var_name must start with ASCII letter or '_' and contain only ASCII alphanumeric characters or '_'"
                        .to_string(),
                );
            }
            Ok(s.to_string())
        })
        .transpose()?;

    let id = input
        .id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let aad = api_secret_inner_aad(&id);
    let encrypted_value = encrypt_bytes_with_aad(input.secret_value.as_bytes(), derived_key, &aad)?;
    let now = now_millis();

    Ok(VaultApiSecret {
        id,
        workspace_id: clean_ws,
        name: clean_name,
        service: clean_service,
        env_var_name: clean_env,
        encrypted_value,
        aad_version: INNER_AAD_VERSION_RECORD_BOUND,
        notes: input
            .notes
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty()),
        created_at: input.existing_created_at.unwrap_or(now),
        updated_at: now,
        last_used_at: None,
    })
}

pub(crate) fn decrypt_api_secret_with_key(
    secret: &VaultApiSecret,
    expected_workspace_id: &str,
    derived_key: &[u8; KEY_LEN],
) -> Result<Zeroizing<String>, String> {
    let clean_ws = normalize_workspace_scope(expected_workspace_id)?;
    if secret.workspace_id != clean_ws {
        return Err(format!(
            "API secret '{}' is scoped to workspace '{}', not '{}'",
            secret.name, secret.workspace_id, clean_ws
        ));
    }
    let mut plain_bytes = decrypt_api_secret_compat(
        &secret.encrypted_value,
        derived_key,
        &secret.id,
        secret.aad_version,
    )?;
    let text = String::from_utf8(std::mem::take(&mut *plain_bytes))
        .map_err(|_| "API secret payload is not valid UTF-8".to_string())?;
    Ok(Zeroizing::new(text))
}

pub(crate) fn reencrypt_api_secret_value(
    secret: &mut VaultApiSecret,
    old_key: &[u8; KEY_LEN],
    new_key: &[u8; KEY_LEN],
) -> Result<(), String> {
    let mut plain = decrypt_api_secret_compat(
        &secret.encrypted_value,
        old_key,
        &secret.id,
        secret.aad_version,
    )?;
    let aad = api_secret_inner_aad(&secret.id);
    let next_blob = encrypt_bytes_with_aad(&plain, new_key, &aad)?;
    plain.zeroize();
    secret.encrypted_value = next_blob;
    secret.aad_version = INNER_AAD_VERSION_RECORD_BOUND;
    Ok(())
}

pub(crate) fn zeroize_ssh_key(k: &mut VaultSshKey) {
    k.zeroize();
}

pub(crate) fn zeroize_ssh_keys_map(map: &mut HashMap<String, VaultSshKey>) {
    for (_, mut k) in map.drain() {
        zeroize_ssh_key(&mut k);
    }
}

pub(crate) fn zeroize_api_secret(s: &mut VaultApiSecret) {
    s.zeroize();
}

pub(crate) fn zeroize_api_secrets_map(map: &mut HashMap<String, VaultApiSecret>) {
    for (_, mut s) in map.drain() {
        zeroize_api_secret(&mut s);
    }
}
