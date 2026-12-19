//! Chrome Web Store (CWS), CRX2/CRX3 parsing & publisher-key pinning,
//! bounded ZIP extraction, 6-hour `update_url` planner, `chrome.action` /
//! `chrome.sidePanel` / `chrome.tabs` bridges, and explicit opt-in MV2 policy.

mod bridge;
mod crx;
mod manifest;
mod zip;

pub use self::bridge::{
    can_extension_observe_container, AetherExtensionBridge, BridgeCommandBinding,
    BridgeContextMenuItem, BridgeOmniboxHandler, BridgeTabSnapshot, ExtensionActionPopupHost,
    SidePanelRoute, SidePanelRouter,
};
pub use self::crx::{
    parse_crx_header, verify_crx_publisher_signature, CrxFormat, CrxHeaderInfo, CrxKeyProof,
    CrxSignatureAlg, PublisherKeyPin,
};
pub use self::manifest::{
    build_update_check_url, parse_cws_update_manifest_xml, parse_manifest_json,
    plan_extension_updates, CwsUpdateManifestEntry, ExtensionManifest, ExtensionUpdateCheck,
    Mv2Policy, TrackedExtension,
};
pub use self::zip::{extract_crx_or_zip, ArchiveExtractReport};
pub(crate) use self::zip::{extract_zip_bounded, validate_zip_entry_path};

use aether_engine_api::EngineError;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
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
