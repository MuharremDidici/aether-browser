//! Release Ed25519 detached signature verification, key parsing, and Authenticode policy helpers.

use crate::updater::{is_allowed_release_url, verify_authenticode_signature};
use base64::Engine as _;
use ed25519_dalek::{Signature, VerifyingKey};

/// When all zeros and `AETHER_RELEASE_ED25519_PUBKEY` is unset at compile time,
/// detached signature verification is unconfigured (skipped) while `SHA256SUMS.txt`
/// checksum verification remains enforced in strict mode.
pub const RELEASE_SIGNING_ED25519_PUBLIC_KEY: [u8; 32] = [0u8; 32];

/// Parses a 64-character hex string into a 32-byte Ed25519 public key.
pub fn parse_ed25519_public_key_hex(raw: &str) -> Option<[u8; 32]> {
    let trimmed = raw.trim();
    if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 32];
    for (idx, slot) in out.iter_mut().enumerate() {
        let pair = &trimmed[idx * 2..idx * 2 + 2];
        *slot = u8::from_str_radix(pair, 16).ok()?;
    }
    Some(out)
}

/// Returns the active Ed25519 release verification key, preferring the compile-time
/// `AETHER_RELEASE_ED25519_PUBKEY` hex string (set by CI when `AETHER_RELEASE_ED25519_SEED`
/// is configured) over `RELEASE_SIGNING_ED25519_PUBLIC_KEY`.
pub fn active_release_signing_public_key() -> [u8; 32] {
    if let Some(hex_key) = option_env!("AETHER_RELEASE_ED25519_PUBKEY") {
        if let Some(parsed) = parse_ed25519_public_key_hex(hex_key) {
            if has_configured_release_signing_key(&parsed) {
                return parsed;
            }
        }
    }
    RELEASE_SIGNING_ED25519_PUBLIC_KEY
}

/// Returns `true` when a non-zero release signing public key is configured.
pub fn has_configured_release_signing_key(public_key: &[u8; 32]) -> bool {
    public_key.iter().any(|&b| b != 0)
}

/// Returns `true` when release Ed25519 signature verification is mandatory for this build
/// (`require-release-signing` Cargo feature or `AETHER_REQUIRE_RELEASE_SIGNING=1` at compile time).
pub const fn is_release_signing_required() -> bool {
    cfg!(feature = "require-release-signing")
        || matches!(option_env!("AETHER_REQUIRE_RELEASE_SIGNING"), Some(v) if {
            let b = v.as_bytes();
            b.len() == 1 && b[0] == b'1'
        })
}

/// Returns `true` only when `strict_signature` is enabled AND the currently running
/// host executable carries a valid Authenticode signature.
pub fn should_require_authenticode(strict_signature: bool, current_exe_signed: bool) -> bool {
    strict_signature && current_exe_signed
}

/// Checks whether the currently running executable passes Authenticode verification.
pub fn is_current_exe_authenticode_signed() -> bool {
    #[cfg(target_os = "windows")]
    {
        std::env::current_exe()
            .ok()
            .is_some_and(|exe| verify_authenticode_signature(&exe).is_ok())
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Hook interface for verifying detached `SHA256SUMS.txt.sig` signatures.
pub trait ReleaseSignatureVerifier {
    fn verify(&self, message: &[u8], sig_bytes: &[u8], public_key: &[u8; 32])
        -> Result<(), String>;
}

/// Default Ed25519 / minisign detached signature verifier (`ed25519-dalek` strict mode).
pub struct Ed25519ReleaseVerifier;

impl ReleaseSignatureVerifier for Ed25519ReleaseVerifier {
    fn verify(
        &self,
        message: &[u8],
        sig_bytes: &[u8],
        public_key: &[u8; 32],
    ) -> Result<(), String> {
        verify_sha256_sums_detached_sig(message, sig_bytes, public_key)
    }
}

/// Derives the detached `.sig` URL for a trusted `SHA256SUMS.txt` release URL.
pub fn derive_sha256_sig_url(sha256_url: &str) -> Option<String> {
    let trimmed = sha256_url.trim();
    if trimmed.is_empty() || !is_allowed_release_url(trimmed) {
        return None;
    }
    let sig_url = format!("{trimmed}.sig");
    is_allowed_release_url(&sig_url).then_some(sig_url)
}

/// Parses a detached `SHA256SUMS.txt.sig` payload into a 64-byte Ed25519 signature.
pub fn parse_detached_ed25519_signature(sig_bytes: &[u8]) -> Result<[u8; 64], String> {
    if sig_bytes.len() == 64 {
        let mut sig = [0u8; 64];
        sig.copy_from_slice(sig_bytes);
        return Ok(sig);
    }

    let text = std::str::from_utf8(sig_bytes)
        .map_err(|_| "Detached signature is neither 64 raw bytes nor valid UTF-8".to_string())?
        .trim();
    if text.is_empty() {
        return Err("Detached signature file is empty".into());
    }

    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() >= 2 && lines[0].starts_with("untrusted comment:") {
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(lines[1])
            .map_err(|e| format!("Invalid minisign base64 signature payload: {e}"))?;
        if decoded.len() != 74 {
            return Err(format!(
                "Unexpected minisign binary signature length: {}",
                decoded.len()
            ));
        }
        if &decoded[0..2] != b"Ed" {
            return Err(
                "Unsupported minisign signature algorithm (expected pure Ed25519 'Ed')".into(),
            );
        }
        let mut sig = [0u8; 64];
        sig.copy_from_slice(&decoded[10..74]);
        return Ok(sig);
    }

    if text.len() == 128 && text.chars().all(|c| c.is_ascii_hexdigit()) {
        let mut sig = [0u8; 64];
        for (i, slot) in sig.iter_mut().enumerate() {
            let byte_hex = &text[i * 2..i * 2 + 2];
            *slot = u8::from_str_radix(byte_hex, 16)
                .map_err(|_| "Invalid hex character in detached signature".to_string())?;
        }
        return Ok(sig);
    }

    let decoded = base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|_| "Unsupported detached signature encoding".to_string())?;
    if decoded.len() == 64 {
        let mut sig = [0u8; 64];
        sig.copy_from_slice(&decoded);
        return Ok(sig);
    }
    if decoded.len() == 74 && &decoded[0..2] == b"Ed" {
        let mut sig = [0u8; 64];
        sig.copy_from_slice(&decoded[10..74]);
        return Ok(sig);
    }
    Err("Detached signature payload has invalid length".into())
}

/// Verifies a detached `SHA256SUMS.txt.sig` payload against `sums_bytes` when `public_key`
/// is non-zero; returns `Ok(())` as a no-op when `public_key` is all zeros.
pub fn verify_sha256_sums_detached_sig(
    sums_bytes: &[u8],
    sig_bytes: &[u8],
    public_key: &[u8; 32],
) -> Result<(), String> {
    if !has_configured_release_signing_key(public_key) {
        return Ok(());
    }
    let sig_arr = parse_detached_ed25519_signature(sig_bytes)?;
    let verifying_key = VerifyingKey::from_bytes(public_key)
        .map_err(|e| format!("Invalid Ed25519 release public key: {e}"))?;
    let signature = Signature::from_bytes(&sig_arr);
    verifying_key
        .verify_strict(sums_bytes, &signature)
        .map_err(|_| "Release SHA256SUMS.txt.sig Ed25519 signature verification failed".to_string())
}

/// Fetches and verifies `SHA256SUMS.txt.sig` via `verifier`, failing closed when
/// `require_signing` is `true` and `public_key` is unconfigured (all zeros) or `.sig` is missing.
pub fn verify_sha256_sums_signature_with_policy<F>(
    sha256_url: &str,
    sums_bytes: &[u8],
    public_key: &[u8; 32],
    require_signing: bool,
    verifier: &dyn ReleaseSignatureVerifier,
    fetch_sig_fn: F,
) -> Result<(), String>
where
    F: FnOnce(&str) -> Result<Vec<u8>, String>,
{
    if !has_configured_release_signing_key(public_key) {
        if require_signing {
            return Err(
                "Release signing is required for this build, but no Ed25519 public key is configured"
                    .into(),
            );
        }
        return Ok(());
    }
    let sig_url = derive_sha256_sig_url(sha256_url)
        .ok_or_else(|| "Blocked or invalid SHA256SUMS.txt.sig URL".to_string())?;
    let sig_bytes = fetch_sig_fn(&sig_url)?;
    verifier.verify(sums_bytes, &sig_bytes, public_key)
}

/// Fetches and verifies optional `SHA256SUMS.txt.sig` via `verifier` when `public_key` is
/// configured (non-zero). Skips signature fetch entirely when `public_key` is all zeros.
#[cfg(test)]
pub fn verify_optional_sha256_sums_signature_with<F>(
    sha256_url: &str,
    sums_bytes: &[u8],
    public_key: &[u8; 32],
    verifier: &dyn ReleaseSignatureVerifier,
    fetch_sig_fn: F,
) -> Result<(), String>
where
    F: FnOnce(&str) -> Result<Vec<u8>, String>,
{
    verify_sha256_sums_signature_with_policy(
        sha256_url,
        sums_bytes,
        public_key,
        false,
        verifier,
        fetch_sig_fn,
    )
}
