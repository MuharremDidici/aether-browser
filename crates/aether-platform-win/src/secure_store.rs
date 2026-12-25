use aether_platform::{BiometricOutcome, PlatformError, PlatformSecureStore};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

static TMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Hardens `path` with a protected NTFS DACL granting `FILE_ALL_ACCESS` strictly to the current
/// process token `TokenUser` SID and `LOCAL SYSTEM`.
pub fn harden_path_user_only_acl(path: &Path) -> Result<(), PlatformError> {
    if !path.exists() {
        return Err(PlatformError::NotFound(format!(
            "path does not exist: {}",
            path.display()
        )));
    }
    win_acl::harden_path_user_only_acl(path)
}

/// Seals `plaintext` using Win32 DPAPI (`CryptProtectData` with `CRYPTPROTECT_UI_FORBIDDEN`)
/// bound to `entropy`.
pub fn dpapi_protect(plaintext: &[u8], entropy: &[u8]) -> Result<Vec<u8>, PlatformError> {
    win_dpapi::protect(plaintext, entropy)
}

/// Unseals `ciphertext` using Win32 DPAPI (`CryptUnprotectData` with `CRYPTPROTECT_UI_FORBIDDEN`)
/// verifying `entropy`.
pub fn dpapi_unprotect(
    ciphertext: &[u8],
    entropy: &[u8],
) -> Result<Zeroizing<Vec<u8>>, PlatformError> {
    win_dpapi::unprotect(ciphertext, entropy)
}

/// Windows 11 [`PlatformSecureStore`] backed by Win32 DPAPI (`CryptProtectData` /
/// `CryptUnprotectData`) and NTFS user-only DACL protected files.
#[derive(Debug, Clone)]
pub struct WinSecureStore {
    root_dir: PathBuf,
}

impl Default for WinSecureStore {
    fn default() -> Self {
        Self::new()
    }
}

impl WinSecureStore {
    /// Creates a store rooted at `%LOCALAPPDATA%\AetherBrowser\SecureStore` without falling back to `temp_dir()`.
    pub fn try_new() -> Result<Self, PlatformError> {
        let base = std::env::var_os("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| {
                PlatformError::NotFound(
                    "LOCALAPPDATA is not set; refusing temp_dir fallback for persistent secrets"
                        .to_string(),
                )
            })?;
        Ok(Self {
            root_dir: base.join("AetherBrowser").join("SecureStore"),
        })
    }

    /// Creates a store rooted at `%LOCALAPPDATA%\AetherBrowser\SecureStore`.
    /// If `LOCALAPPDATA` is unset, operations fail closed instead of writing persistent secrets to `temp_dir()`.
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            root_dir: PathBuf::new(),
        })
    }

    /// Creates a store rooted at an explicit directory (ideal for isolated tests).
    pub fn with_root_dir(root_dir: impl Into<PathBuf>) -> Self {
        Self {
            root_dir: root_dir.into(),
        }
    }

    /// Returns the directory where DPAPI-sealed blobs are persisted.
    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    fn require_root_dir(&self) -> Result<&Path, PlatformError> {
        if self.root_dir.as_os_str().is_empty() {
            return Err(PlatformError::NotFound(
                "LOCALAPPDATA is not set; refusing temp_dir fallback for persistent secrets"
                    .to_string(),
            ));
        }
        Ok(&self.root_dir)
    }

    fn ensure_hardened_root(&self) -> Result<(), PlatformError> {
        let root = self.require_root_dir()?;
        if !root.exists() {
            std::fs::create_dir_all(root)
                .map_err(|e| PlatformError::Internal(format!("create_dir_all failed: {e}")))?;
        }
        harden_path_user_only_acl(root)
    }

    fn entry_path(&self, service: &str, account: &str) -> Result<PathBuf, PlatformError> {
        let root = self.require_root_dir()?;
        if service.trim().is_empty() || account.trim().is_empty() {
            return Err(PlatformError::InvalidInput(
                "service and account must be non-empty".to_string(),
            ));
        }
        let mut hasher = Sha256::new();
        hasher.update(b"aether-platform-win:entry:v1:");
        hasher.update(service.as_bytes());
        hasher.update([0]);
        hasher.update(account.as_bytes());
        let digest = hasher.finalize();
        let mut hex = String::with_capacity(64);
        for b in digest {
            use std::fmt::Write;
            let _ = write!(&mut hex, "{b:02x}");
        }
        Ok(root.join(format!("{hex}.dpapi")))
    }

    fn entry_entropy(service: &str, account: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity(40 + service.len() + account.len());
        out.extend_from_slice(b"aether-platform-win:dpapi:v1:");
        out.extend_from_slice(service.as_bytes());
        out.push(0);
        out.extend_from_slice(account.as_bytes());
        out
    }
}

impl PlatformSecureStore for WinSecureStore {
    fn set_secret(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), PlatformError> {
        self.ensure_hardened_root()?;
        let path = self.entry_path(service, account)?;
        let entropy = Self::entry_entropy(service, account);
        let sealed = dpapi_protect(secret, &entropy)?;

        let seq = TMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("secret");
        let tmp = path.with_file_name(format!(
            "{stem}.{}.{seq}.{nanos}.dpapi.tmp",
            std::process::id()
        ));
        {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)
                .map_err(|e| PlatformError::Internal(format!("create temp secret failed: {e}")))?;
            if let Err(e) = file.write_all(&sealed) {
                let _ = std::fs::remove_file(&tmp);
                return Err(PlatformError::Internal(format!(
                    "write sealed secret failed: {e}"
                )));
            }
            if let Err(e) = file.sync_all() {
                let _ = std::fs::remove_file(&tmp);
                return Err(PlatformError::Internal(format!(
                    "sync sealed secret failed: {e}"
                )));
            }
        }
        if let Err(err) = harden_path_user_only_acl(&tmp) {
            let _ = std::fs::remove_file(&tmp);
            return Err(err);
        }
        if let Err(e) = std::fs::rename(&tmp, &path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(PlatformError::Internal(format!(
                "rename sealed secret failed: {e}"
            )));
        }
        harden_path_user_only_acl(&path)?;
        Ok(())
    }

    fn get_secret(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, PlatformError> {
        let path = self.entry_path(service, account)?;
        if !path.exists() {
            return Ok(None);
        }
        let sealed = std::fs::read(&path)
            .map_err(|e| PlatformError::Internal(format!("read sealed secret failed: {e}")))?;
        let entropy = Self::entry_entropy(service, account);
        let plain = dpapi_unprotect(&sealed, &entropy)?;
        Ok(Some(plain))
    }

    fn delete_secret(&self, service: &str, account: &str) -> Result<bool, PlatformError> {
        let path = self.entry_path(service, account)?;
        if !path.exists() {
            return Ok(false);
        }
        std::fs::remove_file(&path)
            .map_err(|e| PlatformError::Internal(format!("delete sealed secret failed: {e}")))?;
        Ok(true)
    }

    fn has_secret(&self, service: &str, account: &str) -> Result<bool, PlatformError> {
        let path = self.entry_path(service, account)?;
        Ok(path.exists())
    }

    fn is_biometric_available(&self) -> bool {
        #[cfg(windows)]
        {
            // Windows Hello availability requires WinRT UserConsentVerifier async call on an
            // interactive desktop session; report false safely when queried synchronously here.
            false
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    fn authenticate_biometric(&self, reason: &str) -> Result<BiometricOutcome, PlatformError> {
        if reason.trim().is_empty() {
            return Err(PlatformError::InvalidInput(
                "biometric prompt reason cannot be empty".to_string(),
            ));
        }
        Ok(BiometricOutcome::Unavailable)
    }
}

#[cfg(windows)]
mod win_dpapi {
    use aether_platform::PlatformError;
    use core::ffi::c_void;
    use std::ptr;
    use zeroize::{Zeroize, Zeroizing};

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
                    // SAFETY: `pb_data` was allocated by DPAPI with `cb_data` bytes.
                    let slice = unsafe { std::slice::from_raw_parts_mut(self.blob.pb_data, len) };
                    slice.zeroize();
                }
                // SAFETY: `pb_data` was allocated via `LocalAlloc` by DPAPI.
                unsafe {
                    LocalFree(self.blob.pb_data.cast());
                }
                self.blob.pb_data = ptr::null_mut();
                self.blob.cb_data = 0;
            }
        }
    }

    pub fn protect(plaintext: &[u8], entropy: &[u8]) -> Result<Vec<u8>, PlatformError> {
        let cb_data = u32::try_from(plaintext.len())
            .map_err(|_| PlatformError::InvalidInput("secret exceeds u32 length".to_string()))?;
        let cb_ent = u32::try_from(entropy.len())
            .map_err(|_| PlatformError::InvalidInput("entropy exceeds u32 length".to_string()))?;
        let in_blob = DataBlob {
            cb_data,
            pb_data: plaintext.as_ptr() as *mut u8,
        };
        let ent_blob = DataBlob {
            cb_data: cb_ent,
            pb_data: entropy.as_ptr() as *mut u8,
        };
        let ent_ptr = if entropy.is_empty() {
            ptr::null()
        } else {
            &ent_blob as *const DataBlob
        };
        let mut out_blob = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };

        // SAFETY: `in_blob` and `ent_blob` reference valid slices for the call duration.
        let ok = unsafe {
            CryptProtectData(
                &in_blob,
                ptr::null(),
                ent_ptr,
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 {
            // SAFETY: Reads the calling thread's last Win32 error immediately after `CryptProtectData` failed.
            let code = unsafe { GetLastError() };
            return Err(PlatformError::SealingFailed(format!(
                "CryptProtectData failed with Win32 error {code}"
            )));
        }

        let guard = LocalBlobGuard {
            blob: out_blob,
            zeroize_on_drop: false,
        };
        let len = guard.blob.cb_data as usize;
        if guard.blob.pb_data.is_null() && len > 0 {
            return Err(PlatformError::SealingFailed(
                "CryptProtectData returned null buffer".to_string(),
            ));
        }
        let slice = if len == 0 {
            &[]
        } else {
            // SAFETY: `CryptProtectData` populated `cb_data` bytes at `pb_data`.
            unsafe { std::slice::from_raw_parts(guard.blob.pb_data, len) }
        };
        Ok(slice.to_vec())
    }

    pub fn unprotect(
        ciphertext: &[u8],
        entropy: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, PlatformError> {
        let cb_data = u32::try_from(ciphertext.len())
            .map_err(|_| PlatformError::InvalidInput("cipher exceeds u32 length".to_string()))?;
        let cb_ent = u32::try_from(entropy.len())
            .map_err(|_| PlatformError::InvalidInput("entropy exceeds u32 length".to_string()))?;
        let in_blob = DataBlob {
            cb_data,
            pb_data: ciphertext.as_ptr() as *mut u8,
        };
        let ent_blob = DataBlob {
            cb_data: cb_ent,
            pb_data: entropy.as_ptr() as *mut u8,
        };
        let ent_ptr = if entropy.is_empty() {
            ptr::null()
        } else {
            &ent_blob as *const DataBlob
        };
        let mut out_blob = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };

        // SAFETY: `in_blob` and `ent_blob` reference valid slices for the call duration.
        let ok = unsafe {
            CryptUnprotectData(
                &in_blob,
                ptr::null_mut(),
                ent_ptr,
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 {
            // SAFETY: Reads the calling thread's last Win32 error immediately after `CryptUnprotectData` failed.
            let code = unsafe { GetLastError() };
            return Err(PlatformError::SealingFailed(format!(
                "CryptUnprotectData failed with Win32 error {code}"
            )));
        }

        let guard = LocalBlobGuard {
            blob: out_blob,
            zeroize_on_drop: true,
        };
        let len = guard.blob.cb_data as usize;
        if guard.blob.pb_data.is_null() && len > 0 {
            return Err(PlatformError::SealingFailed(
                "CryptUnprotectData returned null buffer".to_string(),
            ));
        }
        let slice = if len == 0 {
            &[]
        } else {
            // SAFETY: `CryptUnprotectData` populated `cb_data` bytes at `pb_data`.
            unsafe { std::slice::from_raw_parts(guard.blob.pb_data, len) }
        };
        Ok(Zeroizing::new(slice.to_vec()))
    }
}

#[cfg(not(windows))]
mod win_dpapi {
    use aether_platform::PlatformError;
    use zeroize::Zeroizing;

    pub fn protect(_plaintext: &[u8], _entropy: &[u8]) -> Result<Vec<u8>, PlatformError> {
        Err(PlatformError::Unsupported(
            "DPAPI is only available on Windows".to_string(),
        ))
    }

    pub fn unprotect(
        _ciphertext: &[u8],
        _entropy: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, PlatformError> {
        Err(PlatformError::Unsupported(
            "DPAPI is only available on Windows".to_string(),
        ))
    }
}

#[cfg(windows)]
mod win_acl {
    use aether_platform::PlatformError;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, LocalFree, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, HANDLE,
        HLOCAL,
    };
    use windows::Win32::Security::Authorization::{
        SetEntriesInAclW, EXPLICIT_ACCESS_W, NO_MULTIPLE_TRUSTEE, SET_ACCESS, TRUSTEE_IS_SID,
        TRUSTEE_IS_USER, TRUSTEE_IS_WELL_KNOWN_GROUP, TRUSTEE_W,
    };
    use windows::Win32::Security::{
        CreateWellKnownSid, GetTokenInformation, InitializeSecurityDescriptor,
        SetKernelObjectSecurity, SetSecurityDescriptorControl, SetSecurityDescriptorDacl,
        TokenUser, WinLocalSystemSid, ACL, DACL_SECURITY_INFORMATION, NO_INHERITANCE,
        PSECURITY_DESCRIPTOR, PSID, SECURITY_DESCRIPTOR, SECURITY_MAX_SID_SIZE, SE_DACL_PROTECTED,
        SUB_CONTAINERS_AND_OBJECTS_INHERIT, TOKEN_QUERY, TOKEN_USER,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ALL_ACCESS, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, WRITE_DAC,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    struct WinHandleGuard(HANDLE);
    impl Drop for WinHandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: valid token handle opened by `OpenProcessToken`.
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

    struct AclGuard(*mut ACL);
    impl Drop for AclGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `ACL` allocated by `SetEntriesInAclW`.
                unsafe {
                    let _ = LocalFree(Some(HLOCAL(self.0.cast())));
                }
            }
        }
    }

    pub fn harden_path_user_only_acl(path: &Path) -> Result<(), PlatformError> {
        let mut token = HANDLE::default();
        // SAFETY: `GetCurrentProcess()` returns the current process pseudo-handle.
        unsafe {
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)
                .map_err(|e| PlatformError::PermissionDenied(format!("OpenProcessToken: {e}")))?;
        }
        let _token_guard = WinHandleGuard(token);

        let mut needed: u32 = 0;
        // SAFETY: Queries required buffer size for `TokenUser` using a valid open token handle and null output buffer.
        let first_ok = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed) };
        if first_ok.is_ok() || needed == 0 {
            // SAFETY: Reads the calling thread's last Win32 error immediately after `GetTokenInformation` failed.
            let code = unsafe { GetLastError() };
            if code != ERROR_INSUFFICIENT_BUFFER {
                return Err(PlatformError::Internal(format!(
                    "GetTokenInformation size query failed: {}",
                    code.0
                )));
            }
        }

        let mut token_user_buf = vec![0u8; needed as usize];
        // SAFETY: `token_user_buf` is allocated to `needed` bytes.
        unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                Some(token_user_buf.as_mut_ptr().cast()),
                needed,
                &mut needed,
            )
            .map_err(|e| PlatformError::Internal(format!("GetTokenInformation: {e}")))?;
        }
        if (needed as usize) < std::mem::size_of::<TOKEN_USER>() {
            return Err(PlatformError::Internal(
                "truncated TOKEN_USER buffer".to_string(),
            ));
        }
        // SAFETY: `needed >= size_of::<TOKEN_USER>()` was verified above and `token_user_buf` was populated by `GetTokenInformation`.
        let user_sid: PSID = unsafe { (*token_user_buf.as_ptr().cast::<TOKEN_USER>()).User.Sid };

        let mut system_sid_buf = [0u8; SECURITY_MAX_SID_SIZE as usize];
        let mut system_sid_len = system_sid_buf.len() as u32;
        // SAFETY: `system_sid_buf` is sized to `SECURITY_MAX_SID_SIZE` and matches `system_sid_len`.
        unsafe {
            CreateWellKnownSid(
                WinLocalSystemSid,
                None,
                Some(PSID(system_sid_buf.as_mut_ptr().cast())),
                &mut system_sid_len,
            )
            .map_err(|e| PlatformError::Internal(format!("CreateWellKnownSid: {e}")))?;
        }
        let system_sid = PSID(system_sid_buf.as_mut_ptr().cast());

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
                    ptstrName: PWSTR(user_sid.0.cast()),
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
                    ptstrName: PWSTR(system_sid.0.cast()),
                },
            },
        ];

        let mut new_dacl: *mut ACL = ptr::null_mut();
        // SAFETY: `entries` references live stack SIDs for the call; any returned `ACL` is freed by `AclGuard`.
        let acl_err = unsafe { SetEntriesInAclW(Some(&entries), None, &mut new_dacl) };
        if acl_err != ERROR_SUCCESS {
            return Err(PlatformError::Internal(format!(
                "SetEntriesInAclW failed: {}",
                acl_err.0
            )));
        }
        let _acl_guard = AclGuard(new_dacl);

        const SECURITY_DESCRIPTOR_REVISION: u32 = 1;
        let mut sd = SECURITY_DESCRIPTOR::default();
        let sd_ptr = PSECURITY_DESCRIPTOR((&mut sd as *mut SECURITY_DESCRIPTOR).cast());
        // SAFETY: `sd` is stack-allocated and `new_dacl` remains valid until `_acl_guard` drops.
        unsafe {
            InitializeSecurityDescriptor(sd_ptr, SECURITY_DESCRIPTOR_REVISION)
                .map_err(|e| PlatformError::Internal(format!("InitializeSecurityDescriptor: {e}")))?;
            SetSecurityDescriptorDacl(sd_ptr, true, Some(new_dacl), false)
                .map_err(|e| PlatformError::Internal(format!("SetSecurityDescriptorDacl: {e}")))?;
            SetSecurityDescriptorControl(sd_ptr, SE_DACL_PROTECTED, SE_DACL_PROTECTED)
                .map_err(|e| PlatformError::Internal(format!("SetSecurityDescriptorControl: {e}")))?;
        }

        let wide_path: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // Apply O(1) non-recursively on the single file/directory handle via `SetKernelObjectSecurity`.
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
            .map_err(|e| {
                PlatformError::PermissionDenied(format!(
                    "CreateFileW(WRITE_DAC) failed on '{}': {e}",
                    path.display()
                ))
            })?
        };
        let _obj_guard = WinHandleGuard(obj_handle);

        // SAFETY: `obj_handle` has `WRITE_DAC` access and `sd_ptr` points to a valid
        // `SECURITY_DESCRIPTOR` referencing `new_dacl`.
        unsafe {
            SetKernelObjectSecurity(obj_handle, DACL_SECURITY_INFORMATION, sd_ptr).map_err(
                |e| {
                    PlatformError::PermissionDenied(format!(
                        "SetKernelObjectSecurity failed on '{}': {e}",
                        path.display()
                    ))
                },
            )?;
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod win_acl {
    use aether_platform::PlatformError;
    use std::path::Path;

    pub fn harden_path_user_only_acl(_path: &Path) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(
            "NTFS DACL hardening is only available on Windows".to_string(),
        ))
    }
}
