//! Windows Authenticode verification, signer thumbprint matching, and handle-pinned
//! `WinVerifyTrust` validation.

use std::path::Path;

pub(crate) fn normalize_cert_thumbprint(raw: &str) -> Option<String> {
    let hex: String = raw
        .trim()
        .chars()
        .filter(|&c| c != ':' && !c.is_ascii_whitespace())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex)
    } else {
        None
    }
}

pub(crate) fn compare_signer_thumbprints(staged_hex: &str, expected_hex: &str) -> bool {
    let (Some(a), Some(b)) = (
        normalize_cert_thumbprint(staged_hex),
        normalize_cert_thumbprint(expected_hex),
    ) else {
        return false;
    };
    aether_core::sync::constant_time_eq(a.as_bytes(), b.as_bytes())
}

#[cfg(target_os = "windows")]
fn verify_authenticode_impl(path: &Path, h_file: *mut std::ffi::c_void) -> Result<String, String> {
    use crate::limiter::to_wide_os;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    const WTD_UI_NONE: u32 = 2;
    const WTD_REVOKE_WHOLECHAIN: u32 = 1;
    const WTD_CHOICE_FILE: u32 = 1;
    const WTD_STATEACTION_VERIFY: u32 = 1;
    const WTD_STATEACTION_CLOSE: u32 = 2;
    const CERT_SHA256_HASH_PROP_ID: u32 = 107;
    const INVALID_HANDLE_VALUE: *mut c_void = (-1isize) as *mut c_void;

    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    struct WinTrustFileInfo {
        cb_struct: u32,
        pcwsz_file_path: *const u16,
        h_file: *mut c_void,
        pg_known_subject: *const Guid,
    }

    #[repr(C)]
    struct WinTrustData {
        cb_struct: u32,
        p_policy_callback_data: *mut c_void,
        p_sip_client_data: *mut c_void,
        dw_ui_choice: u32,
        fdw_revocation_checks: u32,
        dw_union_choice: u32,
        p_file: *mut WinTrustFileInfo,
        dw_state_action: u32,
        h_wvt_state_data: *mut c_void,
        pwsz_url_reference: *mut u16,
        dw_prov_flags: u32,
        dw_ui_context: u32,
        p_signature_settings: *mut c_void,
    }

    #[repr(C)]
    struct CryptProviderCert {
        cb_struct: u32,
        p_cert: *const c_void,
    }

    #[link(name = "wintrust")]
    extern "system" {
        fn WinVerifyTrust(
            hwnd: *mut c_void,
            pg_action_id: *mut Guid,
            p_wvt_data: *mut WinTrustData,
        ) -> i32;
        fn WTHelperProvDataFromStateData(h_state_data: *mut c_void) -> *mut c_void;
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
    }

    struct WinTrustStateGuard {
        action_guid: Guid,
        trust_data: WinTrustData,
    }

    impl Drop for WinTrustStateGuard {
        fn drop(&mut self) {
            self.trust_data.dw_state_action = WTD_STATEACTION_CLOSE;
            // SAFETY: Closes the WinTrust state handle created by `WTD_STATEACTION_VERIFY`.
            unsafe {
                let _ = WinVerifyTrust(
                    INVALID_HANDLE_VALUE,
                    &mut self.action_guid,
                    &mut self.trust_data,
                );
            }
        }
    }

    // WINTRUST_ACTION_GENERIC_VERIFY_V2 {00AAC56B-CD44-11d0-8CC2-00C04FC295EE}
    let action_guid = Guid {
        data1: 0x00AA_C56B,
        data2: 0xCD44,
        data3: 0x11D0,
        data4: [0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE],
    };

    let wide_path = to_wide_os(path.as_os_str());
    let mut file_info = WinTrustFileInfo {
        cb_struct: std::mem::size_of::<WinTrustFileInfo>() as u32,
        pcwsz_file_path: wide_path.as_ptr(),
        h_file,
        pg_known_subject: null(),
    };
    let trust_data = WinTrustData {
        cb_struct: std::mem::size_of::<WinTrustData>() as u32,
        p_policy_callback_data: null_mut(),
        p_sip_client_data: null_mut(),
        dw_ui_choice: WTD_UI_NONE,
        fdw_revocation_checks: WTD_REVOKE_WHOLECHAIN,
        dw_union_choice: WTD_CHOICE_FILE,
        p_file: &mut file_info,
        dw_state_action: WTD_STATEACTION_VERIFY,
        h_wvt_state_data: null_mut(),
        pwsz_url_reference: null_mut(),
        dw_prov_flags: 0,
        dw_ui_context: 0,
        p_signature_settings: null_mut(),
    };

    let mut guard = WinTrustStateGuard {
        action_guid,
        trust_data,
    };

    // SAFETY: `action_guid`, `trust_data`, `file_info`, and `wide_path` remain live for the
    // synchronous `WinVerifyTrust` call and subsequent state-data helper queries before `guard` drops.
    // `h_file` (when non-null) is borrowed from an open `File` and is not closed by `WinVerifyTrust`.
    unsafe {
        let status = WinVerifyTrust(
            INVALID_HANDLE_VALUE,
            &mut guard.action_guid,
            &mut guard.trust_data,
        );
        if status != 0 {
            return Err(format!(
                "Authenticode signature verification failed (WinVerifyTrust 0x{:08X})",
                status as u32
            ));
        }
        let prov_data = WTHelperProvDataFromStateData(guard.trust_data.h_wvt_state_data);
        if prov_data.is_null() {
            return Err("Authenticode signer chain state data is missing".into());
        }
        let signer = WTHelperGetProvSignerFromChain(prov_data, 0, 0, 0);
        if signer.is_null() {
            return Err("Authenticode primary signer info is missing".into());
        }
        let prov_cert = WTHelperGetProvCertFromChain(signer, 0);
        if prov_cert.is_null() || (*prov_cert).p_cert.is_null() {
            return Err("Authenticode leaf signer certificate is missing".into());
        }
        let mut hash = [0u8; 32];
        let mut hash_len = hash.len() as u32;
        let ok = CertGetCertificateContextProperty(
            (*prov_cert).p_cert,
            CERT_SHA256_HASH_PROP_ID,
            hash.as_mut_ptr().cast(),
            &mut hash_len,
        );
        if ok == 0 || hash_len != 32 {
            return Err(
                "Failed extracting SHA-256 thumbprint from Authenticode signer cert".into(),
            );
        }
        Ok(hash.iter().map(|b| format!("{b:02x}")).collect())
    }
}

#[cfg(target_os = "windows")]
pub fn verify_authenticode_signature_and_thumbprint(path: &Path) -> Result<String, String> {
    verify_authenticode_impl(path, std::ptr::null_mut())
}

#[cfg(target_os = "windows")]
pub fn verify_authenticode_signature(path: &Path) -> Result<(), String> {
    verify_authenticode_signature_and_thumbprint(path).map(|_| ())
}

#[cfg(target_os = "windows")]
fn check_signer_against_reference(staged_fp: &str, reference_exe: &Path) -> Result<(), String> {
    if let Some(pinned_raw) = option_env!("AETHER_RELEASE_CERT_THUMBPRINT") {
        let trimmed = pinned_raw.trim();
        if !trimmed.is_empty() && !compare_signer_thumbprints(staged_fp, trimmed) {
            return Err(
                "Staged update signer certificate does not match pinned release thumbprint".into(),
            );
        }
    }
    let ref_fp = verify_authenticode_signature_and_thumbprint(reference_exe)?;
    if !compare_signer_thumbprints(staged_fp, &ref_fp) {
        return Err(
            "Staged update Authenticode signer certificate does not match current executable"
                .into(),
        );
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn verify_authenticode_handle_matching_signer(
    locked_file: &mut std::fs::File,
    staged_path: &Path,
    reference_exe: &Path,
) -> Result<(), String> {
    use std::io::{Seek, SeekFrom};
    use std::os::windows::io::AsRawHandle;

    locked_file
        .seek(SeekFrom::Start(0))
        .map_err(|e| format!("Failed rewinding locked staging file before Authenticode: {e}"))?;
    let staged_fp = verify_authenticode_impl(staged_path, locked_file.as_raw_handle())?;
    locked_file
        .seek(SeekFrom::Start(0))
        .map_err(|e| format!("Failed rewinding locked staging file after Authenticode: {e}"))?;
    check_signer_against_reference(&staged_fp, reference_exe)
}

#[cfg(not(target_os = "windows"))]
pub fn verify_authenticode_signature(_path: &Path) -> Result<(), String> {
    Err("Authenticode verification is only supported on Windows".into())
}

#[cfg(not(target_os = "windows"))]
pub fn verify_authenticode_handle_matching_signer(
    _locked_file: &mut std::fs::File,
    _staged_path: &Path,
    _reference_exe: &Path,
) -> Result<(), String> {
    Err("Authenticode verification is only supported on Windows".into())
}
