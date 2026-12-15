//! Windows Hello / OS user-consent verification and DPAPI vault-identity key wrapping
//! (`vault.hello.json`) for Password Vault Pro.

use crate::locale_strings::current_global_locale;
use aether_core::models::{now_millis, VaultHelloStatus, VaultStatus};
use aether_core::secrets::{
    decrypt_secret_bytes_with_entropy, encrypt_secret_bytes_with_entropy, zeroize_bytes,
};
use aether_core::storage::write_bytes_atomic;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};

pub const VAULT_HELLO_FILE: &str = "vault.hello.json";
const HELLO_DPAPI_CONTEXT_PREFIX: &[u8] = b"aether-vault:hello-dpapi-v1:";
const HELLO_PAYLOAD_MAGIC: &[u8; 15] = b"AETHER-HELLO-V1";
const HELLO_PAYLOAD_LEN: usize = 15 + 32 + 32;
const HELLO_RECORD_VERSION: u32 = 1;

static CACHED_OS_AVAILABILITY: AtomicU8 = AtomicU8::new(0);
const AVAIL_UNAVAILABLE: u8 = 1;
const AVAIL_WINDOWS_HELLO: u8 = 2;
const AVAIL_CRED_UI: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelloVerificationOutcome {
    Verified,
    Canceled,
    AuthError,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelloAvailability {
    pub available: bool,
    pub biometric_type: &'static str,
    pub unavailable_reason: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultHelloRecord {
    pub version: u32,
    pub vault_salt_sha256: String,
    pub sealed_key: String,
    pub created_at: u64,
    #[serde(default)]
    pub clear_on_lock: bool,
}

/// 32-byte key wrapper that zeroizes its contents immediately on `Drop`.
pub struct ZeroizedKey(pub [u8; 32]);

impl Drop for ZeroizedKey {
    fn drop(&mut self) {
        zeroize_bytes(&mut self.0);
    }
}

/// Volatile-zeroizes every element of a UTF-16 buffer via `zeroize_bytes`.
pub fn zeroize_utf16_buf(buf: &mut [u16]) {
    if buf.is_empty() {
        return;
    }
    // SAFETY: Any `[u16]` slice is valid as a mutable `[u8]` slice of `size_of_val(buf)` bytes.
    let raw = unsafe {
        std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), std::mem::size_of_val(buf))
    };
    zeroize_bytes(raw);
}

/// RAII wrapper for sensitive UTF-16 credential buffers that volatile-zeroizes on `Drop`.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) struct ZeroizedUtf16Buf(pub(crate) Vec<u16>);

impl ZeroizedUtf16Buf {
    #[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
    pub(crate) fn new_zeroed(len: usize) -> Self {
        Self(vec![0u16; len])
    }
}

impl Drop for ZeroizedUtf16Buf {
    fn drop(&mut self) {
        zeroize_utf16_buf(&mut self.0);
    }
}

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn utf16_cstr_is_empty(buf: &[u16]) -> bool {
    buf.first().copied().unwrap_or(0) == 0
}

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn should_fallback_to_interactive_logon(win32_err: u32) -> bool {
    const ERROR_PRIVILEGE_NOT_HELD_CODE: u32 = 1314;
    const ERROR_LOGON_TYPE_NOT_GRANTED_CODE: u32 = 1385;
    matches!(
        win32_err,
        ERROR_PRIVILEGE_NOT_HELD_CODE | ERROR_LOGON_TYPE_NOT_GRANTED_CODE
    )
}

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn map_credui_status_and_logon(
    credui_status: u32,
    unpack_ok: bool,
    logon_ok: bool,
) -> HelloVerificationOutcome {
    const ERROR_CANCELLED_CODE: u32 = 1223;
    if credui_status == ERROR_CANCELLED_CODE {
        return HelloVerificationOutcome::Canceled;
    }
    if credui_status != 0 || !unpack_ok || !logon_ok {
        return HelloVerificationOutcome::AuthError;
    }
    HelloVerificationOutcome::Verified
}

pub fn hello_file_path(profile_dir: &Path) -> PathBuf {
    profile_dir.join(VAULT_HELLO_FILE)
}

pub fn sha256_bytes(input: &[u8]) -> [u8; 32] {
    Sha256::digest(input).into()
}

pub fn hex_encode(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= std::hint::black_box(x) ^ std::hint::black_box(y);
    }
    std::hint::black_box(diff) == 0
}

/// Computes deterministic DPAPI optional entropy bound to both the vault's KDF salt and
/// the canonicalized profile directory:
/// `SHA-256("aether-vault:hello-dpapi-v1:" || vault_salt || canonical_profile_dir)`.
pub fn compute_dpapi_entropy(vault_salt: &[u8], profile_dir: &Path) -> [u8; 32] {
    let canonical = profile_dir
        .canonicalize()
        .unwrap_or_else(|_| profile_dir.to_path_buf());
    let canonical_utf8 = canonical.to_string_lossy();
    let mut hasher = Sha256::new();
    hasher.update(HELLO_DPAPI_CONTEXT_PREFIX);
    hasher.update(vault_salt);
    hasher.update(canonical_utf8.as_bytes());
    hasher.finalize().into()
}

pub fn read_hello_record(profile_dir: &Path) -> Option<VaultHelloRecord> {
    let raw = fs::read_to_string(hello_file_path(profile_dir)).ok()?;
    let record = serde_json::from_str::<VaultHelloRecord>(&raw).ok()?;
    if record.version != HELLO_RECORD_VERSION || record.sealed_key.is_empty() {
        return None;
    }
    Some(record)
}

pub fn is_hello_enrolled(profile_dir: &Path, vault_salt: Option<&[u8]>) -> bool {
    let Some(record) = read_hello_record(profile_dir) else {
        return false;
    };
    let Some(salt) = vault_salt else {
        return false;
    };
    let expected = hex_encode(&sha256_bytes(salt));
    constant_time_eq(record.vault_salt_sha256.as_bytes(), expected.as_bytes())
}

pub fn should_clear_on_lock(profile_dir: &Path) -> bool {
    read_hello_record(profile_dir).is_some_and(|r| r.clear_on_lock)
}

pub fn seal_hello_key(
    profile_dir: &Path,
    vault_salt: &[u8],
    derived_key: &[u8; 32],
    clear_on_lock: bool,
) -> Result<(), String> {
    if vault_salt.len() < 16 {
        return Err("Vault salt is too short for Windows Hello binding".to_string());
    }
    let salt_hash = sha256_bytes(vault_salt);
    let mut payload = [0u8; HELLO_PAYLOAD_LEN];
    payload[..15].copy_from_slice(HELLO_PAYLOAD_MAGIC);
    payload[15..47].copy_from_slice(&salt_hash);
    payload[47..79].copy_from_slice(derived_key);

    let mut entropy = compute_dpapi_entropy(vault_salt, profile_dir);
    let sealed_res = encrypt_secret_bytes_with_entropy(&payload, &entropy);
    zeroize_bytes(&mut payload);
    zeroize_bytes(&mut entropy);
    let sealed_key = sealed_res?;

    let record = VaultHelloRecord {
        version: HELLO_RECORD_VERSION,
        vault_salt_sha256: hex_encode(&salt_hash),
        sealed_key,
        created_at: now_millis(),
        clear_on_lock,
    };
    let json_bytes = serde_json::to_vec_pretty(&record)
        .map_err(|e| format!("Failed to serialize vault.hello.json: {e}"))?;
    write_bytes_atomic(&hello_file_path(profile_dir), &json_bytes)
        .map_err(|e| format!("Failed to atomically persist vault.hello.json: {e}"))
}

pub fn unseal_hello_key(profile_dir: &Path, vault_salt: &[u8]) -> Result<ZeroizedKey, String> {
    let record = read_hello_record(profile_dir)
        .ok_or_else(|| "Windows Hello unlock is not configured for this vault".to_string())?;
    let expected_salt_sha256 = sha256_bytes(vault_salt);
    let expected_salt_hex = hex_encode(&expected_salt_sha256);
    if !constant_time_eq(
        record.vault_salt_sha256.as_bytes(),
        expected_salt_hex.as_bytes(),
    ) {
        return Err("Windows Hello enrollment does not match active vault identity".to_string());
    }

    let mut entropy = compute_dpapi_entropy(vault_salt, profile_dir);
    let decrypt_res = decrypt_secret_bytes_with_entropy(&record.sealed_key, &entropy);
    zeroize_bytes(&mut entropy);
    let mut plain = decrypt_res?;

    if plain.len() != HELLO_PAYLOAD_LEN
        || !constant_time_eq(&plain[..15], HELLO_PAYLOAD_MAGIC)
        || !constant_time_eq(&plain[15..47], &expected_salt_sha256)
    {
        zeroize_bytes(&mut plain);
        return Err("Unsealed Windows Hello payload failed identity verification".to_string());
    }

    let mut out = ZeroizedKey([0u8; 32]);
    out.0.copy_from_slice(&plain[47..79]);
    zeroize_bytes(&mut plain);
    Ok(out)
}

/// Overwrites `vault.hello.json` with zeros if present and removes it from disk.
pub fn wipe_vault_hello_state(profile_dir: &Path) {
    let path = hello_file_path(profile_dir);
    if let Ok(meta) = fs::metadata(&path) {
        let len = usize::try_from(meta.len()).unwrap_or(4096).min(64 * 1024);
        if len > 0 {
            let zeros = vec![0u8; len];
            let _ = fs::write(&path, &zeros);
        }
    }
    let _ = fs::remove_file(&path);
}

pub fn localized_hello_prompt_message() -> &'static str {
    let locale = current_global_locale();
    match locale.lang.as_str() {
        "tr" => "Aether Parola Kasası kilidini açmak için kimliğinizi doğrulayın",
        "de" => "Identität bestätigen, um den Aether Passwort-Tresor zu entsperren",
        "fr" => "Vérifiez votre identité pour déverrouiller le coffre-fort Aether",
        "es" => "Verifica tu identidad para desbloquear la bóveda de Aether",
        _ => "Verify your identity to unlock Aether Password Vault",
    }
}

pub fn cached_os_availability() -> Option<HelloAvailability> {
    match CACHED_OS_AVAILABILITY.load(Ordering::Acquire) {
        AVAIL_WINDOWS_HELLO => Some(HelloAvailability {
            available: true,
            biometric_type: "windows-hello",
            unavailable_reason: None,
        }),
        AVAIL_CRED_UI => Some(HelloAvailability {
            available: true,
            biometric_type: "pin-or-credential",
            unavailable_reason: None,
        }),
        AVAIL_UNAVAILABLE => Some(HelloAvailability {
            available: false,
            biometric_type: "none",
            unavailable_reason: Some(if cfg!(windows) {
                "not-configured"
            } else {
                "unsupported-os"
            }),
        }),
        _ => None,
    }
}

pub fn refresh_os_availability() -> HelloAvailability {
    let avail = platform::check_os_availability();
    let code = if avail.available {
        if avail.biometric_type == "pin-or-credential" {
            AVAIL_CRED_UI
        } else {
            AVAIL_WINDOWS_HELLO
        }
    } else {
        AVAIL_UNAVAILABLE
    };
    CACHED_OS_AVAILABILITY.store(code, Ordering::Release);
    avail
}

pub fn request_os_verification(message: &str) -> HelloVerificationOutcome {
    platform::request_os_verification(message)
}

pub fn build_hello_status(
    profile_dir: &Path,
    initialized: bool,
    is_v2: bool,
    vault_salt: Option<&[u8]>,
    locked_out: bool,
    os: &HelloAvailability,
) -> VaultHelloStatus {
    let record = read_hello_record(profile_dir);
    let enrolled = is_hello_enrolled(profile_dir, vault_salt);
    let clear_on_lock = record.as_ref().map(|r| r.clear_on_lock);

    if !os.available {
        return VaultHelloStatus {
            available: false,
            enabled: false,
            biometric_type: Some(os.biometric_type.to_string()),
            unavailable_reason: os.unavailable_reason.map(str::to_string),
            clear_on_lock,
        };
    }

    if !initialized {
        return VaultHelloStatus {
            available: true,
            enabled: false,
            biometric_type: Some(os.biometric_type.to_string()),
            unavailable_reason: Some("vault-uninitialized".to_string()),
            clear_on_lock,
        };
    }

    if !is_v2 {
        return VaultHelloStatus {
            available: true,
            enabled: false,
            biometric_type: Some(os.biometric_type.to_string()),
            unavailable_reason: Some("vault-v1-migration-required".to_string()),
            clear_on_lock,
        };
    }

    if locked_out {
        return VaultHelloStatus {
            available: true,
            enabled: enrolled,
            biometric_type: Some(os.biometric_type.to_string()),
            unavailable_reason: Some("locked-out".to_string()),
            clear_on_lock,
        };
    }

    VaultHelloStatus {
        available: true,
        enabled: enrolled,
        biometric_type: Some(os.biometric_type.to_string()),
        unavailable_reason: None,
        clear_on_lock,
    }
}

pub fn enrich_vault_status(
    profile_dir: &Path,
    vault_salt: Option<&[u8]>,
    mut status: VaultStatus,
) -> VaultStatus {
    let cached = cached_os_availability();
    status.hello_available = cached.as_ref().map(|a| a.available);
    status.hello_enabled = Some(
        status.initialized
            && cached.as_ref().map(|a| a.available).unwrap_or(true)
            && is_hello_enrolled(profile_dir, vault_salt),
    );
    status
}

#[cfg(target_os = "windows")]
mod platform {
    use super::{
        map_credui_status_and_logon, should_fallback_to_interactive_logon, utf16_cstr_is_empty,
        zeroize_bytes, HelloAvailability, HelloVerificationOutcome, ZeroizedUtf16Buf,
    };
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr;
    use windows::core::{s, w, HSTRING, PCWSTR, PWSTR};
    use windows::Security::Credentials::UI::{
        UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability,
    };
    use windows::Win32::Foundation::{
        CloseHandle, FreeLibrary, GetLastError, ERROR_INSUFFICIENT_BUFFER, HANDLE, HWND,
        RPC_E_CHANGED_MODE,
    };
    use windows::Win32::Security::Credentials::{
        CredUIPromptForWindowsCredentialsW, CredUnPackAuthenticationBufferW,
        CREDUIWIN_ENUMERATE_CURRENT_USER, CREDUI_INFOW, CRED_PACK_FLAGS,
        CRED_PACK_PROTECTED_CREDENTIALS,
    };
    use windows::Win32::Security::{
        LogonUserW, LOGON32_LOGON_INTERACTIVE, LOGON32_LOGON_UNLOCK, LOGON32_PROVIDER_DEFAULT,
    };
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    struct AuthBufferGuard {
        ptr: *mut c_void,
        size: u32,
    }

    impl Drop for AuthBufferGuard {
        fn drop(&mut self) {
            if !self.ptr.is_null() {
                if self.size > 0 {
                    // SAFETY: `CredUIPromptForWindowsCredentialsW` allocated `size` bytes via CoTaskMemAlloc.
                    let slice = unsafe {
                        std::slice::from_raw_parts_mut(self.ptr.cast::<u8>(), self.size as usize)
                    };
                    zeroize_bytes(slice);
                }
                // SAFETY: Matches `CoTaskMemAlloc` allocation from CredUI.
                unsafe { CoTaskMemFree(Some(self.ptr)) };
                self.ptr = ptr::null_mut();
                self.size = 0;
            }
        }
    }

    struct WinRtInitGuard {
        should_uninit: bool,
    }

    impl WinRtInitGuard {
        fn enter() -> Self {
            // SAFETY: Initializes WinRT MTA on the current worker thread if not already initialized.
            let should_uninit = match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
                Ok(()) => true,
                Err(err) if err.code() == RPC_E_CHANGED_MODE => false,
                Err(_) => false,
            };
            Self { should_uninit }
        }
    }

    impl Drop for WinRtInitGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                // SAFETY: Matches a successful `RoInitialize` call on this thread.
                unsafe { RoUninitialize() };
            }
        }
    }

    fn probe_credui_available() -> bool {
        // SAFETY: Loads system `credui.dll` from System32 only and checks for the credential prompt API.
        unsafe {
            let Ok(module) = LoadLibraryExW(w!("credui.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
            else {
                return false;
            };
            let has_proc =
                GetProcAddress(module, s!("CredUIPromptForWindowsCredentialsW")).is_some();
            let _ = FreeLibrary(module);
            has_proc
        }
    }

    pub(super) fn check_os_availability() -> HelloAvailability {
        let _winrt = WinRtInitGuard::enter();
        match UserConsentVerifier::CheckAvailabilityAsync().and_then(|op| op.get()) {
            Ok(UserConsentVerifierAvailability::Available)
            | Ok(UserConsentVerifierAvailability::DeviceBusy) => HelloAvailability {
                available: true,
                biometric_type: "windows-hello",
                unavailable_reason: None,
            },
            Ok(UserConsentVerifierAvailability::DeviceNotPresent)
            | Ok(UserConsentVerifierAvailability::NotConfiguredForUser)
            | Ok(UserConsentVerifierAvailability::DisabledByPolicy)
            | Ok(_) => HelloAvailability {
                available: false,
                biometric_type: "none",
                unavailable_reason: Some("not-configured"),
            },
            Err(_) => {
                if probe_credui_available() {
                    HelloAvailability {
                        available: true,
                        biometric_type: "pin-or-credential",
                        unavailable_reason: None,
                    }
                } else {
                    HelloAvailability {
                        available: false,
                        biometric_type: "none",
                        unavailable_reason: Some("not-configured"),
                    }
                }
            }
        }
    }

    fn try_unpack_auth_buffer_with_flags(
        flags: CRED_PACK_FLAGS,
        auth_buf: *const c_void,
        auth_size: u32,
    ) -> Option<(ZeroizedUtf16Buf, ZeroizedUtf16Buf, ZeroizedUtf16Buf)> {
        let mut user_len: u32 = 0;
        let mut domain_len: u32 = 0;
        let mut pass_len: u32 = 0;

        // SAFETY: Sizing query passes `None` output buffers to learn required UTF-16 capacities.
        let size_res = unsafe {
            CredUnPackAuthenticationBufferW(
                flags,
                auth_buf,
                auth_size,
                None,
                &mut user_len,
                None,
                Some(&mut domain_len),
                None,
                &mut pass_len,
            )
        };
        if let Err(err) = size_res {
            if err.code() != ERROR_INSUFFICIENT_BUFFER.into() {
                return None;
            }
        }
        if user_len == 0 || user_len > 4096 || domain_len > 4096 || pass_len > 4096 {
            return None;
        }

        let mut user_buf = ZeroizedUtf16Buf::new_zeroed(user_len as usize);
        let mut domain_buf = ZeroizedUtf16Buf::new_zeroed(domain_len as usize);
        let mut pass_buf = ZeroizedUtf16Buf::new_zeroed(pass_len.max(1) as usize);

        let domain_ptr = if domain_len > 0 {
            Some(PWSTR(domain_buf.0.as_mut_ptr()))
        } else {
            None
        };
        // SAFETY: Output buffers are allocated to the exact UTF-16 character counts reported above
        // and are wrapped in `ZeroizedUtf16Buf` so they are volatile-zeroized on every exit path.
        let unpack_res = unsafe {
            CredUnPackAuthenticationBufferW(
                flags,
                auth_buf,
                auth_size,
                Some(PWSTR(user_buf.0.as_mut_ptr())),
                &mut user_len,
                domain_ptr,
                Some(&mut domain_len),
                Some(PWSTR(pass_buf.0.as_mut_ptr())),
                &mut pass_len,
            )
        };
        if unpack_res.is_err() {
            return None;
        }
        if user_buf.0.last().copied() != Some(0) {
            user_buf.0.push(0);
        }
        if !domain_buf.0.is_empty() && domain_buf.0.last().copied() != Some(0) {
            domain_buf.0.push(0);
        }
        if pass_buf.0.last().copied() != Some(0) {
            pass_buf.0.push(0);
        }
        if utf16_cstr_is_empty(&user_buf.0) {
            return None;
        }
        Some((user_buf, domain_buf, pass_buf))
    }

    fn verify_unpacked_windows_logon(
        user_buf: &ZeroizedUtf16Buf,
        domain_buf: &ZeroizedUtf16Buf,
        pass_buf: &ZeroizedUtf16Buf,
    ) -> bool {
        let user_ptr = PCWSTR(user_buf.0.as_ptr());
        let domain_ptr = if utf16_cstr_is_empty(&domain_buf.0) {
            PCWSTR::null()
        } else {
            PCWSTR(domain_buf.0.as_ptr())
        };
        let pass_ptr = PCWSTR(pass_buf.0.as_ptr());

        let mut token = HANDLE::default();
        // SAFETY: All UTF-16 credential strings are null-terminated and stay pinned for the call.
        let mut res = unsafe {
            LogonUserW(
                user_ptr,
                domain_ptr,
                pass_ptr,
                LOGON32_LOGON_UNLOCK,
                LOGON32_PROVIDER_DEFAULT,
                &mut token,
            )
        };
        if res.is_err() {
            // SAFETY: Reads thread-local Win32 last-error code from the failed `LogonUserW` call.
            let win32_err = unsafe { GetLastError().0 };
            if should_fallback_to_interactive_logon(win32_err) {
                // SAFETY: Retry with interactive logon only when unlock logon type/privilege is denied.
                res = unsafe {
                    LogonUserW(
                        user_ptr,
                        domain_ptr,
                        pass_ptr,
                        LOGON32_LOGON_INTERACTIVE,
                        LOGON32_PROVIDER_DEFAULT,
                        &mut token,
                    )
                };
            }
        }
        if !token.is_invalid() && !token.0.is_null() {
            // SAFETY: Immediately close the verified logon token; we never retain it.
            let _ = unsafe { CloseHandle(token) };
        }
        res.is_ok()
    }

    fn prompt_credui(message: &str) -> HelloVerificationOutcome {
        let caption_utf16 = ZeroizedUtf16Buf("Aether Browser\0".encode_utf16().collect());
        let msg_utf16 =
            ZeroizedUtf16Buf(message.encode_utf16().chain(std::iter::once(0)).collect());
        // SAFETY: Queries foreground HWND on Windows; safe fallback to null HWND if none.
        let hwnd: HWND = unsafe { GetForegroundWindow() };

        let ui_info = CREDUI_INFOW {
            cbSize: size_of::<CREDUI_INFOW>() as u32,
            hwndParent: hwnd,
            pszMessageText: PCWSTR(msg_utf16.0.as_ptr()),
            pszCaptionText: PCWSTR(caption_utf16.0.as_ptr()),
            hbmBanner: Default::default(),
        };

        let mut auth_package: u32 = 0;
        let mut out_auth_buf: *mut c_void = ptr::null_mut();
        let mut out_auth_size: u32 = 0;

        // SAFETY: `ui_info` holds valid null-terminated UTF-16 buffers for the duration of the modal prompt.
        let status = unsafe {
            CredUIPromptForWindowsCredentialsW(
                Some(&ui_info),
                0,
                &mut auth_package,
                None,
                0,
                &mut out_auth_buf,
                &mut out_auth_size,
                None,
                CREDUIWIN_ENUMERATE_CURRENT_USER,
            )
        };

        let _auth_guard = AuthBufferGuard {
            ptr: out_auth_buf,
            size: out_auth_size,
        };
        drop(caption_utf16);
        drop(msg_utf16);

        if status != 0 {
            return map_credui_status_and_logon(status, false, false);
        }
        if out_auth_buf.is_null() || out_auth_size == 0 {
            return HelloVerificationOutcome::AuthError;
        }

        // Unpack standard or protected CredUI auth buffers; CNG/NGC PIN buffers cannot be
        // unpacked into plaintext passwords and cleanly fail closed with `AuthError`.
        let unpacked = try_unpack_auth_buffer_with_flags(
            CRED_PACK_FLAGS(0),
            out_auth_buf.cast_const(),
            out_auth_size,
        )
        .or_else(|| {
            try_unpack_auth_buffer_with_flags(
                CRED_PACK_PROTECTED_CREDENTIALS,
                out_auth_buf.cast_const(),
                out_auth_size,
            )
        });

        let Some((user_buf, domain_buf, pass_buf)) = unpacked else {
            return map_credui_status_and_logon(status, false, false);
        };

        let logon_ok = verify_unpacked_windows_logon(&user_buf, &domain_buf, &pass_buf);
        drop(pass_buf);
        drop(domain_buf);
        drop(user_buf);
        map_credui_status_and_logon(status, true, logon_ok)
    }

    pub(super) fn request_os_verification(message: &str) -> HelloVerificationOutcome {
        let _winrt = WinRtInitGuard::enter();
        match UserConsentVerifier::CheckAvailabilityAsync().and_then(|op| op.get()) {
            Ok(UserConsentVerifierAvailability::Available) => {
                let hmsg = HSTRING::from(message);
                match UserConsentVerifier::RequestVerificationAsync(&hmsg).and_then(|op| op.get()) {
                    Ok(UserConsentVerificationResult::Verified) => {
                        HelloVerificationOutcome::Verified
                    }
                    Ok(UserConsentVerificationResult::Canceled) => {
                        HelloVerificationOutcome::Canceled
                    }
                    Ok(UserConsentVerificationResult::RetriesExhausted)
                    | Ok(UserConsentVerificationResult::DeviceBusy) => {
                        HelloVerificationOutcome::AuthError
                    }
                    Ok(_) => HelloVerificationOutcome::Unavailable,
                    Err(_) => HelloVerificationOutcome::AuthError,
                }
            }
            Ok(UserConsentVerifierAvailability::DeviceBusy) => HelloVerificationOutcome::AuthError,
            Ok(_) => HelloVerificationOutcome::Unavailable,
            Err(_) => prompt_credui(message),
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use super::{HelloAvailability, HelloVerificationOutcome};

    pub(super) fn check_os_availability() -> HelloAvailability {
        HelloAvailability {
            available: false,
            biometric_type: "none",
            unavailable_reason: Some("unsupported-os"),
        }
    }

    pub(super) fn request_os_verification(_message: &str) -> HelloVerificationOutcome {
        HelloVerificationOutcome::Unavailable
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "aether-vault-hello-test-{}-{}",
            name,
            Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn seal_unseal_roundtrip_binds_salt_and_profile_dir_and_wipe_deletes() {
        let dir_a = temp_dir("profile-a");
        let dir_b = temp_dir("profile-b");
        let salt_a = [0x11u8; 32];
        let salt_b = [0x22u8; 32];
        let derived_key = [0x42u8; 32];

        // Entropy must vary with both salt and profile directory
        assert_ne!(
            compute_dpapi_entropy(&salt_a, &dir_a),
            compute_dpapi_entropy(&salt_b, &dir_a)
        );
        assert_ne!(
            compute_dpapi_entropy(&salt_a, &dir_a),
            compute_dpapi_entropy(&salt_a, &dir_b)
        );

        seal_hello_key(&dir_a, &salt_a, &derived_key, true).unwrap();
        assert!(hello_file_path(&dir_a).exists());
        assert!(is_hello_enrolled(&dir_a, Some(&salt_a)));
        assert!(!is_hello_enrolled(&dir_a, Some(&salt_b)));
        assert!(should_clear_on_lock(&dir_a));

        // Unsealing with matching profile & salt succeeds
        let unsealed = unseal_hello_key(&dir_a, &salt_a).unwrap();
        assert_eq!(unsealed.0, derived_key);

        // Unsealing with wrong salt fails
        assert!(unseal_hello_key(&dir_a, &salt_b).is_err());

        // Cross-profile replay fails (copied vault.hello.json to dir_b)
        fs::copy(hello_file_path(&dir_a), hello_file_path(&dir_b)).unwrap();
        assert!(unseal_hello_key(&dir_b, &salt_a).is_err());

        // Tampered sealed payload fails cleanly
        let mut rec = read_hello_record(&dir_a).unwrap();
        rec.sealed_key = "dpapi:v1:invalid-tampered".to_string();
        fs::write(hello_file_path(&dir_a), serde_json::to_vec(&rec).unwrap()).unwrap();
        assert!(unseal_hello_key(&dir_a, &salt_a).is_err());

        // wipe_vault_hello_state overwrites and deletes file
        wipe_vault_hello_state(&dir_a);
        assert!(!hello_file_path(&dir_a).exists());
        assert!(!is_hello_enrolled(&dir_a, Some(&salt_a)));

        let _ = fs::remove_dir_all(&dir_a);
        let _ = fs::remove_dir_all(&dir_b);
    }

    #[test]
    fn build_hello_status_reports_reasons_and_enrollment() {
        let dir = temp_dir("status");
        let salt = [0x33u8; 32];
        let key = [0x55u8; 32];

        let unavail = HelloAvailability {
            available: false,
            biometric_type: "none",
            unavailable_reason: Some("not-configured"),
        };
        let st_unavail = build_hello_status(&dir, true, true, Some(&salt), false, &unavail);
        assert!(!st_unavail.available);
        assert!(!st_unavail.enabled);
        assert_eq!(
            st_unavail.unavailable_reason.as_deref(),
            Some("not-configured")
        );

        let avail = HelloAvailability {
            available: true,
            biometric_type: "windows-hello",
            unavailable_reason: None,
        };
        let st_uninit = build_hello_status(&dir, false, false, None, false, &avail);
        assert!(st_uninit.available);
        assert_eq!(
            st_uninit.unavailable_reason.as_deref(),
            Some("vault-uninitialized")
        );

        let st_v1 = build_hello_status(&dir, true, false, Some(&salt), false, &avail);
        assert_eq!(
            st_v1.unavailable_reason.as_deref(),
            Some("vault-v1-migration-required")
        );

        seal_hello_key(&dir, &salt, &key, false).unwrap();
        let st_locked = build_hello_status(&dir, true, true, Some(&salt), true, &avail);
        assert!(st_locked.enabled);
        assert_eq!(st_locked.unavailable_reason.as_deref(), Some("locked-out"));

        let st_ready = build_hello_status(&dir, true, true, Some(&salt), false, &avail);
        assert!(st_ready.available);
        assert!(st_ready.enabled);
        assert!(st_ready.unavailable_reason.is_none());
        assert_eq!(st_ready.clear_on_lock, Some(false));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn utf16_credential_buffers_zeroize_and_credui_outcome_fails_closed() {
        let mut secret_utf16: Vec<u16> = "P@ssw0rd!🔑\0".encode_utf16().collect();
        assert!(secret_utf16.iter().any(|&w| w != 0));
        zeroize_utf16_buf(&mut secret_utf16);
        assert!(secret_utf16.iter().all(|&w| w == 0));

        // RAII guard zeroizes buffer contents on drop
        let mut guard = ZeroizedUtf16Buf("SecretUser\0".encode_utf16().collect());
        let ptr = guard.0.as_ptr();
        let len = guard.0.len();
        assert!(!utf16_cstr_is_empty(&guard.0));
        zeroize_utf16_buf(&mut guard.0);
        // SAFETY: `ptr` still points to `len` initialized `u16` elements inside `guard.0`.
        let inspected = unsafe { std::slice::from_raw_parts(ptr, len) };
        assert!(inspected.iter().all(|&w| w == 0));
        assert!(utf16_cstr_is_empty(&guard.0));
        drop(guard);

        // CredUI status + unpack + LogonUserW mapping MUST fail closed
        assert_eq!(
            map_credui_status_and_logon(0, true, true),
            HelloVerificationOutcome::Verified
        );
        assert_eq!(
            map_credui_status_and_logon(0, false, false),
            HelloVerificationOutcome::AuthError
        );
        assert_eq!(
            map_credui_status_and_logon(0, true, false),
            HelloVerificationOutcome::AuthError
        );
        assert_eq!(
            map_credui_status_and_logon(1223, true, true),
            HelloVerificationOutcome::Canceled
        );
        assert_eq!(
            map_credui_status_and_logon(1326, true, true),
            HelloVerificationOutcome::AuthError
        );

        // Logon fallback allowed ONLY for logon-type/privilege errors, never bad password/lockout
        assert!(should_fallback_to_interactive_logon(1385));
        assert!(should_fallback_to_interactive_logon(1314));
        assert!(!should_fallback_to_interactive_logon(1326));
        assert!(!should_fallback_to_interactive_logon(1909));
    }
}
