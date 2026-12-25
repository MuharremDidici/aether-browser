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
pub(super) fn decrypt_bytes_with_entropy(stored: &str, entropy: &[u8]) -> Result<Vec<u8>, String> {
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

#[cfg(unix)]
fn apply_no_follow_flag(opts: &mut std::fs::OpenOptions) {
    use std::os::unix::fs::OpenOptionsExt;
    #[cfg(all(target_os = "linux", any(target_arch = "arm", target_arch = "aarch64")))]
    opts.custom_flags(0o0100000); // O_NOFOLLOW (Linux arm/aarch64)
    #[cfg(all(
        target_os = "linux",
        not(any(target_arch = "arm", target_arch = "aarch64"))
    ))]
    opts.custom_flags(0o0400000); // O_NOFOLLOW (Linux x86/x86_64/etc.)
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd"
    ))]
    opts.custom_flags(0x0100); // O_NOFOLLOW (macOS/BSD)
}

pub(super) fn is_path_user_only_acl_hardened(path: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            return false;
        };
        if meta.file_type().is_symlink() {
            return false;
        }
        let expected = if meta.is_dir() { 0o700 } else { 0o600 };
        // On Linux/macOS, re-verify inode identity through an opened handle without following symlinks.
        let mut opts = std::fs::OpenOptions::new();
        opts.read(true);
        apply_no_follow_flag(&mut opts);
        match opts.open(path) {
            Ok(file) => match file.metadata() {
                Ok(opened) => {
                    opened.dev() == meta.dev()
                        && opened.ino() == meta.ino()
                        && !opened.file_type().is_symlink()
                        && (opened.permissions().mode() & 0o777) == expected
                }
                Err(_) => false,
            },
            Err(_) => false,
        }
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
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let meta = std::fs::symlink_metadata(path)
            .map_err(|e| format!("Failed to inspect metadata on {}: {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "Refusing to modify permissions on symlink {}",
                path.display()
            ));
        }
        let mode = if meta.is_dir() { 0o700 } else { 0o600 };
        let mut opts = std::fs::OpenOptions::new();
        opts.read(true);
        apply_no_follow_flag(&mut opts);
        let file = opts.open(path).map_err(|e| {
            format!(
                "Failed to open {} without following symlinks: {e}",
                path.display()
            )
        })?;
        let opened = file.metadata().map_err(|e| {
            format!(
                "Failed to inspect open handle metadata on {}: {e}",
                path.display()
            )
        })?;
        if opened.dev() != meta.dev() || opened.ino() != meta.ino() {
            return Err(format!(
                "Path {} changed concurrently during permission hardening",
                path.display()
            ));
        }
        file.set_permissions(std::fs::Permissions::from_mode(mode))
            .map_err(|e| {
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
