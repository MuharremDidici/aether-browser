//! OS-backed secret protection for sensitive browser settings (e.g. AI API keys).
//!
//! On Windows, secrets are encrypted using the current-user DPAPI (`CryptProtectData` /
//! `CryptUnprotectData` with `CRYPTPROTECT_UI_FORBIDDEN`) and encoded as `"dpapi:v1:<base64>"`.
//! Non-Windows release builds fail closed without OS secret encryption; test-only builds
//! provide an isolated simulation fallback.

#[cfg(not(windows))]
mod non_windows;
#[cfg(windows)]
mod windows;

#[cfg(test)]
mod tests;

#[cfg(not(windows))]
use non_windows as platform;
#[cfg(windows)]
use windows as platform;

pub(crate) const DPAPI_PREFIX: &str = "dpapi:v1:";

#[cfg(any(test, not(windows)))]
pub(crate) const NON_WINDOWS_SECRET_ENCRYPTION_ERR: &str =
    "OS secret encryption is required on this platform; plaintext fallback is disabled in release builds";

use std::path::Path;
use zeroize::Zeroize;

/// Zeroizes a mutable byte slice so secret material is not left in freed heap memory.
pub fn zeroize_bytes(buf: &mut [u8]) {
    buf.zeroize();
}

/// Zeroizes a mutable `String` in place so secret material is not left in freed heap memory.
pub fn zeroize_string_in_place(s: &mut String) {
    s.zeroize();
}

/// Returns `true` if `value` is encoded with the `"dpapi:v1:"` envelope.
pub fn is_encrypted_secret(value: &str) -> bool {
    value.starts_with(DPAPI_PREFIX)
}

/// Encrypts a secret string for at-rest storage.
///
/// Empty strings are preserved as `""` so unset API keys do not produce ciphertext blobs.
pub fn encrypt_secret(plaintext: &str) -> Result<String, String> {
    if plaintext.is_empty() {
        return Ok(String::new());
    }
    platform::encrypt_non_empty(plaintext)
}

/// Decrypts an at-rest secret string.
///
/// Empty strings return `""`. On Windows, non-empty values must carry the `"dpapi:v1:"` prefix.
pub fn decrypt_secret(stored: &str) -> Result<String, String> {
    if stored.is_empty() {
        return Ok(String::new());
    }
    platform::decrypt_non_empty(stored)
}

/// Encrypts arbitrary secret bytes with optional DPAPI entropy binding (`CRYPTPROTECT_UI_FORBIDDEN`).
pub fn encrypt_secret_bytes_with_entropy(
    plaintext: &[u8],
    entropy: &[u8],
) -> Result<String, String> {
    platform::encrypt_bytes_with_entropy(plaintext, entropy)
}

/// Decrypts secret bytes previously sealed by `encrypt_secret_bytes_with_entropy`, verifying `entropy`.
pub fn decrypt_secret_bytes_with_entropy(stored: &str, entropy: &[u8]) -> Result<Vec<u8>, String> {
    if stored.is_empty() {
        return Err("Encrypted secret payload is empty".to_string());
    }
    platform::decrypt_bytes_with_entropy(stored, entropy)
}

/// Hardens `path` so only the current OS user (and `LOCAL SYSTEM` on Windows) can access it,
/// without walking existing child trees.
///
/// - On Windows: sets a protected NTFS DACL granting `FILE_ALL_ACCESS` strictly to the current
///   process token `TokenUser` SID and `LOCAL SYSTEM` directly on the single object handle via
///   `SetKernelObjectSecurity` (O(1), never walking existing subdirectories). Directories preserve
///   `(OI)(CI)` (`SUB_CONTAINERS_AND_OBJECTS_INHERIT`) so newly created children (e.g. WebView2
///   `Cache_Data`) inherit user/SYSTEM access; files use strictly non-inheriting `NO_INHERITANCE`.
/// - On Unix: sets `0o700` for directories and `0o600` for files.
pub fn harden_path_user_only_acl(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("Path does not exist: {}", path.display()));
    }
    platform::harden_path_user_only_acl(path)
}

/// Returns `true` if `path` already has the expected user-only ACL applied
/// (`(OI)(CI)` on directories, `NO_INHERITANCE` on files on Windows; `0o700`/`0o600` on Unix).
pub fn is_path_user_only_acl_hardened(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    platform::is_path_user_only_acl_hardened(path)
}

/// Applies `harden_path_user_only_acl(path)` only if `path` is not already hardened.
///
/// Returns `Ok(true)` if the ACL was updated, or `Ok(false)` if it was already hardened
/// (making repeat startup checks O(1) without modifying NTFS descriptors).
pub fn harden_path_user_only_acl_if_needed(path: &Path) -> Result<bool, String> {
    if !path.exists() {
        return Err(format!("Path does not exist: {}", path.display()));
    }
    if platform::is_path_user_only_acl_hardened(path) {
        return Ok(false);
    }
    platform::harden_path_user_only_acl(path)?;
    Ok(true)
}

pub(crate) fn base64_encode(input: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(input)
}

pub(crate) fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    base64::engine::general_purpose::STANDARD
        .decode(trimmed)
        .map_err(|e| format!("Invalid base64 input: {e}"))
}
