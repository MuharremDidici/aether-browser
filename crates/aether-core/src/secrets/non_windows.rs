#[cfg(not(test))]
use super::NON_WINDOWS_SECRET_ENCRYPTION_ERR;
#[cfg(test)]
use super::{base64_decode, base64_encode, DPAPI_PREFIX};

#[cfg(test)]
const NON_WIN_ENTROPY_PREFIX: &str = "dpapi-entropy-sim:v1:";

#[cfg(test)]
pub(super) fn encrypt_non_empty(plaintext: &str) -> Result<String, String> {
    if plaintext.starts_with(DPAPI_PREFIX) {
        return Err("Cannot encrypt an already-DPAPI-prefixed value on non-Windows".to_string());
    }
    Ok(plaintext.to_string())
}

#[cfg(not(test))]
pub(super) fn encrypt_non_empty(_plaintext: &str) -> Result<String, String> {
    Err(NON_WINDOWS_SECRET_ENCRYPTION_ERR.to_string())
}

#[cfg(test)]
pub(super) fn decrypt_non_empty(stored: &str) -> Result<String, String> {
    if stored.starts_with(DPAPI_PREFIX) {
        return Err("DPAPI secrets can only be decrypted on Windows".to_string());
    }
    Ok(stored.to_string())
}

#[cfg(not(test))]
pub(super) fn decrypt_non_empty(_stored: &str) -> Result<String, String> {
    Err(NON_WINDOWS_SECRET_ENCRYPTION_ERR.to_string())
}

#[cfg(test)]
pub(super) fn encrypt_bytes_with_entropy(
    plaintext: &[u8],
    entropy: &[u8],
) -> Result<String, String> {
    Ok(format!(
        "{NON_WIN_ENTROPY_PREFIX}{}:{}",
        base64_encode(entropy),
        base64_encode(plaintext)
    ))
}

#[cfg(not(test))]
pub(super) fn encrypt_bytes_with_entropy(
    _plaintext: &[u8],
    _entropy: &[u8],
) -> Result<String, String> {
    Err(NON_WINDOWS_SECRET_ENCRYPTION_ERR.to_string())
}

#[cfg(test)]
pub(super) fn decrypt_bytes_with_entropy(
    stored: &str,
    entropy: &[u8],
) -> Result<Vec<u8>, String> {
    let rest = stored
        .strip_prefix(NON_WIN_ENTROPY_PREFIX)
        .ok_or_else(|| "DPAPI secrets can only be decrypted on Windows".to_string())?;
    let (ent_b64, data_b64) = rest
        .split_once(':')
        .ok_or_else(|| "Malformed simulated DPAPI payload".to_string())?;
    let expected_ent = base64_decode(ent_b64)?;
    if expected_ent.len() != entropy.len()
        || expected_ent
            .iter()
            .zip(entropy.iter())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            != 0
    {
        return Err("DPAPI entropy mismatch".to_string());
    }
    base64_decode(data_b64)
}

#[cfg(not(test))]
pub(super) fn decrypt_bytes_with_entropy(
    _stored: &str,
    _entropy: &[u8],
) -> Result<Vec<u8>, String> {
    Err(NON_WINDOWS_SECRET_ENCRYPTION_ERR.to_string())
}

pub(super) fn is_path_user_only_acl_hardened(path: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let expected = if path.is_dir() { 0o700 } else { 0o600 };
        std::fs::metadata(path)
            .map(|m| (m.permissions().mode() & 0o777) == expected)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        true
    }
}

pub(super) fn harden_path_user_only_acl(path: &std::path::Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if path.is_dir() { 0o700 } else { 0o600 };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(|e| {
            format!(
                "Failed to set {mode:o} permissions on {}: {e}",
                path.display()
            )
        })
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}
