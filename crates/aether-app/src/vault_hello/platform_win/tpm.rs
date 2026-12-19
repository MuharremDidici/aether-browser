//! Hardware-backed TPM Platform Crypto Provider (CNG) seal/unseal/delete operations.

use crate::vault_hello::{
    localized_hello_prompt_message, zeroize_bytes, TpmSealError, HELLO_TPM_ENVELOPE_PREFIX,
};
use base64::Engine as _;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use windows::core::PCWSTR;
use windows::Win32::Security::Cryptography::{
    NCryptDecrypt, NCryptDeleteKey, NCryptFreeObject, NCryptOpenKey, NCryptOpenStorageProvider,
    NCryptSetProperty, AT_KEYEXCHANGE, BCRYPT_OAEP_PADDING_INFO, BCRYPT_SHA256_ALGORITHM,
    MS_PLATFORM_CRYPTO_PROVIDER, NCRYPT_FLAGS, NCRYPT_HANDLE, NCRYPT_KEY_HANDLE,
    NCRYPT_PAD_OAEP_FLAG, NCRYPT_PROV_HANDLE, NCRYPT_UI_FORCE_HIGH_PROTECTION_FLAG,
    NCRYPT_UI_POLICY, NCRYPT_UI_POLICY_PROPERTY, NCRYPT_UI_PROTECT_KEY_FLAG,
    NCRYPT_WINDOW_HANDLE_PROPERTY,
};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

struct NCryptProvGuard(NCRYPT_PROV_HANDLE);

impl Drop for NCryptProvGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Frees CNG storage provider handle acquired via `NCryptOpenStorageProvider`.
            let _ = unsafe { NCryptFreeObject(NCRYPT_HANDLE(self.0 .0)) };
            self.0 = NCRYPT_PROV_HANDLE::default();
        }
    }
}

struct NCryptKeyGuard(NCRYPT_KEY_HANDLE);

impl NCryptKeyGuard {
    fn disarm(mut self) -> NCRYPT_KEY_HANDLE {
        let h = self.0;
        self.0 = NCRYPT_KEY_HANDLE::default();
        h
    }
}

impl Drop for NCryptKeyGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Frees CNG key handle acquired via `NCryptCreatePersistedKey` / `NCryptOpenKey`.
            let _ = unsafe { NCryptFreeObject(NCRYPT_HANDLE(self.0 .0)) };
            self.0 = NCRYPT_KEY_HANDLE::default();
        }
    }
}

fn to_wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(in crate::vault_hello) const TPM_UI_POLICY_VERSION: u32 = 1;

/// Preferred `NCRYPT_UI_POLICY.dwFlags` order: require high-protection user consent first,
/// falling back only to standard `NCRYPT_UI_PROTECT_KEY_FLAG` if the TPM KSP rejects high
/// protection. Never falls back to silent/unprotected key usage.
pub(in crate::vault_hello) fn tpm_ui_policy_candidates() -> [u32; 2] {
    [
        NCRYPT_UI_PROTECT_KEY_FLAG | NCRYPT_UI_FORCE_HIGH_PROTECTION_FLAG,
        NCRYPT_UI_PROTECT_KEY_FLAG,
    ]
}

#[cfg_attr(test, allow(dead_code))]
pub(in crate::vault_hello) fn tpm_finalize_key_flags() -> NCRYPT_FLAGS {
    NCRYPT_FLAGS(0)
}

pub(in crate::vault_hello) fn tpm_open_key_flags() -> NCRYPT_FLAGS {
    NCRYPT_FLAGS(0)
}

pub(in crate::vault_hello) fn tpm_decrypt_flags() -> NCRYPT_FLAGS {
    NCRYPT_PAD_OAEP_FLAG
}

fn bind_tpm_window_handle(key: NCRYPT_KEY_HANDLE) {
    // SAFETY: Queries current foreground HWND for parenting the OS CNG user-presence prompt.
    let hwnd = unsafe { GetForegroundWindow() };
    if !hwnd.0.is_null() {
        let hwnd_bytes = (hwnd.0 as usize).to_ne_bytes();
        // SAFETY: `key` is a live CNG key handle and `hwnd_bytes` stores a valid `HWND` value.
        let _ = unsafe {
            NCryptSetProperty(
                NCRYPT_HANDLE(key.0),
                NCRYPT_WINDOW_HANDLE_PROPERTY,
                &hwnd_bytes,
                NCRYPT_FLAGS(0),
            )
        };
    }
}

fn bind_tpm_ui_policy(key: NCRYPT_KEY_HANDLE) -> Result<(), String> {
    let title_w = to_wide_z("Aether Password Vault");
    let friendly_w = to_wide_z("Aether Browser Vault Key");
    let desc_w = to_wide_z(localized_hello_prompt_message());
    let mut last_err = String::new();

    for dw_flags in tpm_ui_policy_candidates() {
        let policy = NCRYPT_UI_POLICY {
            dwVersion: TPM_UI_POLICY_VERSION,
            dwFlags: dw_flags,
            pszCreationTitle: PCWSTR(title_w.as_ptr()),
            pszFriendlyName: PCWSTR(friendly_w.as_ptr()),
            pszDescription: PCWSTR(desc_w.as_ptr()),
        };
        // SAFETY: `policy` is a `#[repr(C)]` `NCRYPT_UI_POLICY` struct whose UTF-16 string
        // pointers remain valid for the duration of the synchronous `NCryptSetProperty` call.
        let policy_bytes = unsafe {
            std::slice::from_raw_parts(
                (&policy as *const NCRYPT_UI_POLICY).cast::<u8>(),
                size_of::<NCRYPT_UI_POLICY>(),
            )
        };
        // SAFETY: Sets `NCRYPT_UI_POLICY_PROPERTY` on the unfinalized TPM CNG key so every
        // private-key decrypt enforces OS user-presence verification (no silent bypass).
        match unsafe {
            NCryptSetProperty(
                NCRYPT_HANDLE(key.0),
                NCRYPT_UI_POLICY_PROPERTY,
                policy_bytes,
                NCRYPT_FLAGS(0),
            )
        } {
            Ok(()) => return Ok(()),
            Err(e) => last_err = format!("{e}"),
        }
    }
    Err(format!(
        "Failed binding TPM-CNG user-presence UI policy: {last_err}"
    ))
}

pub(in crate::vault_hello) fn try_seal_tpm_cng(
    key_name: &str,
    payload: &[u8],
) -> Result<String, TpmSealError> {
    // Unit tests run non-interactively; avoid popping a modal Windows CNG protection dialog
    // during `cargo test` while exercising `seal_hello_key` roundtrip via DPAPI fallback.
    #[cfg(test)]
    {
        let _ = (
            key_name,
            payload,
            bind_tpm_window_handle,
            bind_tpm_ui_policy,
        );
        Err(TpmSealError::Unavailable(
            "Interactive TPM-CNG UI policy prompt skipped in unit tests".to_string(),
        ))
    }

    #[cfg(not(test))]
    {
        use windows::Win32::Security::Cryptography::{
            NCryptCreatePersistedKey, NCryptEncrypt, NCryptFinalizeKey, BCRYPT_RSA_ALGORITHM,
            NCRYPT_LENGTH_PROPERTY, NCRYPT_OVERWRITE_KEY_FLAG,
        };

        let classify_hresult = |context: &str, e: windows::core::Error| {
            crate::vault_hello::classify_tpm_seal_hresult(context, e.code().0 as u32)
        };

        let mut prov = NCRYPT_PROV_HANDLE::default();
        // SAFETY: Opens the Windows Platform Crypto Provider (TPM KSP).
        unsafe { NCryptOpenStorageProvider(&mut prov, MS_PLATFORM_CRYPTO_PROVIDER, 0) }
            .map_err(|e| classify_hresult("TPM KSP unavailable", e))?;
        let prov_guard = NCryptProvGuard(prov);

        let key_name_w = to_wide_z(key_name);
        let mut key = NCRYPT_KEY_HANDLE::default();
        // SAFETY: Creates a persisted non-exportable RSA key in the user's TPM KSP.
        unsafe {
            NCryptCreatePersistedKey(
                prov_guard.0,
                &mut key,
                BCRYPT_RSA_ALGORITHM,
                PCWSTR(key_name_w.as_ptr()),
                AT_KEYEXCHANGE,
                NCRYPT_OVERWRITE_KEY_FLAG,
            )
        }
        .map_err(|e| classify_hresult("Failed creating TPM-CNG key", e))?;
        let key_guard = NCryptKeyGuard(key);

        let key_bits: [u8; 4] = 2048u32.to_ne_bytes();
        // SAFETY: Sets RSA-2048 bit length property on the pending CNG key handle.
        unsafe {
            NCryptSetProperty(
                NCRYPT_HANDLE(key_guard.0 .0),
                NCRYPT_LENGTH_PROPERTY,
                &key_bits,
                NCRYPT_FLAGS(0),
            )
        }
        .map_err(|e| {
            TpmSealError::Failed(format!("Failed setting TPM-CNG RSA-2048 length: {e}"))
        })?;

        bind_tpm_window_handle(key_guard.0);
        bind_tpm_ui_policy(key_guard.0).map_err(TpmSealError::Failed)?;

        // SAFETY: Finalizes the hardware-backed RSA key with interactive OS user-presence
        // protection enforced by `NCRYPT_UI_POLICY` (no `NCRYPT_SILENT_FLAG` bypass).
        unsafe { NCryptFinalizeKey(key_guard.0, tpm_finalize_key_flags()) }
            .map_err(|e| TpmSealError::Failed(format!("Failed finalizing TPM-CNG key: {e}")))?;

        let padding = BCRYPT_OAEP_PADDING_INFO {
            pszAlgId: BCRYPT_SHA256_ALGORITHM,
            pbLabel: ptr::null_mut(),
            cbLabel: 0,
        };
        let pad_ptr = (&padding as *const BCRYPT_OAEP_PADDING_INFO).cast::<c_void>();
        let mut out_len: u32 = 0;

        // SAFETY: Sizing query for RSA-OAEP SHA-256 public-key encryption on `key_guard`.
        unsafe {
            NCryptEncrypt(
                key_guard.0,
                Some(payload),
                Some(pad_ptr),
                None,
                &mut out_len,
                NCRYPT_PAD_OAEP_FLAG,
            )
        }
        .map_err(|e| TpmSealError::Failed(format!("TPM-CNG OAEP sizing failed: {e}")))?;

        let mut cipher = vec![0u8; out_len as usize];
        // SAFETY: `cipher` is sized to `out_len` bytes as returned by `NCryptEncrypt`.
        unsafe {
            NCryptEncrypt(
                key_guard.0,
                Some(payload),
                Some(pad_ptr),
                Some(&mut cipher),
                &mut out_len,
                NCRYPT_PAD_OAEP_FLAG,
            )
        }
        .map_err(|e| TpmSealError::Failed(format!("TPM-CNG OAEP encryption failed: {e}")))?;
        cipher.truncate(out_len as usize);

        let encoded = base64::engine::general_purpose::STANDARD.encode(&cipher);
        Ok(format!("{HELLO_TPM_ENVELOPE_PREFIX}{encoded}"))
    }
}

pub(in crate::vault_hello) fn try_unseal_tpm_cng(
    key_name: &str,
    sealed: &str,
) -> Result<Vec<u8>, String> {
    let b64 = sealed
        .strip_prefix(HELLO_TPM_ENVELOPE_PREFIX)
        .ok_or_else(|| "Unrecognized TPM-CNG sealed envelope prefix".to_string())?;
    let cipher = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|e| format!("Invalid base64 in TPM-CNG sealed key: {e}"))?;

    let mut prov = NCRYPT_PROV_HANDLE::default();
    // SAFETY: Opens the Windows Platform Crypto Provider (TPM KSP).
    unsafe { NCryptOpenStorageProvider(&mut prov, MS_PLATFORM_CRYPTO_PROVIDER, 0) }
        .map_err(|e| format!("TPM KSP unavailable for unseal: {e}"))?;
    let prov_guard = NCryptProvGuard(prov);

    let key_name_w = to_wide_z(key_name);
    let mut key = NCRYPT_KEY_HANDLE::default();
    // SAFETY: Opens the persisted TPM key without `NCRYPT_SILENT_FLAG` so OS user-presence
    // UI protection bound via `NCRYPT_UI_POLICY` is enforced on private-key decryption.
    unsafe {
        NCryptOpenKey(
            prov_guard.0,
            &mut key,
            PCWSTR(key_name_w.as_ptr()),
            AT_KEYEXCHANGE,
            tpm_open_key_flags(),
        )
    }
    .map_err(|e| format!("Failed opening TPM-CNG key: {e}"))?;
    let key_guard = NCryptKeyGuard(key);

    bind_tpm_window_handle(key_guard.0);

    let padding = BCRYPT_OAEP_PADDING_INFO {
        pszAlgId: BCRYPT_SHA256_ALGORITHM,
        pbLabel: ptr::null_mut(),
        cbLabel: 0,
    };
    let pad_ptr = (&padding as *const BCRYPT_OAEP_PADDING_INFO).cast::<c_void>();
    let mut out_len: u32 = 0;

    // SAFETY: Sizing query for RSA-OAEP SHA-256 decryption without `NCRYPT_SILENT_FLAG`.
    unsafe {
        NCryptDecrypt(
            key_guard.0,
            Some(&cipher),
            Some(pad_ptr),
            None,
            &mut out_len,
            tpm_decrypt_flags(),
        )
    }
    .map_err(|e| format!("TPM-CNG OAEP decrypt sizing failed: {e}"))?;

    let mut plain = vec![0u8; out_len as usize];
    // SAFETY: `plain` is sized to `out_len` bytes as returned by `NCryptDecrypt`;
    // omitting `NCRYPT_SILENT_FLAG` enforces OS user-presence verification on decrypt.
    if let Err(e) = unsafe {
        NCryptDecrypt(
            key_guard.0,
            Some(&cipher),
            Some(pad_ptr),
            Some(&mut plain),
            &mut out_len,
            tpm_decrypt_flags(),
        )
    } {
        zeroize_bytes(&mut plain);
        return Err(format!("TPM-CNG OAEP decryption failed: {e}"));
    }
    plain.truncate(out_len as usize);
    Ok(plain)
}

pub(in crate::vault_hello) fn delete_tpm_cng_key(key_name: &str) {
    let mut prov = NCRYPT_PROV_HANDLE::default();
    // SAFETY: Opens the Windows Platform Crypto Provider (TPM KSP) to locate the persisted key.
    if unsafe { NCryptOpenStorageProvider(&mut prov, MS_PLATFORM_CRYPTO_PROVIDER, 0) }.is_err() {
        return;
    }
    let prov_guard = NCryptProvGuard(prov);
    let key_name_w = to_wide_z(key_name);
    let mut key = NCRYPT_KEY_HANDLE::default();
    // SAFETY: Opens the persisted TPM key by null-terminated UTF-16 name prior to deletion.
    if unsafe {
        NCryptOpenKey(
            prov_guard.0,
            &mut key,
            PCWSTR(key_name_w.as_ptr()),
            AT_KEYEXCHANGE,
            NCRYPT_FLAGS(0),
        )
    }
    .is_ok()
    {
        let guard = NCryptKeyGuard(key);
        // SAFETY: On success `NCryptDeleteKey` frees the handle; disarm guard so we don't double-free.
        if unsafe { NCryptDeleteKey(guard.0, 0) }.is_ok() {
            let _ = guard.disarm();
        }
    }
}
