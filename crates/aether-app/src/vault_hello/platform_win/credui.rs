//! WinRT `UserConsentVerifier` and CredUI / `LogonUserW` SID-verified user consent.

use crate::vault_hello::{
    map_credui_status_and_logon, should_fallback_to_interactive_logon, utf16_cstr_is_empty,
    verify_sid_pair_matches, zeroize_bytes, HelloAvailability, HelloVerificationOutcome,
    ZeroizedUtf16Buf,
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
    EqualSid, GetLengthSid, GetTokenInformation, LogonUserW, TokenUser, LOGON32_LOGON_INTERACTIVE,
    LOGON32_LOGON_UNLOCK, LOGON32_PROVIDER_DEFAULT, TOKEN_QUERY, TOKEN_USER,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

struct HandleGuard(HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0 .0.is_null() {
            // SAFETY: Closes a Win32 handle owned by this guard.
            let _ = unsafe { CloseHandle(self.0) };
            self.0 = HANDLE::default();
        }
    }
}

pub(in crate::vault_hello) fn read_token_user_sid_bytes(token: HANDLE) -> Option<Vec<u8>> {
    let mut needed_len: u32 = 0;
    // SAFETY: Queries required buffer size for `TOKEN_USER`.
    let size_res = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed_len) };
    if let Err(err) = size_res {
        if err.code() != ERROR_INSUFFICIENT_BUFFER.into() {
            return None;
        }
    }
    if needed_len < size_of::<TOKEN_USER>() as u32 || needed_len > 16 * 1024 {
        return None;
    }

    let word_len = (needed_len as usize).div_ceil(size_of::<usize>());
    let mut aligned_buf = vec![0usize; word_len];
    let mut returned_len: u32 = 0;
    // SAFETY: `aligned_buf` is pointer-aligned and holds at least `needed_len` bytes.
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(aligned_buf.as_mut_ptr().cast::<c_void>()),
            needed_len,
            &mut returned_len,
        )
    }
    .ok()?;

    if (returned_len as usize) < size_of::<TOKEN_USER>() {
        return None;
    }
    // SAFETY: `GetTokenInformation(TokenUser)` populated a valid `TOKEN_USER` in `aligned_buf`.
    let token_user = unsafe { &*(aligned_buf.as_ptr().cast::<TOKEN_USER>()) };
    let psid = token_user.User.Sid;
    if psid.is_invalid() || psid.0.is_null() {
        return None;
    }
    // SAFETY: `psid` points inside `aligned_buf` populated by `GetTokenInformation`.
    let sid_len = unsafe { GetLengthSid(psid) } as usize;
    if sid_len == 0 || sid_len > returned_len as usize {
        return None;
    }
    // SAFETY: `psid.0` is valid for `sid_len` bytes inside `aligned_buf`.
    let sid_slice = unsafe { std::slice::from_raw_parts(psid.0.cast::<u8>(), sid_len) };
    Some(sid_slice.to_vec())
}

pub(in crate::vault_hello) fn verify_logon_token_matches_current_user(logon_token: HANDLE) -> bool {
    let mut current_token = HANDLE::default();
    // SAFETY: Opens a query-only handle to the current process's access token.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut current_token) }.is_err() {
        return false;
    }
    let _cur_guard = HandleGuard(current_token);

    let logon_sid = read_token_user_sid_bytes(logon_token);
    let current_sid = read_token_user_sid_bytes(current_token);
    if !verify_sid_pair_matches(logon_sid.as_deref(), current_sid.as_deref()) {
        return false;
    }

    let (Some(mut s1), Some(mut s2)) = (logon_sid, current_sid) else {
        return false;
    };
    let psid1 = windows::Win32::Security::PSID(s1.as_mut_ptr().cast::<c_void>());
    let psid2 = windows::Win32::Security::PSID(s2.as_mut_ptr().cast::<c_void>());
    // SAFETY: Both SID buffers are valid `TOKEN_USER` SIDs extracted via `GetTokenInformation`.
    unsafe { EqualSid(psid1, psid2) }.is_ok()
}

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
        let has_proc = GetProcAddress(module, s!("CredUIPromptForWindowsCredentialsW")).is_some();
        let _ = FreeLibrary(module);
        has_proc
    }
}

pub(in crate::vault_hello) fn check_os_availability() -> HelloAvailability {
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
    let _token_guard = HandleGuard(token);
    if res.is_err() || token.is_invalid() || token.0.is_null() {
        return false;
    }
    verify_logon_token_matches_current_user(token)
}

fn prompt_credui(message: &str) -> HelloVerificationOutcome {
    let caption_utf16 = ZeroizedUtf16Buf("Aether Browser\0".encode_utf16().collect());
    let msg_utf16 = ZeroizedUtf16Buf(message.encode_utf16().chain(std::iter::once(0)).collect());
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

pub(in crate::vault_hello) fn request_os_verification(message: &str) -> HelloVerificationOutcome {
    let _winrt = WinRtInitGuard::enter();
    match UserConsentVerifier::CheckAvailabilityAsync().and_then(|op| op.get()) {
        Ok(UserConsentVerifierAvailability::Available) => {
            let hmsg = HSTRING::from(message);
            match UserConsentVerifier::RequestVerificationAsync(&hmsg).and_then(|op| op.get()) {
                Ok(UserConsentVerificationResult::Verified) => HelloVerificationOutcome::Verified,
                Ok(UserConsentVerificationResult::Canceled) => HelloVerificationOutcome::Canceled,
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
