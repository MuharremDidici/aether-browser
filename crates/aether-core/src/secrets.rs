//! OS-backed secret protection for sensitive browser settings (e.g. AI API keys).
//!
//! On Windows, secrets are encrypted using the current-user DPAPI (`CryptProtectData` /
//! `CryptUnprotectData` with `CRYPTPROTECT_UI_FORBIDDEN`) and encoded as `"dpapi:v1:<base64>"`.
//! Non-Windows platforms provide a clean pass-through fallback.

pub const DPAPI_PREFIX: &str = "dpapi:v1:";

/// Volatile-zeroizes a mutable byte slice so secret material is not left in freed heap memory.
pub(crate) fn zeroize_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        // SAFETY: `b` is a valid mutable reference to an element inside `buf`.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct ZeroizingBytes(pub(crate) Vec<u8>);

impl Drop for ZeroizingBytes {
    fn drop(&mut self) {
        zeroize_bytes(&mut self.0);
        self.0.clear();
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

    pub(super) fn encrypt_non_empty(plaintext: &str) -> Result<String, String> {
        let bytes = plaintext.as_bytes();
        let cb_data = u32::try_from(bytes.len())
            .map_err(|_| "Secret exceeds maximum DPAPI input length".to_string())?;
        let in_blob = DataBlob {
            cb_data,
            pb_data: bytes.as_ptr() as *mut u8,
        };
        let mut out_blob = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };

        // SAFETY: `in_blob` points to valid immutable slice bytes for the duration of the call,
        // and `out_blob` is a valid mutable DataBlob populated by CryptProtectData.
        let ok = unsafe {
            CryptProtectData(
                &in_blob,
                ptr::null(),
                ptr::null(),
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

    pub(super) fn decrypt_non_empty(stored: &str) -> Result<String, String> {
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
        let mut out_blob = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };

        // SAFETY: `in_blob` points to valid `cipher` bytes for the call duration;
        // `out_blob` receives DPAPI-allocated plaintext bytes freed by `LocalBlobGuard`.
        let ok = unsafe {
            CryptUnprotectData(
                &in_blob,
                ptr::null_mut(),
                ptr::null(),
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
        std::str::from_utf8(plain)
            .map(str::to_owned)
            .map_err(|e| format!("Decrypted secret is not valid UTF-8: {e}"))
    }
}

#[cfg(not(windows))]
mod platform {
    use super::DPAPI_PREFIX;
    use std::sync::Once;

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
}

const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn base64_encode(input: &[u8]) -> String {
    if input.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = if chunk.len() > 1 { chunk[1] } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] } else { 0 };

        out.push(B64_ALPHABET[(b0 >> 2) as usize] as char);
        out.push(B64_ALPHABET[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64_ALPHABET[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64_ALPHABET[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub(crate) fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let bytes = trimmed.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return Err("Invalid base64 length".to_string());
    }

    let decode_char = |c: u8| -> Result<u8, String> {
        match c {
            b'A'..=b'Z' => Ok(c - b'A'),
            b'a'..=b'z' => Ok(c - b'a' + 26),
            b'0'..=b'9' => Ok(c - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("Invalid base64 character: '{}'", c as char)),
        }
    };

    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let (chunks, _) = bytes.as_chunks::<4>();
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_last = idx + 1 == chunks.len();
        let pad_count = chunk.iter().filter(|&&b| b == b'=').count();
        if pad_count > 0 && !is_last {
            return Err("Unexpected base64 padding before end".to_string());
        }
        if pad_count > 2
            || (pad_count == 1 && chunk[3] != b'=')
            || (pad_count == 2 && (chunk[2] != b'=' || chunk[3] != b'='))
        {
            return Err("Invalid base64 padding".to_string());
        }

        let v0 = decode_char(chunk[0])?;
        let v1 = decode_char(chunk[1])?;
        out.push((v0 << 2) | (v1 >> 4));

        if chunk[2] != b'=' {
            let v2 = decode_char(chunk[2])?;
            out.push((v1 << 4) | (v2 >> 2));
            if chunk[3] != b'=' {
                let v3 = decode_char(chunk[3])?;
                out.push((v2 << 6) | v3);
            }
        }
    }
    Ok(out)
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
}
