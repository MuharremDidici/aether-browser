//! Chrome Web Store (CWS), CRX2/CRX3 parsing & publisher-key pinning,
//! bounded ZIP extraction, 6-hour `update_url` planner, `chrome.action` /
//! `chrome.sidePanel` / `chrome.tabs` bridges, and explicit opt-in MV2 policy.

use aether_engine_api::{
    ContainerId, ContainerSpec, EngineError, ExtensionSurfaceSpec, InstalledEngineExtension,
};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use ed25519_dalek::{Signature as Ed25519Signature, VerifyingKey as Ed25519VerifyingKey};
use flate2::read::DeflateDecoder;
use flate2::Crc;
use rsa::pkcs1::DecodeRsaPublicKey;
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Sign, RsaPublicKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use url::Url;

/// Maximum cumulative uncompressed size allowed for a single extension archive (64 MB).
pub const MAX_EXTENSION_UNCOMPRESSED_BYTES: usize = 64 * 1024 * 1024;

/// Maximum number of entries allowed inside a single extension archive.
pub const MAX_EXTENSION_FILES: usize = 2_048;

/// Default interval between extension `update_url` checks (6 hours).
pub const DEFAULT_UPDATE_CHECK_INTERVAL_SECS: u64 = 6 * 3600;

/// CWS CRX3 download endpoint.
pub const CWS_CRX_UPDATE_ENDPOINT: &str = "https://clients2.google.com/service/update2/crx";

/// Default `chrome.action` popup latency budget (ms) with `extension-views-excluded` fix.
pub const ACTION_POPUP_LATENCY_BUDGET_MS: u32 = 35;

/// Errors produced by CWS/CRX3/extension bridge operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CwsError {
    /// Invalid 32-char `a..p` Chromium extension ID or store URL.
    InvalidExtensionId(String),
    /// Invalid CWS or update URL parameters.
    InvalidUrl(String),
    /// Malformed CRX2/CRX3 header or ZIP archive.
    InvalidArchive(String),
    /// Signature verification or publisher-key pinning failed.
    SignatureVerificationFailed(String),
    /// Manifest JSON failed parsing or policy validation.
    InvalidManifest(String),
    /// Manifest V2 rejected because opt-in toggle is disabled.
    Mv2Disabled(String),
    /// Cross-container `strict_isolation` or private-space boundary violation.
    IsolationViolation(String),
    /// Extension or surface not found.
    NotFound(String),
    /// Filesystem I/O failure.
    Io(String),
}

impl fmt::Display for CwsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidExtensionId(msg) => write!(f, "invalid extension id: {msg}"),
            Self::InvalidUrl(msg) => write!(f, "invalid CWS/update url: {msg}"),
            Self::InvalidArchive(msg) => write!(f, "invalid extension archive: {msg}"),
            Self::SignatureVerificationFailed(msg) => {
                write!(f, "publisher signature/pinning verification failed: {msg}")
            }
            Self::InvalidManifest(msg) => write!(f, "invalid manifest.json: {msg}"),
            Self::Mv2Disabled(msg) => write!(f, "MV2 extension blocked: {msg}"),
            Self::IsolationViolation(msg) => write!(f, "extension isolation violation: {msg}"),
            Self::NotFound(msg) => write!(f, "extension resource not found: {msg}"),
            Self::Io(msg) => write!(f, "extension I/O error: {msg}"),
        }
    }
}

impl std::error::Error for CwsError {}

impl From<CwsError> for EngineError {
    fn from(err: CwsError) -> Self {
        match err {
            CwsError::Mv2Disabled(msg) => EngineError::Unsupported(msg),
            CwsError::InvalidExtensionId(msg) | CwsError::InvalidUrl(msg) => {
                EngineError::InvalidSpec(msg)
            }
            other => EngineError::ExtensionError(other.to_string()),
        }
    }
}

/// Validates that `id` is a 32-character Chromium extension ID (`'a'..='p'`).
pub fn is_valid_chromium_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

/// Converts a raw 16-byte slice into a 32-character Chromium `a..p` extension ID.
pub fn chromium_id_from_raw_bytes(bytes16: &[u8]) -> Option<String> {
    if bytes16.len() < 16 {
        return None;
    }
    let mut out = String::with_capacity(32);
    for &b in &bytes16[..16] {
        out.push((b'a' + (b >> 4)) as char);
        out.push((b'a' + (b & 0x0f)) as char);
    }
    Some(out)
}

/// Computes Chromium's deterministic 32-char `a..p` ID from a DER SubjectPublicKeyInfo slice.
pub fn chromium_id_from_public_key(der_public_key: &[u8]) -> Option<String> {
    if der_public_key.is_empty() {
        return None;
    }
    let digest = Sha256::digest(der_public_key);
    chromium_id_from_raw_bytes(&digest[..16])
}

/// Decodes a base64 `manifest.json` `"key"` field and derives its 32-char Chromium ID.
pub fn chromium_id_from_manifest_key(key_b64: &str) -> Option<String> {
    let cleaned: String = key_b64
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    let der = B64.decode(cleaned).ok()?;
    chromium_id_from_public_key(&der)
}

/// Extracts a 32-character Chromium extension ID from a Chrome Web Store item URL.
///
/// Supports `https://chromewebstore.google.com/detail/<slug>/<id>` and legacy
/// `https://chrome.google.com/webstore/detail/<slug>/<id>`.
pub fn extract_cws_id_from_store_url(store_url: &str) -> Result<String, CwsError> {
    let parsed = Url::parse(store_url.trim())
        .map_err(|e| CwsError::InvalidUrl(format!("malformed store URL '{store_url}': {e}")))?;
    if parsed.scheme() != "https" {
        return Err(CwsError::InvalidUrl(
            "CWS store URL must use https://".to_string(),
        ));
    }
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    if host != "chromewebstore.google.com" && host != "chrome.google.com" {
        return Err(CwsError::InvalidUrl(format!(
            "unsupported CWS host '{host}'"
        )));
    }
    if let Some(segments) = parsed.path_segments() {
        for seg in segments.rev() {
            let lower = seg.trim().to_ascii_lowercase();
            if is_valid_chromium_id(&lower) {
                return Ok(lower);
            }
        }
    }
    Err(CwsError::InvalidExtensionId(format!(
        "no 32-char Chromium ID found in '{store_url}'"
    )))
}

/// Parameters for building a Chrome Web Store CRX3 download URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CwsDownloadParams {
    /// 32-character `a..p` Chromium extension ID.
    pub chromium_id: String,
    /// CEF Chromium milestone/full version (e.g. `"158.0.7390.0"`).
    pub chromium_version: String,
    /// Target OS (`"win"`, `"mac"`, `"linux"`).
    pub os: String,
    /// Target CPU architecture (`"x64"`, `"x86"`, `"arm64"`).
    pub arch: String,
    /// NaCl architecture token (`"x86-64"`, `"x86-32"`, `"arm"`).
    pub nacl_arch: String,
}

impl CwsDownloadParams {
    /// Creates download parameters defaulting OS/arch to the current compile target.
    pub fn for_current_platform(
        chromium_id: impl Into<String>,
        chromium_version: impl Into<String>,
    ) -> Self {
        let os = if cfg!(target_os = "windows") {
            "win"
        } else if cfg!(target_os = "macos") {
            "mac"
        } else {
            "linux"
        };
        let (arch, nacl_arch) = if cfg!(target_arch = "aarch64") {
            ("arm64", "arm")
        } else if cfg!(target_arch = "x86") {
            ("x86", "x86-32")
        } else {
            ("x64", "x86-64")
        };
        Self {
            chromium_id: chromium_id.into(),
            chromium_version: chromium_version.into(),
            os: os.to_string(),
            arch: arch.to_string(),
            nacl_arch: nacl_arch.to_string(),
        }
    }
}

/// Builds a real CWS CRX3 download URL against `clients2.google.com/service/update2/crx`.
pub fn build_cws_crx3_download_url(params: &CwsDownloadParams) -> Result<String, CwsError> {
    let id = params.chromium_id.trim().to_ascii_lowercase();
    if !is_valid_chromium_id(&id) {
        return Err(CwsError::InvalidExtensionId(format!(
            "expected 32-char a..p ID, got '{}'",
            params.chromium_id
        )));
    }
    let prodversion = params.chromium_version.trim();
    if prodversion.is_empty() || !prodversion.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return Err(CwsError::InvalidUrl(format!(
            "invalid Chromium prodversion '{}'",
            params.chromium_version
        )));
    }
    let os = params.os.trim();
    let arch = params.arch.trim();
    let nacl_arch = params.nacl_arch.trim();
    if os.is_empty() || arch.is_empty() || nacl_arch.is_empty() {
        return Err(CwsError::InvalidUrl(
            "os, arch, and nacl_arch must be non-empty".to_string(),
        ));
    }

    let mut url = Url::parse(CWS_CRX_UPDATE_ENDPOINT)
        .map_err(|e| CwsError::InvalidUrl(format!("endpoint parse error: {e}")))?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("response", "redirect");
        q.append_pair("prodversion", prodversion);
        q.append_pair("os", os);
        q.append_pair("arch", arch);
        q.append_pair("nacl_arch", nacl_arch);
        q.append_pair("acceptformat", "crx3");
        q.append_pair("x", &format!("id={id}&uc"));
    }
    Ok(url.into())
}

/// Container format detected for an extension archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CrxFormat {
    /// Plain ZIP archive (`PK\x03\x04`).
    Zip,
    /// Legacy CRX2 (`Cr24` version 2).
    Crx2,
    /// Modern protobuf-signed CRX3 (`Cr24` version 3).
    Crx3,
}

/// Cryptographic algorithm of an embedded CRX proof.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CrxSignatureAlg {
    /// RSA PKCS#1 v1.5 with SHA-256 (CRX3 field 2 or CRX2).
    RsaSha256,
    /// ECDSA P-256 with SHA-256 (CRX3 field 3).
    EcdsaP256Sha256,
    /// Ed25519 (CRX3 field 4 / Aether publisher proof).
    Ed25519,
}

/// Extracted signature proof inside a CRX header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrxKeyProof {
    /// Signature algorithm.
    pub algorithm: CrxSignatureAlg,
    /// SubjectPublicKeyInfo DER (or raw 32-byte Ed25519 verifying key).
    pub public_key: Vec<u8>,
    /// Raw signature bytes.
    pub signature: Vec<u8>,
    /// Derived 32-char Chromium `a..p` ID for this key.
    pub chromium_id: Option<String>,
}

/// Parsed CRX2 / CRX3 / ZIP header metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrxHeaderInfo {
    /// Archive format (`Zip`, `Crx2`, or `Crx3`).
    pub format: CrxFormat,
    /// Byte offset where the ZIP payload begins.
    pub zip_offset: usize,
    /// Primary 32-char Chromium `a..p` ID if present/derivable.
    pub chromium_id: Option<String>,
    /// All cryptographic key proofs found in the header.
    pub proofs: Vec<CrxKeyProof>,
    /// Raw `SignedData` protobuf bytes (CRX3 field 10000), if present.
    pub signed_header_data: Option<Vec<u8>>,
}

/// Publisher-key pin enforced during CRX verification and 6-hour auto-updates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PublisherKeyPin {
    /// Pinned SHA-256 digest of the publisher's DER SPKI / public key bytes.
    Sha256PublicKey([u8; 32]),
    /// Pinned 32-byte Ed25519 publisher verifying key.
    Ed25519([u8; 32]),
    /// Pinned RSA DER public key (SPKI or PKCS#1).
    RsaDer(Vec<u8>),
}

impl PublisherKeyPin {
    /// Returns `true` if `candidate_key` satisfies this pin.
    pub fn matches_key(&self, candidate_key: &[u8]) -> bool {
        match self {
            Self::Sha256PublicKey(expected_hash) => {
                let actual: [u8; 32] = Sha256::digest(candidate_key).into();
                actual == *expected_hash
            }
            Self::Ed25519(expected_pk) => candidate_key == expected_pk.as_slice(),
            Self::RsaDer(expected_der) => candidate_key == expected_der.as_slice(),
        }
    }
}

fn read_protobuf_varint(buf: &[u8], pos: &mut usize) -> Option<u64> {
    let mut val = 0u64;
    let mut shift = 0u32;
    while *pos < buf.len() && shift < 64 {
        let byte = buf[*pos];
        *pos += 1;
        val |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(val);
        }
        shift += 7;
    }
    None
}

fn extract_pb_field_bytes(msg: &[u8], target_field: u64) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < msg.len() {
        let Some(tag) = read_protobuf_varint(msg, &mut pos) else {
            break;
        };
        let field_num = tag >> 3;
        let wire_type = tag & 0x07;
        match wire_type {
            0 => {
                if read_protobuf_varint(msg, &mut pos).is_none() {
                    break;
                }
            }
            1 => {
                if pos + 8 > msg.len() {
                    break;
                }
                pos += 8;
            }
            2 => {
                let Some(len) = read_protobuf_varint(msg, &mut pos) else {
                    break;
                };
                let Ok(len) = usize::try_from(len) else {
                    break;
                };
                if pos.saturating_add(len) > msg.len() {
                    break;
                }
                let slice = &msg[pos..pos + len];
                pos += len;
                if field_num == target_field {
                    out.push(slice);
                }
            }
            5 => {
                if pos + 4 > msg.len() {
                    break;
                }
                pos += 4;
            }
            _ => break,
        }
    }
    out
}

/// Parses a CRX2 (`Cr24` v2), CRX3 (`Cr24` v3), or plain ZIP header.
pub fn parse_crx_header(archive_bytes: &[u8]) -> Result<CrxHeaderInfo, CwsError> {
    if archive_bytes.len() < 4 {
        return Err(CwsError::InvalidArchive(
            "archive shorter than 4 bytes".to_string(),
        ));
    }
    if &archive_bytes[..4] != b"Cr24" {
        return Ok(CrxHeaderInfo {
            format: CrxFormat::Zip,
            zip_offset: 0,
            chromium_id: None,
            proofs: Vec::new(),
            signed_header_data: None,
        });
    }
    if archive_bytes.len() < 12 {
        return Err(CwsError::InvalidArchive("truncated CRX header".to_string()));
    }
    let version = u32::from_le_bytes([
        archive_bytes[4],
        archive_bytes[5],
        archive_bytes[6],
        archive_bytes[7],
    ]);
    match version {
        2 => {
            if archive_bytes.len() < 16 {
                return Err(CwsError::InvalidArchive(
                    "truncated CRX2 header".to_string(),
                ));
            }
            let pub_key_len = u32::from_le_bytes([
                archive_bytes[8],
                archive_bytes[9],
                archive_bytes[10],
                archive_bytes[11],
            ]) as usize;
            let sig_len = u32::from_le_bytes([
                archive_bytes[12],
                archive_bytes[13],
                archive_bytes[14],
                archive_bytes[15],
            ]) as usize;
            let zip_offset = 16usize
                .checked_add(pub_key_len)
                .and_then(|v| v.checked_add(sig_len))
                .ok_or_else(|| CwsError::InvalidArchive("CRX2 header length overflow".into()))?;
            if zip_offset > archive_bytes.len() {
                return Err(CwsError::InvalidArchive(
                    "CRX2 header exceeds archive length".to_string(),
                ));
            }
            let pub_key = archive_bytes[16..16 + pub_key_len].to_vec();
            let sig = archive_bytes[16 + pub_key_len..zip_offset].to_vec();
            let chromium_id = chromium_id_from_public_key(&pub_key);
            let proofs = if pub_key.is_empty() {
                Vec::new()
            } else {
                vec![CrxKeyProof {
                    algorithm: CrxSignatureAlg::RsaSha256,
                    public_key: pub_key,
                    signature: sig,
                    chromium_id: chromium_id.clone(),
                }]
            };
            Ok(CrxHeaderInfo {
                format: CrxFormat::Crx2,
                zip_offset,
                chromium_id,
                proofs,
                signed_header_data: None,
            })
        }
        3 => {
            let header_size = u32::from_le_bytes([
                archive_bytes[8],
                archive_bytes[9],
                archive_bytes[10],
                archive_bytes[11],
            ]) as usize;
            let zip_offset = 12usize
                .checked_add(header_size)
                .ok_or_else(|| CwsError::InvalidArchive("CRX3 header length overflow".into()))?;
            if zip_offset > archive_bytes.len() {
                return Err(CwsError::InvalidArchive(
                    "CRX3 header exceeds archive length".to_string(),
                ));
            }
            let header = &archive_bytes[12..zip_offset];
            let mut proofs = Vec::new();
            for (field, alg) in [
                (2u64, CrxSignatureAlg::RsaSha256),
                (3u64, CrxSignatureAlg::EcdsaP256Sha256),
                (4u64, CrxSignatureAlg::Ed25519),
            ] {
                for proof in extract_pb_field_bytes(header, field) {
                    let pk = extract_pb_field_bytes(proof, 1)
                        .into_iter()
                        .next()
                        .unwrap_or(&[])
                        .to_vec();
                    let sig = extract_pb_field_bytes(proof, 2)
                        .into_iter()
                        .next()
                        .unwrap_or(&[])
                        .to_vec();
                    if !pk.is_empty() || !sig.is_empty() {
                        let cid = chromium_id_from_public_key(&pk);
                        proofs.push(CrxKeyProof {
                            algorithm: alg,
                            public_key: pk,
                            signature: sig,
                            chromium_id: cid,
                        });
                    }
                }
            }

            let signed_header_data = extract_pb_field_bytes(header, 10000)
                .into_iter()
                .next()
                .map(|s| s.to_vec());

            let signed_crx_id = signed_header_data.as_deref().and_then(|signed_hdr| {
                let raw = extract_pb_field_bytes(signed_hdr, 1).into_iter().next()?;
                chromium_id_from_raw_bytes(raw)
            });

            let proof_id = proofs.iter().find_map(|p| p.chromium_id.clone());
            if let (Some(signed_id), Some(pk_id)) = (&signed_crx_id, &proof_id) {
                if signed_id != pk_id {
                    return Err(CwsError::InvalidArchive(format!(
                        "CRX3 SignedData crx_id ({signed_id}) mismatches proof public key ({pk_id})"
                    )));
                }
            }

            Ok(CrxHeaderInfo {
                format: CrxFormat::Crx3,
                zip_offset,
                chromium_id: proof_id.or(signed_crx_id),
                proofs,
                signed_header_data,
            })
        }
        other => Err(CwsError::InvalidArchive(format!(
            "unsupported CRX version: {other}"
        ))),
    }
}

fn build_crx3_signed_payload(
    signed_header_data: &[u8],
    zip_bytes: &[u8],
) -> Result<Vec<u8>, CwsError> {
    let header_len = u32::try_from(signed_header_data.len())
        .map_err(|_| CwsError::InvalidArchive("CRX3 signed_header_data exceeds 4 GiB".into()))?;
    const DOMAIN_PREFIX: &[u8] = b"CRX3 SignedData\x00";
    let mut payload =
        Vec::with_capacity(DOMAIN_PREFIX.len() + 4 + signed_header_data.len() + zip_bytes.len());
    payload.extend_from_slice(DOMAIN_PREFIX);
    payload.extend_from_slice(&header_len.to_le_bytes());
    payload.extend_from_slice(signed_header_data);
    payload.extend_from_slice(zip_bytes);
    Ok(payload)
}

const SHA256_DIGEST_INFO_PREFIX: [u8; 19] = [
    0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05,
    0x00, 0x04, 0x20,
];

fn verify_rsa_sha256(
    public_key_der: &[u8],
    message: &[u8],
    signature_bytes: &[u8],
) -> Result<(), CwsError> {
    let pub_key = RsaPublicKey::from_public_key_der(public_key_der)
        .or_else(|_| RsaPublicKey::from_pkcs1_der(public_key_der))
        .map_err(|e| {
            CwsError::SignatureVerificationFailed(format!("invalid RSA public key: {e}"))
        })?;
    let digest = Sha256::digest(message);
    let scheme = Pkcs1v15Sign {
        hash_len: Some(32),
        prefix: Box::new(SHA256_DIGEST_INFO_PREFIX),
    };
    pub_key
        .verify(scheme, &digest, signature_bytes)
        .map_err(|e| CwsError::SignatureVerificationFailed(format!("RSA signature mismatch: {e}")))
}

fn verify_ed25519(
    public_key_bytes: &[u8],
    message: &[u8],
    signature_bytes: &[u8],
) -> Result<(), CwsError> {
    let pk_arr: [u8; 32] = public_key_bytes.try_into().map_err(|_| {
        CwsError::SignatureVerificationFailed(format!(
            "Ed25519 public key must be 32 bytes, got {}",
            public_key_bytes.len()
        ))
    })?;
    let vk = Ed25519VerifyingKey::from_bytes(&pk_arr)
        .map_err(|e| CwsError::SignatureVerificationFailed(format!("invalid Ed25519 key: {e}")))?;
    let sig = Ed25519Signature::try_from(signature_bytes).map_err(|e| {
        CwsError::SignatureVerificationFailed(format!("invalid Ed25519 signature: {e}"))
    })?;
    vk.verify_strict(message, &sig).map_err(|e| {
        CwsError::SignatureVerificationFailed(format!("Ed25519 signature mismatch: {e}"))
    })
}

/// Verifies a CRX2/CRX3 archive's cryptographic signature AND checks publisher-key pinning.
///
/// For CRX3, verifies against `b"CRX3 SignedData\x00" || u32_le(signed_header.len()) || signed_header || zip`.
/// For CRX2, verifies the RSA-SHA256 signature over the ZIP payload.
pub fn verify_crx_publisher_signature(
    archive_bytes: &[u8],
    pin: &PublisherKeyPin,
) -> Result<CrxHeaderInfo, CwsError> {
    let header = parse_crx_header(archive_bytes)?;
    if header.format == CrxFormat::Zip {
        return Err(CwsError::SignatureVerificationFailed(
            "unsigned plain ZIP archive cannot satisfy publisher-key pinning".to_string(),
        ));
    }
    if header.proofs.is_empty() {
        return Err(CwsError::SignatureVerificationFailed(
            "CRX header contains no asymmetric key proofs".to_string(),
        ));
    }

    let zip_bytes = &archive_bytes[header.zip_offset..];
    let signed_payload = match header.format {
        CrxFormat::Crx3 => {
            let signed_hdr = header.signed_header_data.as_deref().ok_or_else(|| {
                CwsError::SignatureVerificationFailed(
                    "CRX3 header missing SignedData (field 10000)".to_string(),
                )
            })?;
            build_crx3_signed_payload(signed_hdr, zip_bytes)?
        }
        CrxFormat::Crx2 => zip_bytes.to_vec(),
        CrxFormat::Zip => unreachable!(),
    };

    for proof in &header.proofs {
        if !pin.matches_key(&proof.public_key) {
            continue;
        }
        match proof.algorithm {
            CrxSignatureAlg::RsaSha256 => {
                verify_rsa_sha256(&proof.public_key, &signed_payload, &proof.signature)?;
                return Ok(header);
            }
            CrxSignatureAlg::Ed25519 => {
                verify_ed25519(&proof.public_key, &signed_payload, &proof.signature)?;
                return Ok(header);
            }
            CrxSignatureAlg::EcdsaP256Sha256 => {
                // Support uncompressed SEC1 or trailing 65-byte uncompressed point from P-256 SPKI DER.
                use p256::ecdsa::signature::Verifier as _;
                let sec1 = if proof.public_key.len() == 65 && proof.public_key[0] == 0x04 {
                    &proof.public_key[..]
                } else if proof.public_key.len() > 65 {
                    let tail = &proof.public_key[proof.public_key.len() - 65..];
                    if tail[0] == 0x04 {
                        tail
                    } else {
                        return Err(CwsError::SignatureVerificationFailed(
                            "unsupported P-256 SPKI key encoding".to_string(),
                        ));
                    }
                } else {
                    return Err(CwsError::SignatureVerificationFailed(
                        "invalid P-256 public key length".to_string(),
                    ));
                };
                let vk = p256::ecdsa::VerifyingKey::from_sec1_bytes(sec1).map_err(|e| {
                    CwsError::SignatureVerificationFailed(format!("invalid P-256 key: {e}"))
                })?;
                let sig = p256::ecdsa::Signature::from_der(&proof.signature).map_err(|e| {
                    CwsError::SignatureVerificationFailed(format!("invalid P-256 DER sig: {e}"))
                })?;
                vk.verify(&signed_payload, &sig).map_err(|e| {
                    CwsError::SignatureVerificationFailed(format!("P-256 sig mismatch: {e}"))
                })?;
                return Ok(header);
            }
        }
    }

    Err(CwsError::SignatureVerificationFailed(
        "no CRX header key proof matched the pinned publisher key".to_string(),
    ))
}

/// Summary produced after safely extracting a CRX/ZIP archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveExtractReport {
    /// Detected CRX/ZIP container metadata.
    pub header: CrxHeaderInfo,
    /// Number of regular files written to disk.
    pub files_written: usize,
    /// Total uncompressed bytes written.
    pub total_uncompressed_bytes: usize,
}

fn read_u16_le(buf: &[u8], off: usize) -> Result<u16, CwsError> {
    let slice = buf
        .get(off..off + 2)
        .ok_or_else(|| CwsError::InvalidArchive("unexpected EOF reading ZIP u16".into()))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Result<u32, CwsError> {
    let slice = buf
        .get(off..off + 4)
        .ok_or_else(|| CwsError::InvalidArchive("unexpected EOF reading ZIP u32".into()))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Validates a relative archive entry path against zip-slip (`..`), absolute paths,
/// Windows drive prefixes, NUL bytes, and empty segments.
pub(crate) fn validate_zip_entry_path(raw: &str) -> Result<(PathBuf, bool), CwsError> {
    if raw.is_empty() {
        return Err(CwsError::InvalidArchive("empty ZIP entry path".into()));
    }
    if raw.contains('\0') {
        return Err(CwsError::InvalidArchive(
            "NUL byte in ZIP entry path".into(),
        ));
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(CwsError::InvalidArchive(format!(
            "absolute ZIP entry path rejected: {raw}"
        )));
    }
    if raw.contains(':') {
        return Err(CwsError::InvalidArchive(format!(
            "drive/colon in ZIP entry path rejected: {raw}"
        )));
    }

    let is_dir = raw.ends_with('/') || raw.ends_with('\\');
    let trimmed = raw.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return Err(CwsError::InvalidArchive(format!(
            "invalid root ZIP entry path: {raw}"
        )));
    }

    let mut rel = PathBuf::new();
    for seg in trimmed.split(['/', '\\']) {
        if seg.is_empty() || seg == "." {
            if seg == "." {
                continue;
            }
            return Err(CwsError::InvalidArchive(format!(
                "empty segment in ZIP entry path: {raw}"
            )));
        }
        if seg == ".." {
            return Err(CwsError::InvalidArchive(format!(
                "zip-slip traversal ('..') rejected: {raw}"
            )));
        }
        rel.push(seg);
    }

    if rel.as_os_str().is_empty() {
        return Err(CwsError::InvalidArchive(format!(
            "ZIP entry path resolved to empty: {raw}"
        )));
    }
    Ok((rel, is_dir))
}

fn find_eocd_offset(zip: &[u8]) -> Result<usize, CwsError> {
    const EOCD_SIG: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
    if zip.len() < 22 {
        return Err(CwsError::InvalidArchive(
            "archive too small to be a valid ZIP".into(),
        ));
    }
    let min_offset = zip.len().saturating_sub(22 + 65_535);
    let mut pos = zip.len() - 22;
    loop {
        if zip[pos..pos + 4] == EOCD_SIG {
            let comment_len = read_u16_le(zip, pos + 20)? as usize;
            if pos + 22 + comment_len == zip.len() {
                return Ok(pos);
            }
        }
        if pos == min_offset {
            break;
        }
        pos -= 1;
    }
    Err(CwsError::InvalidArchive(
        "ZIP End-of-Central-Directory record not found".into(),
    ))
}

/// Safely extracts raw ZIP bytes into `dest_dir` with explicit file-count and byte limits.
pub(crate) fn extract_zip_bounded(
    zip: &[u8],
    dest_dir: &Path,
    max_files: usize,
    max_uncompressed_bytes: usize,
) -> Result<(usize, usize), CwsError> {
    let eocd_pos = find_eocd_offset(zip)?;
    let disk_num = read_u16_le(zip, eocd_pos + 4)?;
    let cd_disk = read_u16_le(zip, eocd_pos + 6)?;
    let disk_entries = read_u16_le(zip, eocd_pos + 8)?;
    let total_entries = read_u16_le(zip, eocd_pos + 10)?;
    if disk_num != 0 || cd_disk != 0 || disk_entries != total_entries {
        return Err(CwsError::InvalidArchive(
            "multi-disk ZIP archives are not supported".into(),
        ));
    }
    if usize::from(total_entries) > max_files {
        return Err(CwsError::InvalidArchive(format!(
            "archive exceeds maximum file count ({total_entries} > {max_files})"
        )));
    }

    let cd_size = read_u32_le(zip, eocd_pos + 12)? as usize;
    let cd_offset = read_u32_le(zip, eocd_pos + 16)? as usize;
    let cd_end = cd_offset
        .checked_add(cd_size)
        .ok_or_else(|| CwsError::InvalidArchive("ZIP Central Directory overflow".into()))?;
    if cd_end > eocd_pos {
        return Err(CwsError::InvalidArchive(
            "ZIP Central Directory extends past EOCD".into(),
        ));
    }

    fs::create_dir_all(dest_dir)
        .map_err(|e| CwsError::Io(format!("failed to create dir {}: {e}", dest_dir.display())))?;

    let mut pos = cd_offset;
    let mut total_uncompressed: usize = 0;
    let mut files_written: usize = 0;
    let mut seen_entries: usize = 0;

    while pos < cd_end {
        seen_entries += 1;
        if seen_entries > max_files {
            return Err(CwsError::InvalidArchive(format!(
                "archive exceeds maximum file count ({max_files})"
            )));
        }
        if pos + 46 > cd_end {
            return Err(CwsError::InvalidArchive(
                "truncated ZIP Central Directory entry".into(),
            ));
        }
        if read_u32_le(zip, pos)? != 0x0201_4b50 {
            return Err(CwsError::InvalidArchive(
                "invalid ZIP Central Directory signature".into(),
            ));
        }

        let flags = read_u16_le(zip, pos + 8)?;
        if flags & 0x0001 != 0 {
            return Err(CwsError::InvalidArchive(
                "encrypted ZIP entries are not supported".into(),
            ));
        }
        let method = read_u16_le(zip, pos + 10)?;
        let expected_crc = read_u32_le(zip, pos + 16)?;
        let compressed_size = read_u32_le(zip, pos + 20)? as usize;
        let declared_uncompressed = read_u32_le(zip, pos + 24)? as usize;
        let name_len = read_u16_le(zip, pos + 28)? as usize;
        let extra_len = read_u16_le(zip, pos + 30)? as usize;
        let comment_len = read_u16_le(zip, pos + 32)? as usize;
        let external_attrs = read_u32_le(zip, pos + 38)?;
        let local_offset = read_u32_le(zip, pos + 42)? as usize;

        let unix_mode = (external_attrs >> 16) & 0o170000;
        if unix_mode == 0o120000 {
            return Err(CwsError::InvalidArchive(
                "symlink entries are forbidden in extension archives".into(),
            ));
        }

        let name_start = pos + 46;
        let name_end = name_start
            .checked_add(name_len)
            .ok_or_else(|| CwsError::InvalidArchive("ZIP filename overflow".into()))?;
        let next_pos = name_end
            .checked_add(extra_len)
            .and_then(|v| v.checked_add(comment_len))
            .ok_or_else(|| CwsError::InvalidArchive("ZIP CD entry overflow".into()))?;
        if next_pos > cd_end {
            return Err(CwsError::InvalidArchive(
                "ZIP Central Directory entry extends past CD end".into(),
            ));
        }

        let raw_name = std::str::from_utf8(&zip[name_start..name_end])
            .map_err(|_| CwsError::InvalidArchive("non-UTF-8 filename in archive".into()))?;
        let (rel_path, is_dir) = validate_zip_entry_path(raw_name)?;
        let out_path = dest_dir.join(&rel_path);
        if !out_path.starts_with(dest_dir) {
            return Err(CwsError::InvalidArchive(format!(
                "path escaped destination root: {raw_name}"
            )));
        }

        if is_dir {
            fs::create_dir_all(&out_path).map_err(|e| {
                CwsError::Io(format!("failed to create dir {}: {e}", out_path.display()))
            })?;
            pos = next_pos;
            continue;
        }

        if total_uncompressed
            .checked_add(declared_uncompressed)
            .is_none_or(|sum| sum > max_uncompressed_bytes)
        {
            return Err(CwsError::InvalidArchive(format!(
                "archive exceeds {max_uncompressed_bytes} byte uncompressed limit"
            )));
        }

        if local_offset + 30 > cd_offset {
            return Err(CwsError::InvalidArchive(
                "truncated ZIP Local File Header".into(),
            ));
        }
        if read_u32_le(zip, local_offset)? != 0x0403_4b50 {
            return Err(CwsError::InvalidArchive(
                "invalid ZIP Local File Header signature".into(),
            ));
        }
        let l_name_len = read_u16_le(zip, local_offset + 26)? as usize;
        let l_extra_len = read_u16_le(zip, local_offset + 28)? as usize;
        let data_start = local_offset
            .checked_add(30)
            .and_then(|v| v.checked_add(l_name_len))
            .and_then(|v| v.checked_add(l_extra_len))
            .ok_or_else(|| CwsError::InvalidArchive("ZIP Local File Header overflow".into()))?;
        let data_end = data_start
            .checked_add(compressed_size)
            .ok_or_else(|| CwsError::InvalidArchive("ZIP compressed data overflow".into()))?;
        if data_end > cd_offset {
            return Err(CwsError::InvalidArchive(
                "ZIP entry data overlaps Central Directory".into(),
            ));
        }
        let compressed_slice = &zip[data_start..data_end];

        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                CwsError::Io(format!("failed to create dir {}: {e}", parent.display()))
            })?;
        }

        let remaining_budget = max_uncompressed_bytes - total_uncompressed;
        let mut crc = Crc::new();
        let mut written_for_file: usize = 0;

        let mut out_file = File::create(&out_path)
            .map_err(|e| CwsError::Io(format!("failed to create {}: {e}", out_path.display())))?;

        match method {
            0 => {
                if compressed_slice.len() > remaining_budget {
                    return Err(CwsError::InvalidArchive(format!(
                        "archive exceeds {max_uncompressed_bytes} byte uncompressed limit"
                    )));
                }
                crc.update(compressed_slice);
                out_file.write_all(compressed_slice).map_err(|e| {
                    CwsError::Io(format!("write error for {}: {e}", out_path.display()))
                })?;
                written_for_file = compressed_slice.len();
            }
            8 => {
                let mut decoder = DeflateDecoder::new(compressed_slice);
                let mut buf = [0u8; 8192];
                loop {
                    let n = decoder.read(&mut buf).map_err(|e| {
                        CwsError::InvalidArchive(format!(
                            "deflate decode error for {raw_name}: {e}"
                        ))
                    })?;
                    if n == 0 {
                        break;
                    }
                    written_for_file = written_for_file
                        .checked_add(n)
                        .ok_or_else(|| CwsError::InvalidArchive("archive size overflow".into()))?;
                    if written_for_file > remaining_budget {
                        return Err(CwsError::InvalidArchive(format!(
                            "archive exceeds {max_uncompressed_bytes} byte uncompressed limit"
                        )));
                    }
                    crc.update(&buf[..n]);
                    out_file.write_all(&buf[..n]).map_err(|e| {
                        CwsError::Io(format!("write error for {}: {e}", out_path.display()))
                    })?;
                }
            }
            other => {
                return Err(CwsError::InvalidArchive(format!(
                    "unsupported ZIP compression method {other} for {raw_name}"
                )));
            }
        }

        if crc.sum() != expected_crc {
            return Err(CwsError::InvalidArchive(format!(
                "CRC-32 mismatch for {raw_name}"
            )));
        }

        total_uncompressed += written_for_file;
        files_written += 1;
        pos = next_pos;
    }

    Ok((files_written, total_uncompressed))
}

/// Safely extracts a CRX2, CRX3, or ZIP extension archive into `dest_dir`,
/// enforcing zip-slip, symlink, 2,048-file, 64 MB uncompressed stream, and CRC-32 checks.
pub fn extract_crx_or_zip(
    archive_bytes: &[u8],
    dest_dir: &Path,
) -> Result<ArchiveExtractReport, CwsError> {
    let header = parse_crx_header(archive_bytes)?;
    let zip = &archive_bytes[header.zip_offset..];
    let (files_written, total_uncompressed_bytes) = extract_zip_bounded(
        zip,
        dest_dir,
        MAX_EXTENSION_FILES,
        MAX_EXTENSION_UNCOMPRESSED_BYTES,
    )?;
    Ok(ArchiveExtractReport {
        header,
        files_written,
        total_uncompressed_bytes,
    })
}

/// Parsed Chrome extension `manifest.json` metadata (MV2 & MV3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionManifest {
    pub name: String,
    pub version: String,
    pub manifest_version: u8,
    pub description: String,
    pub permissions: Vec<String>,
    pub host_permissions: Vec<String>,
    #[serde(default)]
    pub icons: BTreeMap<String, String>,
    #[serde(default)]
    pub update_url: Option<String>,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub default_popup: Option<String>,
    #[serde(default)]
    pub side_panel_path: Option<String>,
}

/// Parses and validates an extension's `manifest.json` (MV2 or MV3).
pub fn parse_manifest_json(raw: &str) -> Result<ExtensionManifest, CwsError> {
    let val: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| CwsError::InvalidManifest(e.to_string()))?;
    let obj = val
        .as_object()
        .ok_or_else(|| CwsError::InvalidManifest("root must be a JSON object".into()))?;

    let mv_u64 = obj
        .get("manifest_version")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| CwsError::InvalidManifest("missing numeric manifest_version".into()))?;
    let manifest_version = match mv_u64 {
        2 => 2u8,
        3 => 3u8,
        other => {
            return Err(CwsError::InvalidManifest(format!(
                "unsupported manifest_version: {other}"
            )))
        }
    };

    let name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| CwsError::InvalidManifest("missing non-empty name".into()))?
        .to_string();

    let version = obj
        .get("version")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| CwsError::InvalidManifest("missing non-empty version".into()))?
        .to_string();

    let description = obj
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    let extract_str_vec = |key: &str| -> Vec<String> {
        obj.get(key)
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| item.as_str().map(str::trim))
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default()
    };

    let icons = obj
        .get("icons")
        .and_then(|v| v.as_object())
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| {
                    let size = k.trim();
                    let rel = v.as_str()?.trim();
                    if size.is_empty() || rel.is_empty() {
                        None
                    } else {
                        Some((size.to_string(), rel.to_string()))
                    }
                })
                .collect::<BTreeMap<String, String>>()
        })
        .unwrap_or_default();

    let update_url = obj
        .get("update_url")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    let key = obj
        .get("key")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    let default_popup = obj
        .get("action")
        .or_else(|| obj.get("browser_action"))
        .or_else(|| obj.get("page_action"))
        .and_then(|v| v.get("default_popup"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_start_matches('/').to_string());

    let side_panel_path = obj
        .get("side_panel")
        .and_then(|v| v.get("default_path"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_start_matches('/').to_string());

    Ok(ExtensionManifest {
        name,
        version,
        manifest_version,
        description,
        permissions: extract_str_vec("permissions"),
        host_permissions: extract_str_vec("host_permissions"),
        icons,
        update_url,
        key,
        default_popup,
        side_panel_path,
    })
}

/// Explicit opt-in policy governing legacy Manifest V2 extensions (e.g. uBlock Origin).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mv2Policy {
    /// Whether legacy MV2 extensions are opted in (`false` by default).
    pub enabled: bool,
    /// Optional explicit allowlist of MV2 32-char Chromium IDs. Empty = allow any MV2 when `enabled`.
    pub allowlist_ids: BTreeSet<String>,
}

impl Mv2Policy {
    /// Creates an opt-in MV2 policy allowing all MV2 extensions.
    pub fn opt_in_all() -> Self {
        Self {
            enabled: true,
            allowlist_ids: BTreeSet::new(),
        }
    }

    /// Validates whether `manifest_version` for `chromium_id` is permitted.
    pub fn validate(&self, manifest_version: u8, chromium_id: &str) -> Result<(), CwsError> {
        match manifest_version {
            3 => Ok(()),
            2 => {
                if !self.enabled {
                    return Err(CwsError::Mv2Disabled(
                        "legacy Manifest V2 support requires explicit MV2 opt-in".to_string(),
                    ));
                }
                if !self.allowlist_ids.is_empty() && !self.allowlist_ids.contains(chromium_id) {
                    return Err(CwsError::Mv2Disabled(format!(
                        "MV2 extension '{chromium_id}' is not in the configured MV2 allowlist"
                    )));
                }
                Ok(())
            }
            other => Err(CwsError::InvalidManifest(format!(
                "unsupported manifest_version: {other}"
            ))),
        }
    }
}

/// Tracked extension metadata used by the 6-hour `update_url` planner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackedExtension {
    /// 32-char Chromium ID.
    pub chromium_id: String,
    /// Current installed version.
    pub version: String,
    /// Extension `manifest.json` `update_url`.
    pub update_url: Option<String>,
    /// Unix timestamp (seconds) of the last completed update check (`None` = never checked).
    pub last_checked_unix_secs: Option<u64>,
    /// Optional pinned publisher key enforced when downloading the CRX update.
    pub publisher_pin: Option<PublisherKeyPin>,
}

/// Scheduled update check emitted by [`plan_extension_updates`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionUpdateCheck {
    /// Target 32-char Chromium ID.
    pub chromium_id: String,
    /// Current installed version.
    pub current_version: String,
    /// Fully qualified update check URL (preserving `update_url` with `x=id=<id>&v=<ver>&uc`).
    pub check_url: String,
    /// Optional pinned publisher key to verify the downloaded CRX against.
    pub publisher_pin: Option<PublisherKeyPin>,
}

/// Validates and builds an extension update-check URL from `update_url`, `chromium_id`, and `version`.
pub fn build_update_check_url(
    update_url: &str,
    chromium_id: &str,
    current_version: &str,
) -> Result<String, CwsError> {
    let id = chromium_id.trim().to_ascii_lowercase();
    if !is_valid_chromium_id(&id) {
        return Err(CwsError::InvalidExtensionId(chromium_id.to_string()));
    }
    let mut parsed = Url::parse(update_url.trim())
        .map_err(|e| CwsError::InvalidUrl(format!("invalid update_url '{update_url}': {e}")))?;
    let is_loopback_http = parsed.scheme() == "http"
        && matches!(
            parsed.host_str().map(|h| h.to_ascii_lowercase()).as_deref(),
            Some("127.0.0.1" | "localhost" | "::1")
        );
    if parsed.scheme() != "https" && !is_loopback_http {
        return Err(CwsError::InvalidUrl(format!(
            "update_url must use https:// (or loopback http:// for tests), got '{}'",
            parsed.scheme()
        )));
    }
    parsed
        .query_pairs_mut()
        .append_pair("response", "updatecheck")
        .append_pair("acceptformat", "crx3")
        .append_pair("x", &format!("id={id}&v={current_version}&uc"));
    Ok(parsed.into())
}

/// Plans due extension `update_url` checks given `now_unix_secs` and `interval_secs` (default 6h).
pub fn plan_extension_updates(
    extensions: &[TrackedExtension],
    now_unix_secs: u64,
    interval_secs: u64,
) -> Vec<ExtensionUpdateCheck> {
    let effective_interval = interval_secs.max(60);
    let mut out = Vec::new();
    for ext in extensions {
        let Some(raw_url) = ext.update_url.as_deref() else {
            continue;
        };
        let is_due = match ext.last_checked_unix_secs {
            None => true,
            Some(prev) => now_unix_secs.saturating_sub(prev) >= effective_interval,
        };
        if !is_due {
            continue;
        }
        if let Ok(check_url) = build_update_check_url(raw_url, &ext.chromium_id, &ext.version) {
            out.push(ExtensionUpdateCheck {
                chromium_id: ext.chromium_id.clone(),
                current_version: ext.version.clone(),
                check_url,
                publisher_pin: ext.publisher_pin.clone(),
            });
        }
    }
    out
}

/// Parsed `<updatecheck>` entry from a Chrome update2 XML manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CwsUpdateManifestEntry {
    pub app_id: String,
    pub version: String,
    pub codebase: String,
}

fn extract_xml_attr<'a>(tag: &'a str, attr: &str) -> Option<&'a str> {
    for quote in ['"', '\''] {
        let needle = format!("{attr}={quote}");
        if let Some(start) = tag.find(&needle) {
            let rest = &tag[start + needle.len()..];
            if let Some(end) = rest.find(quote) {
                return Some(&rest[..end]);
            }
        }
    }
    None
}

/// Parses `<gupdate><app appid="..."><updatecheck codebase="..." version="..."/></app></gupdate>` XML.
pub fn parse_cws_update_manifest_xml(xml: &str) -> Vec<CwsUpdateManifestEntry> {
    let mut entries = Vec::new();
    let mut current_app_id: Option<String> = None;
    let mut pos = 0usize;
    while let Some(lt) = xml[pos..].find('<') {
        let start = pos + lt + 1;
        let Some(gt_rel) = xml[start..].find('>') else {
            break;
        };
        let tag = xml[start..start + gt_rel].trim();
        pos = start + gt_rel + 1;

        if tag.starts_with("app ") {
            current_app_id = extract_xml_attr(tag, "appid").map(|s| s.to_ascii_lowercase());
        } else if tag.starts_with("/app") {
            current_app_id = None;
        } else if tag.starts_with("updatecheck ") {
            if let (Some(app_id), Some(codebase), Some(version)) = (
                current_app_id.clone(),
                extract_xml_attr(tag, "codebase"),
                extract_xml_attr(tag, "version"),
            ) {
                entries.push(CwsUpdateManifestEntry {
                    app_id,
                    version: version.to_string(),
                    codebase: codebase.to_string(),
                });
            }
        }
    }
    entries
}

/// Host descriptor for `chrome.action` popups with `extension-views-excluded` 2s stall mitigation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionActionPopupHost {
    /// Owning 32-char Chromium extension ID.
    pub chromium_id: String,
    /// Target container ID.
    pub container_id: ContainerId,
    /// Resolved `chrome-extension://<id>/<default_popup>` URL.
    pub popup_url: String,
    /// Suggested initial width (logical px).
    pub preferred_width: u32,
    /// Suggested initial height (logical px).
    pub preferred_height: u32,
    /// Opens inside a native tool/panel window (`WS_EX_TOOLWINDOW` / `NSPanel` / `xdg_popup`).
    pub use_native_tool_window: bool,
    /// Enables the `extension-views-excluded` CEF patch eliminating the 2,000 ms popup open stall.
    pub extension_views_excluded_fix: bool,
    /// Target open latency budget (`<= 35 ms`).
    pub max_open_latency_budget_ms: u32,
}

impl ExtensionActionPopupHost {
    /// Builds a popup host descriptor for `ext` inside `container_id`.
    pub fn for_extension(
        container_id: &ContainerId,
        ext: &InstalledEngineExtension,
        extension_views_excluded_fix: bool,
    ) -> Result<Self, CwsError> {
        let popup = ext.popup_path.as_deref().ok_or_else(|| {
            CwsError::NotFound(format!(
                "extension '{}' defines no action default_popup",
                ext.chromium_id
            ))
        })?;
        let trimmed = popup.trim_start_matches('/');
        Ok(Self {
            chromium_id: ext.chromium_id.clone(),
            container_id: container_id.clone(),
            popup_url: format!("chrome-extension://{}/{trimmed}", ext.chromium_id),
            preferred_width: 380,
            preferred_height: 520,
            use_native_tool_window: true,
            extension_views_excluded_fix,
            max_open_latency_budget_ms: ACTION_POPUP_LATENCY_BUDGET_MS,
        })
    }

    /// Converts this descriptor into the canonical [`ExtensionSurfaceSpec`].
    pub fn to_surface_spec(&self) -> ExtensionSurfaceSpec {
        ExtensionSurfaceSpec {
            chromium_id: self.chromium_id.clone(),
            surface_url: self.popup_url.clone(),
            preferred_width: self.preferred_width,
            preferred_height: self.preferred_height,
        }
    }
}

/// Resolved `chrome.sidePanel` route for a container/extension/tab tuple.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SidePanelRoute {
    pub container_id: ContainerId,
    pub chromium_id: String,
    pub tab_id: String,
    pub surface_url: String,
    pub enabled: bool,
}

/// Per-extension/tab `chrome.sidePanel` options override.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct SidePanelOverride {
    path: Option<String>,
    enabled: bool,
}

/// Routes `chrome.sidePanel` requests across containers and per-tab overrides.
#[derive(Debug, Default)]
pub struct SidePanelRouter {
    tab_overrides: HashMap<(ContainerId, String, String), SidePanelOverride>,
    global_overrides: HashMap<(ContainerId, String), SidePanelOverride>,
}

impl SidePanelRouter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies `chrome.sidePanel.setOptions(...)` either globally for the container or for `tab_id`.
    pub fn set_options(
        &mut self,
        container_id: &ContainerId,
        chromium_id: &str,
        tab_id: Option<&str>,
        path: Option<String>,
        enabled: bool,
    ) {
        let normalized_path = path.map(|p| p.trim_start_matches('/').to_string());
        let entry = SidePanelOverride {
            path: normalized_path,
            enabled,
        };
        if let Some(tid) = tab_id {
            self.tab_overrides.insert(
                (
                    container_id.clone(),
                    chromium_id.to_string(),
                    tid.to_string(),
                ),
                entry,
            );
        } else {
            self.global_overrides
                .insert((container_id.clone(), chromium_id.to_string()), entry);
        }
    }

    /// Resolves the side panel surface for `(container_id, ext, tab_id)`.
    pub fn resolve(
        &self,
        container_id: &ContainerId,
        ext: &InstalledEngineExtension,
        tab_id: &str,
    ) -> Result<SidePanelRoute, CwsError> {
        let tab_ov = self.tab_overrides.get(&(
            container_id.clone(),
            ext.chromium_id.clone(),
            tab_id.to_string(),
        ));
        let global_ov = self
            .global_overrides
            .get(&(container_id.clone(), ext.chromium_id.clone()));

        let enabled = tab_ov
            .map(|o| o.enabled)
            .or_else(|| global_ov.map(|o| o.enabled))
            .unwrap_or(true);
        if !enabled {
            return Err(CwsError::NotFound(format!(
                "sidePanel disabled for '{}' on tab '{tab_id}'",
                ext.chromium_id
            )));
        }

        let path = tab_ov
            .and_then(|o| o.path.as_deref())
            .or_else(|| global_ov.and_then(|o| o.path.as_deref()))
            .or(ext.side_panel_path.as_deref())
            .ok_or_else(|| {
                CwsError::NotFound(format!(
                    "extension '{}' defines no side_panel path",
                    ext.chromium_id
                ))
            })?;

        let trimmed = path.trim_start_matches('/');
        Ok(SidePanelRoute {
            container_id: container_id.clone(),
            chromium_id: ext.chromium_id.clone(),
            tab_id: tab_id.to_string(),
            surface_url: format!("chrome-extension://{}/{trimmed}", ext.chromium_id),
            enabled: true,
        })
    }
}

/// Tab state exposed to `chrome.tabs` via [`AetherExtensionBridge`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeTabSnapshot {
    pub tab_id: String,
    pub container_id: ContainerId,
    pub url: String,
    pub title: String,
    pub active: bool,
}

/// Registered `chrome.contextMenus` entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeContextMenuItem {
    pub extension_id: String,
    pub menu_id: String,
    pub title: String,
    pub contexts: Vec<String>,
}

/// Registered `chrome.commands` shortcut binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeCommandBinding {
    pub extension_id: String,
    pub command_name: String,
    pub shortcut: String,
}

/// Registered `chrome.omnibox` keyword handler.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeOmniboxHandler {
    pub extension_id: String,
    pub keyword: String,
}

/// Extension API bridge (`chrome.tabs`, `contextMenus`, `commands`, `omnibox`)
/// strictly enforcing container `strict_isolation` and `is_private` boundaries.
#[derive(Debug, Default)]
pub struct AetherExtensionBridge {
    context_menus: Vec<BridgeContextMenuItem>,
    commands: Vec<BridgeCommandBinding>,
    omnibox_handlers: HashMap<String, BridgeOmniboxHandler>,
}

impl AetherExtensionBridge {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queries visible tabs for an extension running in `caller_container`.
    ///
    /// **Security invariant:** Tabs belonging to any `strict_isolation` or `is_private`
    /// container OTHER than `caller_container` (and ANY `strict_isolation` / `is_private`
    /// container when `caller_container` is not strictly identical and permitted) are
    /// filtered out so private/strict workspace URLs and titles never leak across extensions.
    pub fn query_tabs<'a>(
        &self,
        caller_container: &ContainerSpec,
        containers: &HashMap<ContainerId, ContainerSpec>,
        tabs: impl IntoIterator<Item = &'a BridgeTabSnapshot>,
    ) -> Vec<BridgeTabSnapshot> {
        let mut out = Vec::new();
        for tab in tabs {
            let Some(tab_container) = containers.get(&tab.container_id) else {
                continue;
            };
            if !can_extension_observe_container(caller_container, tab_container) {
                continue;
            }
            out.push(tab.clone());
        }
        out
    }

    /// Authorizes `chrome.tabs.update` / `chrome.tabs.remove` / scripting access
    /// from `caller_container` onto `target_container`.
    pub fn authorize_tab_mutation(
        &self,
        caller_container: &ContainerSpec,
        target_container: &ContainerSpec,
    ) -> Result<(), CwsError> {
        if can_extension_observe_container(caller_container, target_container) {
            Ok(())
        } else {
            Err(CwsError::IsolationViolation(format!(
                "extension in container '{}' cannot access strict/private container '{}'",
                caller_container.id, target_container.id
            )))
        }
    }

    /// Registers a `chrome.contextMenus.create` entry for `extension_id`.
    pub fn register_context_menu(&mut self, item: BridgeContextMenuItem) {
        self.context_menus
            .retain(|m| !(m.extension_id == item.extension_id && m.menu_id == item.menu_id));
        self.context_menus.push(item);
    }

    /// Lists context menu items belonging to `extension_id`.
    pub fn context_menus_for(&self, extension_id: &str) -> Vec<&BridgeContextMenuItem> {
        self.context_menus
            .iter()
            .filter(|m| m.extension_id == extension_id)
            .collect()
    }

    /// Registers a `chrome.commands` keyboard shortcut for `extension_id`.
    pub fn register_command(
        &mut self,
        extension_id: impl Into<String>,
        command_name: impl Into<String>,
        shortcut: impl Into<String>,
    ) {
        let ext = extension_id.into();
        let cmd = command_name.into();
        self.commands
            .retain(|c| !(c.extension_id == ext && c.command_name == cmd));
        self.commands.push(BridgeCommandBinding {
            extension_id: ext,
            command_name: cmd,
            shortcut: shortcut.into(),
        });
    }

    /// Resolves which extension owns a registered `chrome.commands` shortcut.
    pub fn resolve_command_by_shortcut(&self, shortcut: &str) -> Option<&BridgeCommandBinding> {
        self.commands
            .iter()
            .find(|c| c.shortcut.eq_ignore_ascii_case(shortcut.trim()))
    }

    /// Registers a `chrome.omnibox` keyword trigger for `extension_id`.
    pub fn register_omnibox_keyword(
        &mut self,
        extension_id: impl Into<String>,
        keyword: impl Into<String>,
    ) {
        let kw = keyword.into().trim().to_ascii_lowercase();
        self.omnibox_handlers.insert(
            kw.clone(),
            BridgeOmniboxHandler {
                extension_id: extension_id.into(),
                keyword: kw,
            },
        );
    }

    /// Matches an omnibox input string (`"<keyword> <query>"`) to an extension omnibox handler.
    pub fn match_omnibox_input<'a>(
        &self,
        input: &'a str,
    ) -> Option<(&BridgeOmniboxHandler, &'a str)> {
        let trimmed = input.trim_start();
        let (kw, rest) = match trimmed.split_once(char::is_whitespace) {
            Some((k, r)) => (k, r.trim_start()),
            None => (trimmed, ""),
        };
        let handler = self.omnibox_handlers.get(&kw.to_ascii_lowercase())?;
        Some((handler, rest))
    }
}

/// Returns `true` iff an extension loaded in `caller` may observe/mutate tabs in `target`.
pub fn can_extension_observe_container(caller: &ContainerSpec, target: &ContainerSpec) -> bool {
    if caller.id == target.id {
        return true;
    }
    // Never cross into or out of private or strict_isolation containers.
    !(caller.is_private || caller.strict_isolation || target.is_private || target.strict_isolation)
}
