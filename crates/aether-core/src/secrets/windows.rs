use super::{base64_decode, base64_encode, DPAPI_PREFIX};
use core::ffi::c_void;
use std::ptr;
use std::sync::Mutex;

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

pub(super) fn decrypt_bytes_with_entropy(stored: &str, entropy: &[u8]) -> Result<Vec<u8>, String> {
    unprotect_bytes(stored, Some(entropy))
}

struct CachedProcessSids {
    user_sid_words: Vec<u32>,
    system_sid_words: [u32; (windows::Win32::Security::SECURITY_MAX_SID_SIZE as usize).div_ceil(4)],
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
            // SAFETY: `self.0` was allocated by `GetSecurityInfo` via `LocalAlloc`.
            unsafe {
                let _ = windows::Win32::Foundation::LocalFree(Some(
                    windows::Win32::Foundation::HLOCAL(self.0 .0),
                ));
            }
        }
    }
}

fn query_process_sids() -> Result<CachedProcessSids, String> {
    use windows::Win32::Foundation::{GetLastError, ERROR_INSUFFICIENT_BUFFER, HANDLE};
    use windows::Win32::Security::{
        CopySid, CreateWellKnownSid, GetLengthSid, GetTokenInformation, TokenUser,
        WinLocalSystemSid, PSID, SECURITY_MAX_SID_SIZE, TOKEN_QUERY, TOKEN_USER,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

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

    // Allocate `Vec<usize>` so `token_user_buf` is guaranteed aligned for `TOKEN_USER`.
    let mut token_user_buf = vec![0usize; (needed as usize).div_ceil(std::mem::size_of::<usize>())];
    let buf_byte_len = u32::try_from(token_user_buf.len() * std::mem::size_of::<usize>())
        .map_err(|_| "GetTokenInformation buffer length overflow".to_string())?;
    // SAFETY: `token_user_buf` is properly aligned and at least `needed` bytes long.
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(token_user_buf.as_mut_ptr().cast()),
            buf_byte_len,
            &mut needed,
        )
        .map_err(|e| format!("GetTokenInformation(TokenUser) failed: {e}"))?;
    }
    if (needed as usize) < std::mem::size_of::<TOKEN_USER>() {
        return Err("GetTokenInformation returned truncated TOKEN_USER buffer".to_string());
    }
    // SAFETY: `token_user_buf` is `usize`-aligned (meeting `TOKEN_USER` alignment),
    // populated by `GetTokenInformation(TokenUser)`, and >= `size_of::<TOKEN_USER>()`.
    let user_sid: PSID = unsafe { (*token_user_buf.as_ptr().cast::<TOKEN_USER>()).User.Sid };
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
}

/// Caches `Ok` process SIDs permanently without caching transient `OpenProcessToken` errors.
fn cached_process_sids() -> Result<&'static CachedProcessSids, String> {
    static SIDS: Mutex<Option<&'static CachedProcessSids>> = Mutex::new(None);
    let mut guard = SIDS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(sids) = *guard {
        return Ok(sids);
    }
    let sids = Box::leak(Box::new(query_process_sids()?));
    *guard = Some(sids);
    Ok(sids)
}

pub(super) fn is_path_user_only_acl_hardened(path: &std::path::Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
    use windows::Win32::Security::{
        AclSizeInformation, EqualSid, GetAce, GetAclInformation, GetSecurityDescriptorControl,
        ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, DACL_SECURITY_INFORMATION,
        PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED, SUB_CONTAINERS_AND_OBJECTS_INHERIT,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ALL_ACCESS,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_EXISTING, READ_CONTROL,
    };

    const ACCESS_ALLOWED_ACE_TYPE_U8: u8 = 0;

    let Ok(sids) = cached_process_sids() else {
        return false;
    };
    let wide_path: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // Open with `FILE_FLAG_OPEN_REPARSE_POINT` and inspect ACL on the handle via
    // `GetSecurityInfo` so junctions/symlinks cannot redirect the ACL check (CWE-59).
    // SAFETY: `wide_path` is NUL-terminated UTF-16; returned handle is owned by `WinHandleGuard`.
    let Ok(obj_handle) = (unsafe {
        CreateFileW(
            PCWSTR(wide_path.as_ptr()),
            READ_CONTROL.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
    }) else {
        return false;
    };
    let _obj_guard = WinHandleGuard(obj_handle);

    let mut file_info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: `obj_handle` is a valid open file/directory handle and `file_info` is writable.
    if unsafe { GetFileInformationByHandle(obj_handle, &mut file_info) }.is_err() {
        return false;
    }
    if (file_info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
        return false;
    }
    let is_dir = (file_info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0;

    let mut dacl: *mut ACL = ptr::null_mut();
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `obj_handle` is a valid open handle; `sd` is allocated by Windows and freed by `SecurityDescriptorGuard`.
    let err = unsafe {
        GetSecurityInfo(
            obj_handle,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&mut dacl),
            None,
            Some(&mut sd),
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

    let expected_ace_flags = if is_dir {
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
        if header.AceType != ACCESS_ALLOWED_ACE_TYPE_U8 || header.AceFlags != expected_ace_flags {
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
        CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ALL_ACCESS,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, OPEN_EXISTING, WRITE_DAC,
    };

    const SECURITY_DESCRIPTOR_REVISION: u32 = 1;

    let sids = cached_process_sids()?;
    let wide_path: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // Open strictly this single file/directory handle with `WRITE_DAC | FILE_READ_ATTRIBUTES`
    // and `FILE_FLAG_OPEN_REPARSE_POINT`, then inspect handle attributes to reject reparse
    // points and determine directory inheritance without a TOCTOU `path.is_dir()` check.
    // SAFETY: `wide_path` is NUL-terminated UTF-16; returned handle is owned by `WinHandleGuard`.
    let obj_handle = unsafe {
        CreateFileW(
            PCWSTR(wide_path.as_ptr()),
            (WRITE_DAC | FILE_READ_ATTRIBUTES).0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
        .map_err(|e| format!("CreateFileW(WRITE_DAC) failed on '{}': {e}", path.display()))?
    };
    let _obj_guard = WinHandleGuard(obj_handle);

    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: `obj_handle` is a valid open handle with `FILE_READ_ATTRIBUTES` access.
    unsafe {
        GetFileInformationByHandle(obj_handle, &mut info).map_err(|e| {
            format!(
                "GetFileInformationByHandle failed on '{}': {e}",
                path.display()
            )
        })?;
    }
    if (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
        return Err(format!(
            "Refusing to modify ACL on reparse point '{}'",
            path.display()
        ));
    }
    // Preserve `(OI)(CI)` inheritance on directories so newly created subdirectories
    // (notably Chromium/WebView2 LPAC `Cache_Data`) still inherit user & SYSTEM full access,
    // while `SetKernelObjectSecurity` avoids walking existing children (strictly O(1)).
    let inheritance = if (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0 {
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

    // SAFETY: `obj_handle` has `WRITE_DAC` access and `sd_ptr` points to a valid
    // `SECURITY_DESCRIPTOR` referencing `new_dacl`.
    unsafe {
        SetKernelObjectSecurity(obj_handle, DACL_SECURITY_INFORMATION, sd_ptr).map_err(|e| {
            format!(
                "SetKernelObjectSecurity failed on '{}': {e}",
                path.display()
            )
        })?;
    }
    Ok(())
}
