//! OS-backed secret protection for sensitive browser settings (e.g. AI API keys).
//!
//! On Windows, secrets are encrypted using the current-user DPAPI (`CryptProtectData` /
//! `CryptUnprotectData` with `CRYPTPROTECT_UI_FORBIDDEN`) and encoded as `"dpapi:v1:<base64>"`.
//! Non-Windows platforms provide a clean pass-through fallback.

pub const DPAPI_PREFIX: &str = "dpapi:v1:";

use zeroize::Zeroize;

/// Zeroizes a mutable byte slice so secret material is not left in freed heap memory.
pub fn zeroize_bytes(buf: &mut [u8]) {
    buf.zeroize();
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ZeroizingBytes(pub(crate) Vec<u8>);

impl Drop for ZeroizingBytes {
    fn drop(&mut self) {
        self.0.zeroize();
    }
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

#[cfg(windows)]
mod platform {
    use super::{base64_decode, base64_encode, DPAPI_PREFIX};
    use core::ffi::c_void;
    use std::ptr;

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            p_data_in: *const DataBlob,
            sz_data_descr: *const u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *mut c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;

        fn CryptUnprotectData(
            p_data_in: *const DataBlob,
            ppsz_data_descr: *mut *mut u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *mut c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
        fn GetLastError() -> u32;
    }

    struct LocalBlobGuard {
        blob: DataBlob,
        zeroize_on_drop: bool,
    }

    impl Drop for LocalBlobGuard {
        fn drop(&mut self) {
            if !self.blob.pb_data.is_null() {
                if self.zeroize_on_drop && self.blob.cb_data > 0 {
                    let len = self.blob.cb_data as usize;
                    // SAFETY: `pb_data` was allocated by CryptUnprotectData with `cb_data` bytes.
                    let slice = unsafe { std::slice::from_raw_parts_mut(self.blob.pb_data, len) };
                    crate::secrets::zeroize_bytes(slice);
                }
                // SAFETY: `pb_data` was allocated via LocalAlloc by DPAPI and is non-null.
                unsafe {
                    LocalFree(self.blob.pb_data.cast());
                }
                self.blob.pb_data = ptr::null_mut();
                self.blob.cb_data = 0;
            }
        }
    }

    fn protect_bytes(bytes: &[u8], entropy: Option<&[u8]>) -> Result<String, String> {
        let cb_data = u32::try_from(bytes.len())
            .map_err(|_| "Secret exceeds maximum DPAPI input length".to_string())?;
        let in_blob = DataBlob {
            cb_data,
            pb_data: bytes.as_ptr() as *mut u8,
        };
        let entropy_blob = match entropy {
            Some(ent) => {
                let cb_ent = u32::try_from(ent.len())
                    .map_err(|_| "DPAPI entropy exceeds maximum length".to_string())?;
                Some(DataBlob {
                    cb_data: cb_ent,
                    pb_data: ent.as_ptr() as *mut u8,
                })
            }
            None => None,
        };
        let entropy_ptr = entropy_blob
            .as_ref()
            .map_or(ptr::null(), |b| b as *const DataBlob);
        let mut out_blob = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };

        // SAFETY: `in_blob` and optional `entropy_blob` point to valid immutable slices for the call
        // duration, and `out_blob` is populated by CryptProtectData and freed by `LocalBlobGuard`.
        let ok = unsafe {
            CryptProtectData(
                &in_blob,
                ptr::null(),
                entropy_ptr,
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 {
            // SAFETY: Win32 thread-local last error query.
            let code = unsafe { GetLastError() };
            return Err(format!("CryptProtectData failed with Win32 error {code}"));
        }

        let guard = LocalBlobGuard {
            blob: out_blob,
            zeroize_on_drop: false,
        };
        let len = guard.blob.cb_data as usize;
        if guard.blob.pb_data.is_null() && len > 0 {
            return Err("CryptProtectData returned null buffer".to_string());
        }
        // SAFETY: `CryptProtectData` succeeded and returned `cb_data` bytes in `pb_data`.
        let cipher = if len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(guard.blob.pb_data, len) }
        };
        Ok(format!("{DPAPI_PREFIX}{}", base64_encode(cipher)))
    }

    fn unprotect_bytes(stored: &str, entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
        let b64 = stored
            .strip_prefix(DPAPI_PREFIX)
            .ok_or_else(|| "Unrecognized secret format (expected dpapi:v1: prefix)".to_string())?;
        let cipher = base64_decode(b64)?;
        let cb_data = u32::try_from(cipher.len())
            .map_err(|_| "Ciphertext exceeds maximum DPAPI input length".to_string())?;
        let in_blob = DataBlob {
            cb_data,
            pb_data: cipher.as_ptr() as *mut u8,
        };
        let entropy_blob = match entropy {
            Some(ent) => {
                let cb_ent = u32::try_from(ent.len())
                    .map_err(|_| "DPAPI entropy exceeds maximum length".to_string())?;
                Some(DataBlob {
                    cb_data: cb_ent,
                    pb_data: ent.as_ptr() as *mut u8,
                })
            }
            None => None,
        };
        let entropy_ptr = entropy_blob
            .as_ref()
            .map_or(ptr::null(), |b| b as *const DataBlob);
        let mut out_blob = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };

        // SAFETY: `in_blob` and optional `entropy_blob` point to valid immutable slices for the call
        // duration; `out_blob` receives DPAPI-allocated plaintext bytes freed & zeroized by `LocalBlobGuard`.
        let ok = unsafe {
            CryptUnprotectData(
                &in_blob,
                ptr::null_mut(),
                entropy_ptr,
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 {
            // SAFETY: Win32 thread-local last error query.
            let code = unsafe { GetLastError() };
            return Err(format!("CryptUnprotectData failed with Win32 error {code}"));
        }

        let guard = LocalBlobGuard {
            blob: out_blob,
            zeroize_on_drop: true,
        };
        let len = guard.blob.cb_data as usize;
        if guard.blob.pb_data.is_null() && len > 0 {
            return Err("CryptUnprotectData returned null buffer".to_string());
        }
        // SAFETY: `CryptUnprotectData` succeeded and returned `cb_data` bytes in `pb_data`.
        let plain = if len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(guard.blob.pb_data, len) }
        };
        Ok(plain.to_vec())
    }

    pub(super) fn encrypt_non_empty(plaintext: &str) -> Result<String, String> {
        protect_bytes(plaintext.as_bytes(), None)
    }

    pub(super) fn decrypt_non_empty(stored: &str) -> Result<String, String> {
        let mut plain = unprotect_bytes(stored, None)?;
        let out = String::from_utf8(plain.clone())
            .map_err(|e| format!("Decrypted secret is not valid UTF-8: {e}"));
        crate::secrets::zeroize_bytes(&mut plain);
        out
    }

    pub(super) fn encrypt_bytes_with_entropy(
        plaintext: &[u8],
        entropy: &[u8],
    ) -> Result<String, String> {
        protect_bytes(plaintext, Some(entropy))
    }

    pub(super) fn decrypt_bytes_with_entropy(
        stored: &str,
        entropy: &[u8],
    ) -> Result<Vec<u8>, String> {
        unprotect_bytes(stored, Some(entropy))
    }
}

#[cfg(not(windows))]
mod platform {
    use super::{base64_decode, base64_encode, DPAPI_PREFIX};
    use std::sync::Once;

    const NON_WIN_ENTROPY_PREFIX: &str = "dpapi-entropy-sim:v1:";
    static NON_WINDOWS_WARN_ONCE: Once = Once::new();

    pub(super) fn encrypt_non_empty(plaintext: &str) -> Result<String, String> {
        if plaintext.starts_with(DPAPI_PREFIX) {
            return Err(
                "Cannot encrypt an already-DPAPI-prefixed value on non-Windows".to_string(),
            );
        }
        NON_WINDOWS_WARN_ONCE.call_once(|| {
            eprintln!(
                "[aether-core][SECURITY WARNING] DPAPI secret encryption is unavailable on non-Windows platforms; secrets are stored without OS-level encryption."
            );
        });
        Ok(plaintext.to_string())
    }

    pub(super) fn decrypt_non_empty(stored: &str) -> Result<String, String> {
        if stored.starts_with(DPAPI_PREFIX) {
            return Err("DPAPI secrets can only be decrypted on Windows".to_string());
        }
        Ok(stored.to_string())
    }

    pub(super) fn encrypt_bytes_with_entropy(
        plaintext: &[u8],
        entropy: &[u8],
    ) -> Result<String, String> {
        NON_WINDOWS_WARN_ONCE.call_once(|| {
            eprintln!(
                "[aether-core][SECURITY WARNING] DPAPI secret encryption is unavailable on non-Windows platforms; using test-only entropy-bound encoding."
            );
        });
        Ok(format!(
            "{NON_WIN_ENTROPY_PREFIX}{}:{}",
            base64_encode(entropy),
            base64_encode(plaintext)
        ))
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_roundtrip_and_validation() {
        for sample in [
            b"".as_slice(),
            b"a",
            b"ab",
            b"abc",
            b"sk-ant-api03-secret-key-987654321",
            &[0u8, 1, 2, 254, 255],
        ] {
            let enc = base64_encode(sample);
            let dec = base64_decode(&enc).unwrap();
            assert_eq!(dec, sample);
        }
        assert!(base64_decode("abc").is_err());
        assert!(base64_decode("ab==cd==").is_err());
        assert!(base64_decode("ab*d").is_err());
    }

    #[test]
    fn encrypt_decrypt_roundtrip_empty_and_non_empty() {
        assert_eq!(encrypt_secret("").unwrap(), "");
        assert_eq!(decrypt_secret("").unwrap(), "");

        let raw = "sk-live-aether-dpapi-test-1234567890!";
        let sealed = encrypt_secret(raw).unwrap();
        #[cfg(windows)]
        {
            assert!(sealed.starts_with(DPAPI_PREFIX));
            assert!(!sealed.contains(raw));
            assert!(decrypt_secret("not-prefixed").is_err());
            assert!(decrypt_secret("dpapi:v1:!!!").is_err());
        }
        #[cfg(not(windows))]
        {
            assert!(decrypt_secret("dpapi:v1:abc").is_err());
        }
        let unsealed = decrypt_secret(&sealed).unwrap();
        assert_eq!(unsealed, raw);
    }

    #[test]
    fn zeroize_bytes_wipes_plaintext_buffers() {
        let mut buf = b"super-secret-api-key".to_vec();
        zeroize_bytes(&mut buf);
        assert!(buf.iter().all(|&b| b == 0));

        let mut z = ZeroizingBytes(b"another-secret".to_vec());
        let ptr = z.0.as_ptr();
        let len = z.0.len();
        assert_eq!(len, 14);
        assert!(!ptr.is_null());
        z.0[0] = b'X';
        drop(z);
    }

    #[test]
    fn entropy_bound_bytes_roundtrip_and_reject_wrong_entropy() {
        let secret = b"0123456789abcdef0123456789abcdef";
        let entropy = b"aether-vault:hello-dpapi-v1:test-salt:profile";
        let wrong_entropy = b"aether-vault:hello-dpapi-v1:other-salt:profile";

        let sealed = encrypt_secret_bytes_with_entropy(secret, entropy).unwrap();
        #[cfg(windows)]
        assert!(sealed.starts_with(DPAPI_PREFIX));

        let unsealed = decrypt_secret_bytes_with_entropy(&sealed, entropy).unwrap();
        assert_eq!(unsealed.as_slice(), secret);

        assert!(decrypt_secret_bytes_with_entropy(&sealed, wrong_entropy).is_err());
        assert!(decrypt_secret_bytes_with_entropy("", entropy).is_err());
    }
}
