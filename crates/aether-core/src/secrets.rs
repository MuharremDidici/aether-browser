//! OS-backed secret protection for sensitive browser settings (e.g. AI API keys).
//!
//! On Windows, secrets are encrypted using the current-user DPAPI (`CryptProtectData` /
//! `CryptUnprotectData` with `CRYPTPROTECT_UI_FORBIDDEN`) and encoded as `"dpapi:v1:<base64>"`.
//! Non-Windows release builds fail closed without OS secret encryption; test-only builds
//! provide an isolated simulation fallback.

pub const DPAPI_PREFIX: &str = "dpapi:v1:";

#[cfg(any(test, not(windows)))]
const NON_WINDOWS_SECRET_ENCRYPTION_ERR: &str =
    "OS secret encryption is required on this platform; plaintext fallback is disabled in release builds";

use std::path::Path;
use zeroize::Zeroize;

/// Zeroizes a mutable byte slice so secret material is not left in freed heap memory.
pub fn zeroize_bytes(buf: &mut [u8]) {
    buf.zeroize();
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
/// strictly without recursive inheritance propagation into child directories.
///
/// - On Windows: sets a protected, non-inheriting (`NO_INHERITANCE`) NTFS DACL granting
///   `FILE_ALL_ACCESS` strictly to the current process token `TokenUser` SID and `LOCAL SYSTEM`
///   directly on the single object handle (`SetKernelObjectSecurity`), never walking subdirectories.
/// - On Unix: sets `0o700` for directories and `0o600` for files.
pub fn harden_path_user_only_acl(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("Path does not exist: {}", path.display()));
    }
    platform::harden_path_user_only_acl(path)
}

/// Returns `true` if `path` already has the exact non-inheriting user-only ACL applied.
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
        let cipher = if len == 0 {
            &[]
        } else {
            // SAFETY: `CryptProtectData` succeeded and returned `len` bytes in non-null `pb_data`.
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
        let plain = if len == 0 {
            &[]
        } else {
            // SAFETY: `CryptUnprotectData` succeeded and returned `len` bytes in non-null `pb_data`.
            unsafe { std::slice::from_raw_parts(guard.blob.pb_data, len) }
        };
        Ok(plain.to_vec())
    }

    pub(super) fn encrypt_non_empty(plaintext: &str) -> Result<String, String> {
        protect_bytes(plaintext.as_bytes(), None)
    }

    pub(super) fn decrypt_non_empty(stored: &str) -> Result<String, String> {
        let plain = unprotect_bytes(stored, None)?;
        match String::from_utf8(plain) {
            Ok(s) => Ok(s),
            Err(err) => {
                let mut bytes = err.into_bytes();
                crate::secrets::zeroize_bytes(&mut bytes);
                Err("Decrypted secret is not valid UTF-8".to_string())
            }
        }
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

    struct CachedProcessSids {
        user_sid_words: Vec<u32>,
        system_sid_words:
            [u32; (windows::Win32::Security::SECURITY_MAX_SID_SIZE as usize).div_ceil(4)],
    }

    impl CachedProcessSids {
        fn user_psid(&self) -> windows::Win32::Security::PSID {
            windows::Win32::Security::PSID(self.user_sid_words.as_ptr() as *mut c_void)
        }

        fn system_psid(&self) -> windows::Win32::Security::PSID {
            windows::Win32::Security::PSID(self.system_sid_words.as_ptr() as *mut c_void)
        }
    }

    struct WinHandleGuard(windows::Win32::Foundation::HANDLE);
    impl Drop for WinHandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: `self.0` is a valid Win32 handle owned exclusively by this guard.
                let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
            }
        }
    }

    struct AclGuard(*mut windows::Win32::Security::ACL);
    impl Drop for AclGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is an `ACL` allocated by `SetEntriesInAclW` via `LocalAlloc`.
                unsafe {
                    let _ = windows::Win32::Foundation::LocalFree(Some(
                        windows::Win32::Foundation::HLOCAL(self.0.cast()),
                    ));
                }
            }
        }
    }

    struct SecurityDescriptorGuard(windows::Win32::Security::PSECURITY_DESCRIPTOR);
    impl Drop for SecurityDescriptorGuard {
        fn drop(&mut self) {
            if !self.0 .0.is_null() {
                // SAFETY: `self.0` was allocated by `GetNamedSecurityInfoW` via `LocalAlloc`.
                unsafe {
                    let _ = windows::Win32::Foundation::LocalFree(Some(
                        windows::Win32::Foundation::HLOCAL(self.0 .0),
                    ));
                }
            }
        }
    }

    fn cached_process_sids() -> Result<&'static CachedProcessSids, String> {
        use std::sync::OnceLock;
        use windows::Win32::Foundation::{GetLastError, ERROR_INSUFFICIENT_BUFFER, HANDLE};
        use windows::Win32::Security::{
            CopySid, CreateWellKnownSid, GetLengthSid, GetTokenInformation, TokenUser,
            WinLocalSystemSid, PSID, SECURITY_MAX_SID_SIZE, TOKEN_QUERY, TOKEN_USER,
        };
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

        static SIDS: OnceLock<Result<CachedProcessSids, String>> = OnceLock::new();
        SIDS.get_or_init(|| {
            let mut token = HANDLE::default();
            // SAFETY: `GetCurrentProcess()` returns the current-process pseudo-handle and
            // `token` receives an owned query handle closed by `WinHandleGuard`.
            unsafe {
                OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)
                    .map_err(|e| format!("OpenProcessToken failed: {e}"))?;
            }
            let _token_guard = WinHandleGuard(token);

            let mut needed: u32 = 0;
            // SAFETY: Size query with `None` buffer writes the required byte length into `needed`.
            let first_ok = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed) };
            if first_ok.is_ok() || needed == 0 {
                // SAFETY: Win32 thread-local last error query.
                let code = unsafe { GetLastError() };
                if code != ERROR_INSUFFICIENT_BUFFER {
                    return Err(format!(
                        "GetTokenInformation size query failed with error {}",
                        code.0
                    ));
                }
            }

            let mut token_user_buf = vec![0u8; needed as usize];
            // SAFETY: `token_user_buf` is sized to `needed` bytes as reported by `GetTokenInformation`.
            unsafe {
                GetTokenInformation(
                    token,
                    TokenUser,
                    Some(token_user_buf.as_mut_ptr().cast()),
                    needed,
                    &mut needed,
                )
                .map_err(|e| format!("GetTokenInformation(TokenUser) failed: {e}"))?;
            }
            if (needed as usize) < std::mem::size_of::<TOKEN_USER>() {
                return Err("GetTokenInformation returned truncated TOKEN_USER buffer".to_string());
            }
            // SAFETY: `token_user_buf` was populated by `GetTokenInformation(TokenUser)` and is >= `size_of::<TOKEN_USER>()`.
            let user_sid: PSID =
                unsafe { (*token_user_buf.as_ptr().cast::<TOKEN_USER>()).User.Sid };
            // SAFETY: `user_sid` is a valid SID owned by `token_user_buf`.
            let user_sid_len = unsafe { GetLengthSid(user_sid) } as usize;
            if user_sid_len == 0 || user_sid_len > SECURITY_MAX_SID_SIZE as usize {
                return Err(format!("Unexpected TokenUser SID length: {user_sid_len}"));
            }
            let mut user_sid_words = vec![0u32; user_sid_len.div_ceil(4)];
            // SAFETY: `user_sid_words` has 4-byte alignment and capacity >= `user_sid_len` bytes.
            unsafe {
                CopySid(
                    (user_sid_words.len() * 4) as u32,
                    PSID(user_sid_words.as_mut_ptr().cast()),
                    user_sid,
                )
                .map_err(|e| format!("CopySid(TokenUser) failed: {e}"))?;
            }

            let mut system_sid_words = [0u32; (SECURITY_MAX_SID_SIZE as usize).div_ceil(4)];
            let mut system_sid_len = (system_sid_words.len() * 4) as u32;
            // SAFETY: `system_sid_words` has 4-byte alignment and `SECURITY_MAX_SID_SIZE` byte capacity.
            unsafe {
                CreateWellKnownSid(
                    WinLocalSystemSid,
                    None,
                    Some(PSID(system_sid_words.as_mut_ptr().cast())),
                    &mut system_sid_len,
                )
                .map_err(|e| format!("CreateWellKnownSid(WinLocalSystemSid) failed: {e}"))?;
            }

            Ok(CachedProcessSids {
                user_sid_words,
                system_sid_words,
            })
        })
        .as_ref()
        .map_err(Clone::clone)
    }

    pub(super) fn is_path_user_only_acl_hardened(path: &std::path::Path) -> bool {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::ERROR_SUCCESS;
        use windows::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
        use windows::Win32::Security::{
            AclSizeInformation, EqualSid, GetAce, GetAclInformation, GetSecurityDescriptorControl,
            ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, DACL_SECURITY_INFORMATION,
            PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED, SUB_CONTAINERS_AND_OBJECTS_INHERIT,
        };
        use windows::Win32::Storage::FileSystem::FILE_ALL_ACCESS;

        const ACCESS_ALLOWED_ACE_TYPE_U8: u8 = 0;

        let Ok(sids) = cached_process_sids() else {
            return false;
        };
        let wide_path: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut dacl: *mut ACL = ptr::null_mut();
        let mut sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: `wide_path` is NUL-terminated UTF-16; `sd` is allocated by Windows and freed by `SecurityDescriptorGuard`.
        let err = unsafe {
            GetNamedSecurityInfoW(
                PCWSTR(wide_path.as_ptr()),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(&mut dacl),
                None,
                &mut sd,
            )
        };
        if err != ERROR_SUCCESS || sd.0.is_null() {
            return false;
        }
        let _sd_guard = SecurityDescriptorGuard(sd);

        let mut control: u16 = 0;
        let mut revision: u32 = 0;
        // SAFETY: `sd` is a valid security descriptor owned by `_sd_guard`.
        if unsafe { GetSecurityDescriptorControl(sd, &mut control, &mut revision) }.is_err() {
            return false;
        }
        if (control & SE_DACL_PROTECTED.0) == 0 || dacl.is_null() {
            return false;
        }

        let mut size_info = ACL_SIZE_INFORMATION::default();
        // SAFETY: `dacl` is a valid non-null ACL inside `sd`, and `size_info` matches `AclSizeInformation`.
        if unsafe {
            GetAclInformation(
                dacl,
                (&mut size_info as *mut ACL_SIZE_INFORMATION).cast(),
                std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                AclSizeInformation,
            )
        }
        .is_err()
        {
            return false;
        }
        if size_info.AceCount != 2 {
            return false;
        }

        let expected_ace_flags = if path.is_dir() {
            SUB_CONTAINERS_AND_OBJECTS_INHERIT.0 as u8
        } else {
            0
        };
        let mut has_user = false;
        let mut has_system = false;
        for idx in 0..2 {
            let mut ace_ptr: *mut c_void = ptr::null_mut();
            // SAFETY: `idx < size_info.AceCount` and `dacl` stays valid for `_sd_guard`'s lifetime.
            if unsafe { GetAce(dacl, idx, &mut ace_ptr) }.is_err() || ace_ptr.is_null() {
                return false;
            }
            // SAFETY: `GetAce` returned a valid `ACE_HEADER` inside `dacl`.
            let header = unsafe { &*(ace_ptr.cast::<ACE_HEADER>()) };
            // Directories require `(OI)(CI)` so newly created children (e.g. WebView2 `Cache_Data`)
            // inherit user/SYSTEM full access; files require strictly non-inheriting (`AceFlags == 0`).
            if header.AceType != ACCESS_ALLOWED_ACE_TYPE_U8 || header.AceFlags != expected_ace_flags
            {
                return false;
            }
            // SAFETY: `AceType == ACCESS_ALLOWED_ACE_TYPE_U8`, so `ace_ptr` points to an `ACCESS_ALLOWED_ACE`.
            let ace = unsafe { &*(ace_ptr.cast::<ACCESS_ALLOWED_ACE>()) };
            if ace.Mask != FILE_ALL_ACCESS.0 {
                return false;
            }
            let ace_sid = PSID(ptr::addr_of!(ace.SidStart) as *mut c_void);
            // SAFETY: `ace_sid` points to the inline SID inside the valid `ACCESS_ALLOWED_ACE`,
            // and `sids.user_psid()` is a valid cached SID.
            let is_user = unsafe { EqualSid(ace_sid, sids.user_psid()) }.is_ok();
            // SAFETY: `ace_sid` points to the inline SID inside the valid `ACCESS_ALLOWED_ACE`,
            // and `sids.system_psid()` is a valid cached SID.
            let is_system = !is_user && unsafe { EqualSid(ace_sid, sids.system_psid()) }.is_ok();
            if is_user {
                has_user = true;
            } else if is_system {
                has_system = true;
            } else {
                return false;
            }
        }
        has_user && has_system
    }

    pub(super) fn harden_path_user_only_acl(path: &std::path::Path) -> Result<(), String> {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::{PCWSTR, PWSTR};
        use windows::Win32::Foundation::ERROR_SUCCESS;
        use windows::Win32::Security::Authorization::{
            SetEntriesInAclW, EXPLICIT_ACCESS_W, NO_MULTIPLE_TRUSTEE, SET_ACCESS, TRUSTEE_IS_SID,
            TRUSTEE_IS_USER, TRUSTEE_IS_WELL_KNOWN_GROUP, TRUSTEE_W,
        };
        use windows::Win32::Security::{
            InitializeSecurityDescriptor, SetKernelObjectSecurity, SetSecurityDescriptorControl,
            SetSecurityDescriptorDacl, ACL, DACL_SECURITY_INFORMATION, NO_INHERITANCE,
            PSECURITY_DESCRIPTOR, SECURITY_DESCRIPTOR, SE_DACL_PROTECTED,
            SUB_CONTAINERS_AND_OBJECTS_INHERIT,
        };
        use windows::Win32::Storage::FileSystem::{
            CreateFileW, FILE_ALL_ACCESS, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE,
            FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, WRITE_DAC,
        };

        const SECURITY_DESCRIPTOR_REVISION: u32 = 1;

        let sids = cached_process_sids()?;
        // Preserve `(OI)(CI)` inheritance on directories so newly created subdirectories
        // (notably Chromium/WebView2 LPAC `Cache_Data`) still inherit user & SYSTEM full access,
        // while `SetKernelObjectSecurity` avoids walking existing children (strictly O(1)).
        let inheritance = if path.is_dir() {
            SUB_CONTAINERS_AND_OBJECTS_INHERIT
        } else {
            NO_INHERITANCE
        };
        let entries = [
            EXPLICIT_ACCESS_W {
                grfAccessPermissions: FILE_ALL_ACCESS.0,
                grfAccessMode: SET_ACCESS,
                grfInheritance: inheritance,
                Trustee: TRUSTEE_W {
                    pMultipleTrustee: ptr::null_mut(),
                    MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                    TrusteeForm: TRUSTEE_IS_SID,
                    TrusteeType: TRUSTEE_IS_USER,
                    ptstrName: PWSTR(sids.user_psid().0.cast()),
                },
            },
            EXPLICIT_ACCESS_W {
                grfAccessPermissions: FILE_ALL_ACCESS.0,
                grfAccessMode: SET_ACCESS,
                grfInheritance: inheritance,
                Trustee: TRUSTEE_W {
                    pMultipleTrustee: ptr::null_mut(),
                    MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                    TrusteeForm: TRUSTEE_IS_SID,
                    TrusteeType: TRUSTEE_IS_WELL_KNOWN_GROUP,
                    ptstrName: PWSTR(sids.system_psid().0.cast()),
                },
            },
        ];

        let mut new_dacl: *mut ACL = ptr::null_mut();
        // SAFETY: `entries` holds valid `'static` SIDs; `new_dacl` is freed by `AclGuard`.
        let acl_err = unsafe { SetEntriesInAclW(Some(&entries), None, &mut new_dacl) };
        if acl_err != ERROR_SUCCESS {
            return Err(format!("SetEntriesInAclW failed with error {}", acl_err.0));
        }
        let _acl_guard = AclGuard(new_dacl);

        let mut sd = SECURITY_DESCRIPTOR::default();
        let sd_ptr = PSECURITY_DESCRIPTOR((&mut sd as *mut SECURITY_DESCRIPTOR).cast());
        // SAFETY: `sd` is stack-allocated and `new_dacl` remains valid until `_acl_guard` drops.
        unsafe {
            InitializeSecurityDescriptor(sd_ptr, SECURITY_DESCRIPTOR_REVISION)
                .map_err(|e| format!("InitializeSecurityDescriptor failed: {e}"))?;
            SetSecurityDescriptorDacl(sd_ptr, true, Some(new_dacl), false)
                .map_err(|e| format!("SetSecurityDescriptorDacl failed: {e}"))?;
            SetSecurityDescriptorControl(sd_ptr, SE_DACL_PROTECTED, SE_DACL_PROTECTED)
                .map_err(|e| format!("SetSecurityDescriptorControl failed: {e}"))?;
        }

        let wide_path: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // Open strictly this single file/directory handle with `WRITE_DAC` and apply via
        // `SetKernelObjectSecurity`, avoiding `SetNamedSecurityInfoW`'s recursive child tree walk.
        // SAFETY: `wide_path` is NUL-terminated UTF-16; returned handle is owned by `WinHandleGuard`.
        let obj_handle = unsafe {
            CreateFileW(
                PCWSTR(wide_path.as_ptr()),
                WRITE_DAC.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                None,
            )
            .map_err(|e| format!("CreateFileW(WRITE_DAC) failed on '{}': {e}", path.display()))?
        };
        let _obj_guard = WinHandleGuard(obj_handle);

        // SAFETY: `obj_handle` has `WRITE_DAC` access and `sd_ptr` points to a valid
        // `SECURITY_DESCRIPTOR` referencing `new_dacl`.
        unsafe {
            SetKernelObjectSecurity(obj_handle, DACL_SECURITY_INFORMATION, sd_ptr).map_err(
                |e| {
                    format!(
                        "SetKernelObjectSecurity failed on '{}': {e}",
                        path.display()
                    )
                },
            )?;
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod platform {
    #[cfg(not(test))]
    use super::NON_WINDOWS_SECRET_ENCRYPTION_ERR;
    #[cfg(test)]
    use super::{base64_decode, base64_encode, DPAPI_PREFIX};

    #[cfg(test)]
    const NON_WIN_ENTROPY_PREFIX: &str = "dpapi-entropy-sim:v1:";

    #[cfg(test)]
    pub(super) fn encrypt_non_empty(plaintext: &str) -> Result<String, String> {
        if plaintext.starts_with(DPAPI_PREFIX) {
            return Err(
                "Cannot encrypt an already-DPAPI-prefixed value on non-Windows".to_string(),
            );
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

    #[test]
    fn harden_path_user_only_acl_succeeds_on_temp_dir_and_file() {
        let dir = std::env::temp_dir().join(format!("aether-acl-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("vault.enc.json");
        std::fs::write(&file, b"{}").unwrap();

        harden_path_user_only_acl(&dir).expect("hardening directory ACL must succeed");
        harden_path_user_only_acl(&file).expect("hardening file ACL must succeed");
        assert!(harden_path_user_only_acl(&dir.join("missing.json")).is_err());

        // Directory and file remain readable/writable by the current user
        assert_eq!(std::fs::read(&file).unwrap(), b"{}");
        std::fs::write(&file, b"{\"ok\":true}").unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir_mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            let file_mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
            assert_eq!(file_mode, 0o600);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn harden_path_user_only_acl_if_needed_is_idempotent_and_non_recursive() {
        let dir = std::env::temp_dir().join(format!("aether-acl-nonrec-{}", uuid::Uuid::new_v4()));
        let wv_dir = dir.join("WebView2Profile").join("Default");
        std::fs::create_dir_all(&wv_dir).unwrap();
        let wv_cache_file = wv_dir.join("cache.dat");
        std::fs::write(&wv_cache_file, b"webview-cache").unwrap();
        let sensitive_file = dir.join("settings.json");
        std::fs::write(&sensitive_file, b"{}").unwrap();

        // First hardening updates `dir` (returns true); repeat launch skips in O(1) (returns false).
        assert!(harden_path_user_only_acl_if_needed(&dir)
            .expect("initial directory ACL hardening must succeed"));
        assert!(is_path_user_only_acl_hardened(&dir));
        assert!(!harden_path_user_only_acl_if_needed(&dir)
            .expect("repeat directory ACL check must succeed without rewriting"));

        // Directory hardening must NEVER cascade/propagate into `WebView2Profile/` children.
        assert!(
            !is_path_user_only_acl_hardened(&wv_dir),
            "WebView2Profile directory must not be recursively rewritten"
        );
        assert!(
            !is_path_user_only_acl_hardened(&wv_cache_file),
            "WebView2Profile files must not be recursively rewritten"
        );

        // Sensitive data files harden independently and skip on repeat check.
        assert!(harden_path_user_only_acl_if_needed(&sensitive_file)
            .expect("initial sensitive file hardening must succeed"));
        assert!(is_path_user_only_acl_hardened(&sensitive_file));
        assert!(!harden_path_user_only_acl_if_needed(&sensitive_file)
            .expect("repeat sensitive file check must skip rewriting"));

        // Newly created subdirectories/files after hardening `dir` must inherit user/SYSTEM
        // full access cleanly (regression check for WebView2 LPAC `Cache_Data` lockout).
        let fresh_dir = dir.join("FreshChild").join("Cache_Data");
        std::fs::create_dir_all(&fresh_dir).unwrap();
        let fresh_file = fresh_dir.join("data_0");
        std::fs::write(&fresh_file, b"cache-entry").unwrap();
        assert_eq!(std::fs::read(&fresh_file).unwrap(), b"cache-entry");

        std::fs::remove_dir_all(&dir)
            .expect("removing hardened dir with newly created children must succeed");
    }

    #[test]
    fn non_windows_release_error_message_is_explicit_fail_closed() {
        assert_eq!(
            NON_WINDOWS_SECRET_ENCRYPTION_ERR,
            "OS secret encryption is required on this platform; plaintext fallback is disabled in release builds"
        );
    }
}
