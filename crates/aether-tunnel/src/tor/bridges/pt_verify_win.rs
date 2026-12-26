//! Windows DACL, Authenticode signer-pin, and test ACL helpers for pluggable transports.

use super::pt_verify::verify_pt_signer_pin;
use std::path::Path;

#[cfg(target_os = "windows")]
pub(super) fn check_windows_handle_dacl(
    handle: windows_sys::Win32::Foundation::HANDLE,
    label_path: &Path,
) -> Result<(), String> {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, ERROR_SUCCESS, HANDLE, HLOCAL};
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{
        CreateWellKnownSid, EqualSid, GetAce, GetTokenInformation, TokenUser,
        WinBuiltinAdministratorsSid, WinCreatorOwnerSid, WinLocalSystemSid, ACCESS_ALLOWED_ACE,
        ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
        SECURITY_MAX_SID_SIZE, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, DELETE, FILE_APPEND_DATA,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, FILE_WRITE_EA,
        WRITE_DAC, WRITE_OWNER,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    const ACCESS_ALLOWED_ACE_TYPE: u8 = 0x0;
    const ACCESS_ALLOWED_COMPOUND_ACE_TYPE: u8 = 0x4;
    const ACCESS_ALLOWED_OBJECT_ACE_TYPE: u8 = 0x5;
    const ACCESS_ALLOWED_CALLBACK_ACE_TYPE: u8 = 0x9;
    const ACCESS_ALLOWED_CALLBACK_OBJECT_ACE_TYPE: u8 = 0xB;
    const SYSTEM_MANDATORY_LABEL_ACE_TYPE: u8 = 0x11;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const GENERIC_ALL: u32 = 0x1000_0000;
    const WRITE_MASK: u32 = FILE_WRITE_DATA
        | FILE_APPEND_DATA
        | FILE_WRITE_EA
        | FILE_WRITE_ATTRIBUTES
        | DELETE
        | WRITE_DAC
        | WRITE_OWNER
        | GENERIC_WRITE
        | GENERIC_ALL;

    let make_well_known_sid = |sid_type: i32| -> Result<Vec<usize>, String> {
        let mut cb = SECURITY_MAX_SID_SIZE;
        let words = (cb as usize).div_ceil(std::mem::size_of::<usize>());
        let mut buf = vec![0usize; words];
        // SAFETY: `buf` is aligned to `usize` and holds at least `SECURITY_MAX_SID_SIZE` bytes.
        let ok = unsafe {
            CreateWellKnownSid(
                sid_type,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut cb,
            )
        };
        if ok == 0 {
            return Err("failed constructing trusted Windows SID for PT ACL check".into());
        }
        Ok(buf)
    };

    // SAFETY: Queries current process token user SID, well-known SIDs, verifies the open handle
    // is not a reparse point via `GetFileInformationByHandle`, and reads the DACL via
    // `GetSecurityInfo` on the pinned handle before freeing `sd`. Does not close `handle`.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err("failed opening process token for PT ACL check".into());
        }
        let mut needed = 0u32;
        let _ = GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        if needed == 0 {
            CloseHandle(token);
            return Err("failed sizing TOKEN_USER buffer for PT ACL check".into());
        }
        let words = (needed as usize).div_ceil(std::mem::size_of::<usize>());
        let mut user_buf = vec![0usize; words];
        let tok_ok = GetTokenInformation(
            token,
            TokenUser,
            user_buf.as_mut_ptr().cast(),
            needed,
            &mut needed,
        );
        CloseHandle(token);
        if tok_ok == 0 {
            return Err("failed reading process user SID for PT ACL check".into());
        }
        let user_sid: PSID = (*(user_buf.as_ptr().cast::<TOKEN_USER>())).User.Sid;
        if user_sid.is_null() {
            return Err("process token user SID was null during PT ACL check".into());
        }

        let system_buf = make_well_known_sid(WinLocalSystemSid)?;
        let admins_buf = make_well_known_sid(WinBuiltinAdministratorsSid)?;
        let creator_buf = make_well_known_sid(WinCreatorOwnerSid)?;
        let system_sid: PSID = system_buf.as_ptr().cast_mut().cast();
        let admins_sid: PSID = admins_buf.as_ptr().cast_mut().cast();
        let creator_sid: PSID = creator_buf.as_ptr().cast_mut().cast();

        let mut file_info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
        if GetFileInformationByHandle(handle, &mut file_info) == 0 {
            return Err(format!(
                "failed inspecting handle metadata on pluggable transport path '{}'",
                label_path.display()
            ));
        }
        if (file_info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return Err(format!(
                "pluggable transport path '{}' must not be a reparse point",
                label_path.display()
            ));
        }

        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let status = GetSecurityInfo(
            handle,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut sd,
        );
        if status != ERROR_SUCCESS {
            if !sd.is_null() {
                LocalFree(sd as HLOCAL);
            }
            return Err(format!(
                "failed inspecting Windows ACL on pluggable transport path '{}' (win32 error {status})",
                label_path.display()
            ));
        }
        let inner = (|| -> Result<(), String> {
            if dacl.is_null() {
                return Err(format!(
                    "pluggable transport path '{}' has a NULL DACL granting unrestricted write access",
                    label_path.display()
                ));
            }
            let ace_count = (*dacl).AceCount as u32;
            for i in 0..ace_count {
                let mut ace_raw: *mut c_void = std::ptr::null_mut();
                if GetAce(dacl, i, &mut ace_raw) == 0 || ace_raw.is_null() {
                    return Err(format!(
                        "failed reading ACE {i} on pluggable transport path '{}'",
                        label_path.display()
                    ));
                }
                let header = ace_raw.cast::<ACE_HEADER>();
                let ace_type = (*header).AceType;
                let ace_size = usize::from((*header).AceSize);
                if ace_size < std::mem::size_of::<ACE_HEADER>() {
                    return Err(format!(
                        "malformed ACE {i} size on pluggable transport path '{}'",
                        label_path.display()
                    ));
                }
                if matches!(
                    ace_type,
                    ACCESS_ALLOWED_COMPOUND_ACE_TYPE
                        | ACCESS_ALLOWED_OBJECT_ACE_TYPE
                        | ACCESS_ALLOWED_CALLBACK_ACE_TYPE
                        | ACCESS_ALLOWED_CALLBACK_OBJECT_ACE_TYPE
                ) || ace_type > SYSTEM_MANDATORY_LABEL_ACE_TYPE
                {
                    return Err(format!(
                        "pluggable transport path '{}' contains disallowed ACE type {ace_type:#x} (fail-closed)",
                        label_path.display()
                    ));
                }
                if ace_type != ACCESS_ALLOWED_ACE_TYPE {
                    continue;
                }
                if ace_size < std::mem::size_of::<ACCESS_ALLOWED_ACE>() {
                    return Err(format!(
                        "truncated ACCESS_ALLOWED_ACE {i} on pluggable transport path '{}'",
                        label_path.display()
                    ));
                }
                let ace = ace_raw.cast::<ACCESS_ALLOWED_ACE>();
                if ((*ace).Mask & WRITE_MASK) == 0 {
                    continue;
                }
                let ace_sid = std::ptr::addr_of!((*ace).SidStart)
                    .cast_mut()
                    .cast::<c_void>();
                let is_trusted = EqualSid(ace_sid, user_sid) != 0
                    || EqualSid(ace_sid, system_sid) != 0
                    || EqualSid(ace_sid, admins_sid) != 0
                    || EqualSid(ace_sid, creator_sid) != 0;
                if !is_trusted {
                    return Err(format!(
                        "pluggable transport path '{}' grants write access (mask {:#x}) to an untrusted Windows SID",
                        label_path.display(),
                        (*ace).Mask
                    ));
                }
            }
            Ok(())
        })();
        if !sd.is_null() {
            LocalFree(sd as HLOCAL);
        }
        inner
    }
}

#[cfg(target_os = "windows")]
pub(super) fn check_windows_pt_dir_acl(pt_dir: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, READ_CONTROL,
    };

    let wide_path: Vec<u16> = pt_dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `wide_path` is NUL-terminated UTF-16; `FILE_FLAG_OPEN_REPARSE_POINT` prevents
    // following junctions/symlinks; `dir_handle` is always closed before return.
    unsafe {
        let dir_handle = CreateFileW(
            wide_path.as_ptr(),
            READ_CONTROL,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        );
        if dir_handle == INVALID_HANDLE_VALUE {
            return Err(format!(
                "failed opening pluggable transport directory '{}' for ACL inspection",
                pt_dir.display()
            ));
        }
        let res = check_windows_handle_dacl(dir_handle, pt_dir);
        CloseHandle(dir_handle);
        res
    }
}

#[cfg(target_os = "windows")]
pub(super) fn verify_pt_authenticode_windows_handle(
    file: &mut std::fs::File,
    path: &Path,
    transport: &str,
    require_signature: bool,
) -> Result<(), String> {
    use std::ffi::c_void;
    use std::io::{Seek, SeekFrom};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::core::GUID;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Security::WinTrust::{
        WinVerifyTrust, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
        WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE, WTD_REVOKE_WHOLECHAIN,
        WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
    };

    const WINTRUST_ACTION_GENERIC_VERIFY_V2: GUID = GUID {
        data1: 0x00AA_C56B,
        data2: 0xCD44,
        data3: 0x11D0,
        data4: [0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE],
    };
    const TRUST_E_NOSIGNATURE: i32 = 0x800B_0100u32 as i32;
    const CERT_SHA256_HASH_PROP_ID: u32 = 107;
    const CERT_NAME_SIMPLE_DISPLAY_TYPE: u32 = 4;
    const CERT_NAME_ATTR_TYPE: u32 = 3;

    #[repr(C)]
    struct CryptProviderCert {
        cb_struct: u32,
        p_cert: *const c_void,
    }

    #[link(name = "wintrust")]
    extern "system" {
        fn WTHelperProvDataFromStateData(h_state_data: HANDLE) -> *mut c_void;
        fn WTHelperGetProvSignerFromChain(
            p_prov_data: *mut c_void,
            idx_signer: u32,
            f_counter_signer: i32,
            idx_counter_signer: u32,
        ) -> *mut c_void;
        fn WTHelperGetProvCertFromChain(
            p_sgnr: *mut c_void,
            idx_cert: u32,
        ) -> *const CryptProviderCert;
    }

    #[link(name = "crypt32")]
    extern "system" {
        fn CertGetCertificateContextProperty(
            p_cert_context: *const c_void,
            dw_prop_id: u32,
            pv_data: *mut c_void,
            pcb_data: *mut u32,
        ) -> i32;
        fn CertGetNameStringW(
            p_cert_context: *const c_void,
            dw_type: u32,
            dw_flags: u32,
            pv_type_para: *const c_void,
            psz_name_string: *mut u16,
            cch_name_string: u32,
        ) -> u32;
    }

    struct WinTrustStateGuard {
        action: GUID,
        trust_data: WINTRUST_DATA,
    }

    impl Drop for WinTrustStateGuard {
        fn drop(&mut self) {
            self.trust_data.dwStateAction = WTD_STATEACTION_CLOSE;
            // SAFETY: Closes the WinTrust state handle created by `WTD_STATEACTION_VERIFY`.
            unsafe {
                let _ = WinVerifyTrust(
                    std::ptr::null_mut(),
                    &mut self.action,
                    std::ptr::addr_of_mut!(self.trust_data).cast(),
                );
            }
        }
    }

    let read_cert_name = |cert: *const c_void, name_type: u32, oid: Option<&[u8]>| -> String {
        let mut buf = [0u16; 256];
        let pv = oid
            .map(|b| b.as_ptr().cast::<c_void>())
            .unwrap_or(std::ptr::null());
        // SAFETY: `cert` is a valid `PCCERT_CONTEXT` held alive by `WinTrustStateGuard`, and `buf`
        // holds 256 UTF-16 code units; `oid`, when provided, is NUL-terminated.
        let len = unsafe { CertGetNameStringW(cert, name_type, 0, pv, buf.as_mut_ptr(), 256) };
        if len <= 1 {
            String::new()
        } else {
            String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)])
        }
    };

    file.seek(SeekFrom::Start(0)).map_err(|e| {
        format!(
            "failed rewinding pluggable transport binary '{}' before Authenticode verify: {e}",
            path.display()
        )
    })?;
    let wide_path: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: wide_path.as_ptr(),
        hFile: file.as_raw_handle() as HANDLE,
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut guard = WinTrustStateGuard {
        action: WINTRUST_ACTION_GENERIC_VERIFY_V2,
        // Use whole-chain revocation verification against cached CRL/OCSP material so offline
        // environments are not blocked while avoiding `WTD_REVOKE_NONE` blind acceptance.
        trust_data: WINTRUST_DATA {
            cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
            pPolicyCallbackData: std::ptr::null_mut(),
            pSIPClientData: std::ptr::null_mut(),
            dwUIChoice: WTD_UI_NONE,
            fdwRevocationChecks: WTD_REVOKE_WHOLECHAIN,
            dwUnionChoice: WTD_CHOICE_FILE,
            Anonymous: WINTRUST_DATA_0 {
                pFile: &mut file_info,
            },
            dwStateAction: WTD_STATEACTION_VERIFY,
            hWVTStateData: std::ptr::null_mut(),
            pwszURLReference: std::ptr::null_mut(),
            dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
            dwUIContext: 0,
            pSignatureSettings: std::ptr::null_mut(),
        },
    };

    // SAFETY: `file_info`, `wide_path`, `guard.action`, and `guard.trust_data` remain valid for
    // `WTD_STATEACTION_VERIFY`, certificate inspection, and paired `WTD_STATEACTION_CLOSE` on drop.
    // `hFile` is borrowed from `file` and is NOT closed by `WinVerifyTrust`.
    let status = unsafe {
        WinVerifyTrust(
            std::ptr::null_mut(),
            &mut guard.action,
            std::ptr::addr_of_mut!(guard.trust_data).cast(),
        )
    };
    let _ = file.seek(SeekFrom::Start(0));

    if status == 0 {
        let (thumbprint, org, cn) = unsafe {
            let prov_data = WTHelperProvDataFromStateData(guard.trust_data.hWVTStateData);
            if prov_data.is_null() {
                return Err("PT Authenticode signer chain state data is missing".into());
            }
            let signer = WTHelperGetProvSignerFromChain(prov_data, 0, 0, 0);
            if signer.is_null() {
                return Err("PT Authenticode primary signer info is missing".into());
            }
            let prov_cert = WTHelperGetProvCertFromChain(signer, 0);
            if prov_cert.is_null() || (*prov_cert).p_cert.is_null() {
                return Err("PT Authenticode leaf signer certificate is missing".into());
            }
            let mut hash = [0u8; 32];
            let mut hash_len = hash.len() as u32;
            if CertGetCertificateContextProperty(
                (*prov_cert).p_cert,
                CERT_SHA256_HASH_PROP_ID,
                hash.as_mut_ptr().cast(),
                &mut hash_len,
            ) == 0
                || hash_len != 32
            {
                return Err(
                    "failed extracting SHA-256 thumbprint from PT Authenticode signer cert".into(),
                );
            }
            let thumb = aether_core::crypto_util::hex_encode(&hash);
            let org = read_cert_name(
                (*prov_cert).p_cert,
                CERT_NAME_ATTR_TYPE,
                Some(b"2.5.4.10\0"),
            );
            let cn = read_cert_name((*prov_cert).p_cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, None);
            (thumb, org, cn)
        };
        return verify_pt_signer_pin(&thumbprint, &org, &cn, transport);
    }
    if status == TRUST_E_NOSIGNATURE && !require_signature {
        // Unsigned pluggable transport binaries are only permitted in test/debug builds.
        return Ok(());
    }
    Err(format!(
        "pluggable transport binary '{}' failed Windows Authenticode verification (status {status:#x})",
        path.display()
    ))
}

#[cfg(all(test, target_os = "windows"))]
pub(in crate::tor) fn restrict_dir_acl_for_test(dir: &Path) -> Result<(), String> {
    let out = std::process::Command::new("icacls")
        .arg(dir)
        .args(["/inheritance:r", "/remove", "*S-1-5-32-545", "/grant:r"])
        .arg(format!(
            "{}:(OI)(CI)F",
            std::env::var("USERNAME").unwrap_or_else(|_| "CURRENT_USER".into())
        ))
        .args(["*S-1-5-18:(OI)(CI)F", "*S-1-5-32-544:(OI)(CI)F"])
        .output()
        .map_err(|e| format!("failed invoking icacls: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "icacls failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(())
}

#[cfg(all(test, target_os = "windows"))]
pub(in crate::tor) fn grant_untrusted_write_acl_for_test(
    path: &Path,
    is_dir: bool,
) -> Result<(), String> {
    let ace = if is_dir {
        "*S-1-5-32-545:(OI)(CI)W"
    } else {
        "*S-1-5-32-545:W"
    };
    let out = std::process::Command::new("icacls")
        .arg(path)
        .args(["/grant", ace])
        .output()
        .map_err(|e| format!("failed invoking icacls: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "icacls failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(())
}

#[cfg(all(test, target_os = "windows"))]
pub(in crate::tor) fn restrict_file_acl_for_test(file: &Path) -> Result<(), String> {
    let out = std::process::Command::new("icacls")
        .arg(file)
        .args(["/inheritance:r", "/remove", "*S-1-5-32-545", "/grant:r"])
        .arg(format!(
            "{}:F",
            std::env::var("USERNAME").unwrap_or_else(|_| "CURRENT_USER".into())
        ))
        .args(["*S-1-5-18:F", "*S-1-5-32-544:F"])
        .output()
        .map_err(|e| format!("failed invoking icacls: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "icacls failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(())
}
