use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

const ALLOWED_PT_BINARY_BASES: &[&str] = &[
    "obfs4proxy",
    "snowflake-client",
    "webtunnel-client",
    "conjure-client",
];

pub(super) fn allowed_pt_binary_name(transport: &str) -> Option<&'static str> {
    match transport.trim().to_ascii_lowercase().as_str() {
        "obfs4" | "meek_lite" => Some("obfs4proxy"),
        "snowflake" => Some("snowflake-client"),
        "webtunnel" => Some("webtunnel-client"),
        "conjure" => Some("conjure-client"),
        _ => None,
    }
}

fn pt_binary_filename(base_name: &str) -> String {
    if cfg!(target_os = "windows") {
        format!("{base_name}.exe")
    } else {
        base_name.to_string()
    }
}

fn is_allowed_pt_filename(file_name: &str) -> bool {
    if file_name.is_empty()
        || file_name.contains(['/', '\\', ':', '\0'])
        || file_name.chars().any(char::is_control)
    {
        return false;
    }
    let mut comps = Path::new(file_name).components();
    if !matches!(
        (comps.next(), comps.next()),
        (Some(Component::Normal(_)), None)
    ) {
        return false;
    }
    let stem = if cfg!(target_os = "windows") {
        let Some(s) = file_name
            .strip_suffix(".exe")
            .or_else(|| file_name.strip_suffix(".EXE"))
        else {
            return false;
        };
        s
    } else {
        file_name
    };
    ALLOWED_PT_BINARY_BASES
        .iter()
        .any(|allowed| stem.eq_ignore_ascii_case(allowed))
}

fn is_symlink_or_reparse(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

/// Ensures `child` is strictly inside `parent` using a trailing path separator check so
/// sibling directories such as `<root>/pt-evil/obfs4proxy` can never match `<root>/pt`.
pub(in crate::tor) fn is_strictly_contained_with_sep(parent: &Path, child: &Path) -> bool {
    if !parent.is_absolute() || !child.is_absolute() || child == parent {
        return false;
    }
    if !child.starts_with(parent) {
        return false;
    }
    let parent_str = parent.to_string_lossy();
    let child_str = child.to_string_lossy();
    let sep = std::path::MAIN_SEPARATOR;
    let prefix = if parent_str.ends_with(sep) || (cfg!(windows) && parent_str.ends_with('/')) {
        parent_str.into_owned()
    } else {
        format!("{parent_str}{sep}")
    };
    if cfg!(windows) {
        child_str
            .to_ascii_lowercase()
            .starts_with(&prefix.to_ascii_lowercase())
    } else {
        child_str.starts_with(&prefix)
    }
}

/// Verifies a pluggable transport directory under user-writable `<data_dir>/pt`.
///
/// Trust boundary note:
/// - `<exe_dir>/pt` is always preferred over `<data_dir>/pt` so user-writable state cannot
///   shadow the installed application binaries.
/// - On Unix, `<data_dir>/pt` must not be group- or world-writable (`mode & 0o022 == 0`).
/// - On Windows, `<data_dir>/pt` is opened with `FILE_FLAG_OPEN_REPARSE_POINT` and verified via
///   `GetSecurityInfo` on the handle to reject reparse points and untrusted write-granting ACEs.
fn check_data_dir_pt_acl(pt_dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::symlink_metadata(pt_dir)
            .map_err(|e| format!("failed checking permissions on '{}': {e}", pt_dir.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "pluggable transport directory '{}' must not be a symlink",
                pt_dir.display()
            ));
        }
        let mode = meta.permissions().mode();
        if (mode & 0o022) != 0 {
            return Err(format!(
                "pluggable transport directory '{}' must not be group- or world-writable (mode {mode:o})",
                pt_dir.display()
            ));
        }
    }
    #[cfg(target_os = "windows")]
    {
        check_windows_pt_dir_acl(pt_dir)?;
    }
    #[cfg(all(not(unix), not(target_os = "windows")))]
    {
        let _ = pt_dir;
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn check_windows_pt_dir_acl(pt_dir: &Path) -> Result<(), String> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{
        CloseHandle, LocalFree, ERROR_SUCCESS, HANDLE, HLOCAL, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{
        CreateWellKnownSid, EqualSid, GetAce, GetTokenInformation, TokenUser,
        WinBuiltinAdministratorsSid, WinCreatorOwnerSid, WinLocalSystemSid, ACCESS_ALLOWED_ACE,
        ACL, DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_MAX_SID_SIZE,
        TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, DELETE,
        FILE_APPEND_DATA, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, FILE_WRITE_EA, OPEN_EXISTING, READ_CONTROL,
        WRITE_DAC, WRITE_OWNER,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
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

    let wide_path: Vec<u16> = pt_dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    // SAFETY: Queries current process token user SID, well-known SIDs, opens `pt_dir` with
    // `FILE_FLAG_OPEN_REPARSE_POINT` (never following junctions/symlinks), rejects reparse
    // points via `GetFileInformationByHandle`, and reads the DACL via `GetSecurityInfo` on the
    // pinned handle before closing handles and freeing `sd`.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err("failed opening process token for PT directory ACL check".into());
        }
        let mut needed = 0u32;
        let _ = GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        if needed == 0 {
            CloseHandle(token);
            return Err("failed sizing TOKEN_USER buffer for PT directory ACL check".into());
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
            return Err("failed reading process user SID for PT directory ACL check".into());
        }
        let user_sid: PSID = (*(user_buf.as_ptr().cast::<TOKEN_USER>())).User.Sid;
        if user_sid.is_null() {
            return Err("process token user SID was null during PT directory ACL check".into());
        }

        let system_buf = make_well_known_sid(WinLocalSystemSid)?;
        let admins_buf = make_well_known_sid(WinBuiltinAdministratorsSid)?;
        let creator_buf = make_well_known_sid(WinCreatorOwnerSid)?;
        let system_sid: PSID = system_buf.as_ptr().cast_mut().cast();
        let admins_sid: PSID = admins_buf.as_ptr().cast_mut().cast();
        let creator_sid: PSID = creator_buf.as_ptr().cast_mut().cast();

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

        let res = (|| -> Result<(), String> {
            let mut file_info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
            if GetFileInformationByHandle(dir_handle, &mut file_info) == 0 {
                return Err(format!(
                    "failed inspecting handle metadata on pluggable transport directory '{}'",
                    pt_dir.display()
                ));
            }
            if (file_info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
                return Err(format!(
                    "pluggable transport directory '{}' must not be a reparse point",
                    pt_dir.display()
                ));
            }

            let mut dacl: *mut ACL = std::ptr::null_mut();
            let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
            let status = GetSecurityInfo(
                dir_handle,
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
                    "failed inspecting Windows ACL on pluggable transport directory '{}' (win32 error {status})",
                    pt_dir.display()
                ));
            }
            let inner = (|| -> Result<(), String> {
                if dacl.is_null() {
                    return Err(format!(
                        "pluggable transport directory '{}' has a NULL DACL granting unrestricted write access",
                        pt_dir.display()
                    ));
                }
                let ace_count = (*dacl).AceCount as u32;
                for i in 0..ace_count {
                    let mut ace_raw: *mut c_void = std::ptr::null_mut();
                    if GetAce(dacl, i, &mut ace_raw) == 0 || ace_raw.is_null() {
                        return Err(format!(
                            "failed reading ACE {i} on pluggable transport directory '{}'",
                            pt_dir.display()
                        ));
                    }
                    let ace = ace_raw.cast::<ACCESS_ALLOWED_ACE>();
                    if (*ace).Header.AceType != ACCESS_ALLOWED_ACE_TYPE {
                        continue;
                    }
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
                            "pluggable transport directory '{}' grants write access (mask {:#x}) to an untrusted Windows SID",
                            pt_dir.display(),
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
        })();
        CloseHandle(dir_handle);
        res
    }
}

/// Opens a pluggable transport binary without following symlinks/reparse points and verifies
/// via handle metadata that it is a regular file (never a directory or reparse point).
fn open_regular_pt_binary(path: &Path) -> Result<(std::fs::File, u64), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use std::os::windows::io::FromRawHandle;
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::FileSystem::{
            CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_SHARE_READ, OPEN_EXISTING,
        };

        const GENERIC_READ: u32 = 0x8000_0000;
        let wide_path: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide_path` is NUL-terminated UTF-16. On success, `handle` is validated as a
        // non-reparse regular file before ownership transfers to `std::fs::File::from_raw_handle`.
        unsafe {
            let handle = CreateFileW(
                wide_path.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE {
                return Err(format!(
                    "failed opening pluggable transport binary '{}': {}",
                    path.display(),
                    std::io::Error::last_os_error()
                ));
            }
            let mut file_info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
            if GetFileInformationByHandle(handle, &mut file_info) == 0 {
                let err = std::io::Error::last_os_error();
                CloseHandle(handle);
                return Err(format!(
                    "failed inspecting handle metadata on pluggable transport binary '{}': {err}",
                    path.display()
                ));
            }
            if (file_info.dwFileAttributes
                & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY))
                != 0
            {
                CloseHandle(handle);
                return Err(format!(
                    "pluggable transport binary '{}' is invalid or a reparse point",
                    path.display()
                ));
            }
            let size = ((file_info.nFileSizeHigh as u64) << 32) | (file_info.nFileSizeLow as u64);
            let file = std::fs::File::from_raw_handle(handle as _);
            Ok((file, size))
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut opts = std::fs::OpenOptions::new();
        opts.read(true);
        #[cfg(all(target_os = "linux", any(target_arch = "arm", target_arch = "aarch64")))]
        opts.custom_flags(0o0100000); // O_NOFOLLOW (Linux arm/aarch64)
        #[cfg(all(
            target_os = "linux",
            not(any(target_arch = "arm", target_arch = "aarch64"))
        ))]
        opts.custom_flags(0o0400000); // O_NOFOLLOW (Linux x86/x86_64/etc.)
        #[cfg(any(
            target_os = "macos",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd"
        ))]
        opts.custom_flags(0x0100); // O_NOFOLLOW (macOS/BSD)
        let file = opts.open(path).map_err(|e| {
            format!(
                "failed opening pluggable transport binary '{}': {e}",
                path.display()
            )
        })?;
        let meta = file.metadata().map_err(|e| {
            format!(
                "failed inspecting pluggable transport binary '{}': {e}",
                path.display()
            )
        })?;
        if is_symlink_or_reparse(&meta) || !meta.is_file() {
            return Err(format!(
                "pluggable transport binary '{}' is invalid or a symlink",
                path.display()
            ));
        }
        Ok((file, meta.len()))
    }
    #[cfg(all(not(unix), not(target_os = "windows")))]
    {
        let meta = std::fs::symlink_metadata(path).map_err(|e| {
            format!(
                "failed inspecting pluggable transport binary '{}': {e}",
                path.display()
            )
        })?;
        if is_symlink_or_reparse(&meta) || !meta.is_file() {
            return Err(format!(
                "pluggable transport binary '{}' is invalid or a symlink",
                path.display()
            ));
        }
        let file = std::fs::File::open(path).map_err(|e| {
            format!(
                "failed opening pluggable transport binary '{}': {e}",
                path.display()
            )
        })?;
        Ok((file, meta.len()))
    }
}

fn sha256_handle_hex(file: std::fs::File, path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    const MAX_PT_BINARY_BYTES: u64 = 128 * 1024 * 1024;
    let mut hasher = Sha256::new();
    let mut limited = file.take(MAX_PT_BINARY_BYTES + 1);
    let mut buf = [0u8; 8192];
    let mut total = 0u64;
    loop {
        let n = limited.read(&mut buf).map_err(|e| {
            format!(
                "failed reading pluggable transport binary '{}': {e}",
                path.display()
            )
        })?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > MAX_PT_BINARY_BYTES {
            return Err(format!(
                "pluggable transport binary '{}' exceeds 128 MiB size limit",
                path.display()
            ));
        }
        hasher.update(&buf[..n]);
    }
    Ok(aether_core::crypto_util::hex_encode(&hasher.finalize()))
}

/// Computes lowercase hex SHA-256 of a file using a reparse-safe open handle bounded to 128 MiB.
pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let (file, _size) = open_regular_pt_binary(path)?;
    sha256_handle_hex(file, path)
}

/// Pre-launch integrity verification hook for pluggable transport binaries.
/// Opens the file without following symlinks/reparse points, verifies it is non-empty via handle
/// metadata, and hashes that same handle when a pinned SHA-256 hex digest is supplied.
pub fn verify_pt_binary_file(path: &Path, expected_sha256_hex: Option<&str>) -> Result<(), String> {
    let (file, size) = open_regular_pt_binary(path)?;
    if size == 0 {
        return Err(format!(
            "pluggable transport binary '{}' is invalid, empty, or a reparse point",
            path.display()
        ));
    }
    if let Some(expected) = expected_sha256_hex.map(str::trim).filter(|s| !s.is_empty()) {
        if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("invalid pinned SHA-256 hex digest format for pluggable transport".into());
        }
        let actual = sha256_handle_hex(file, path)?;
        let expected_lower = expected.to_ascii_lowercase();
        if !bool::from(subtle::ConstantTimeEq::ct_eq(
            actual.as_bytes(),
            expected_lower.as_bytes(),
        )) {
            return Err(format!(
                "pluggable transport binary '{}' failed SHA-256 integrity verification",
                path.display()
            ));
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn verify_pt_authenticode_windows(path: &Path, require_signature: bool) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::core::GUID;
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

    let wide_path: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: wide_path.as_ptr(),
        hFile: std::ptr::null_mut(),
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // Use whole-chain revocation verification against cached CRL/OCSP material so offline
    // environments are not blocked while avoiding `WTD_REVOKE_NONE` blind acceptance.
    let mut trust_data = WINTRUST_DATA {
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
    };

    // SAFETY: `file_info`, `wide_path`, `action`, and `trust_data` remain valid for both
    // `WTD_STATEACTION_VERIFY` and the paired `WTD_STATEACTION_CLOSE` cleanup call.
    let status = unsafe {
        let verify_status = WinVerifyTrust(
            std::ptr::null_mut(),
            &mut action,
            std::ptr::addr_of_mut!(trust_data).cast(),
        );
        trust_data.dwStateAction = WTD_STATEACTION_CLOSE;
        let _ = WinVerifyTrust(
            std::ptr::null_mut(),
            &mut action,
            std::ptr::addr_of_mut!(trust_data).cast(),
        );
        verify_status
    };

    if status == 0 {
        return Ok(());
    }
    if status == TRUST_E_NOSIGNATURE && !require_signature {
        // Unsigned pluggable transport binaries are only permitted when explicitly opted out
        // (or on debug builds without AETHER_PT_REQUIRE_SIGNATURE=1).
        return Ok(());
    }
    Err(format!(
        "pluggable transport binary '{}' failed Windows Authenticode verification (status {status:#x})",
        path.display()
    ))
}

fn env_is_truthy(key: &str) -> bool {
    std::env::var(key)
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
}

/// Default pre-launch verification policy for `build_tor_client_config`:
/// - Fails closed when `AETHER_PT_SHA256_<BINARY>` or `AETHER_PT_SHA256` is configured and
///   either malformed or mismatched.
/// - On Windows release builds (`!cfg!(debug_assertions)`), requires a valid Authenticode
///   signature by default unless the operator explicitly opts out via `AETHER_PT_ALLOW_UNSIGNED=1`.
/// - On Windows debug builds, runs Authenticode verification and rejects invalid signatures;
///   unsigned binaries are rejected when `AETHER_PT_REQUIRE_SIGNATURE=1`.
pub fn verify_pt_binary_with_policy(path: &Path, transport: &str) -> Result<(), String> {
    let specific_key = allowed_pt_binary_name(transport).map(|base| {
        format!(
            "AETHER_PT_SHA256_{}",
            base.to_ascii_uppercase().replace('-', "_")
        )
    });
    let pinned_sha256 = specific_key
        .as_deref()
        .and_then(|k| std::env::var(k).ok())
        .or_else(|| std::env::var("AETHER_PT_SHA256").ok());

    if let Some(ref expected) = pinned_sha256 {
        let trimmed = expected.trim();
        if trimmed.is_empty() {
            return Err("configured AETHER_PT_SHA256 digest is empty (fail closed)".into());
        }
        verify_pt_binary_file(path, Some(trimmed))?;
        return Ok(());
    }

    verify_pt_binary_file(path, None)?;

    #[cfg(target_os = "windows")]
    {
        let require_sig = if cfg!(debug_assertions) {
            env_is_truthy("AETHER_PT_REQUIRE_SIGNATURE")
        } else {
            !env_is_truthy("AETHER_PT_ALLOW_UNSIGNED")
        };
        verify_pt_authenticode_windows(path, require_sig)?;
    }

    Ok(())
}

#[cfg(all(test, target_os = "windows"))]
pub(in crate::tor) fn restrict_dir_acl_for_test(dir: &Path) -> Result<(), String> {
    let out = std::process::Command::new("icacls")
        .arg(dir)
        .args(["/inheritance:r", "/grant:r"])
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

/// Strictly resolves an allowlisted pluggable transport binary, preferring installed
/// `<exe_dir>/pt/<name>(.exe)` BEFORE user-writable `<data_dir>/pt/<name>(.exe)`.
/// Never passes unqualified names that search OS `PATH` or CWD, and rejects symlinks,
/// NTFS reparse points/junctions, non-regular files, and path escapes.
pub fn resolve_pt_binary_path(
    data_dir: &Path,
    exe_dir: Option<&Path>,
    transport: &str,
) -> Result<PathBuf, String> {
    resolve_pt_binary_path_with_verifier(data_dir, exe_dir, transport, |path| {
        verify_pt_binary_file(path, None)
    })
}

/// Variant of `resolve_pt_binary_path` that runs a caller-supplied Authenticode or pinned
/// SHA-256 verification hook against the canonicalized candidate before returning it.
pub fn resolve_pt_binary_path_with_verifier<F>(
    data_dir: &Path,
    exe_dir: Option<&Path>,
    transport: &str,
    verifier: F,
) -> Result<PathBuf, String>
where
    F: Fn(&Path) -> Result<(), String>,
{
    let base_name = allowed_pt_binary_name(transport)
        .ok_or_else(|| format!("unsupported Tor pluggable transport '{transport}'"))?;
    let file_name = pt_binary_filename(base_name);
    resolve_pt_binary_file_with_verifier(data_dir, exe_dir, &file_name, verifier)
}

#[cfg(test)]
pub(in crate::tor) fn resolve_pt_binary_file(
    data_dir: &Path,
    exe_dir: Option<&Path>,
    file_name: &str,
) -> Result<PathBuf, String> {
    resolve_pt_binary_file_with_verifier(data_dir, exe_dir, file_name, |path| {
        verify_pt_binary_file(path, None)
    })
}

pub(super) fn resolve_pt_binary_file_with_verifier<F>(
    data_dir: &Path,
    exe_dir: Option<&Path>,
    file_name: &str,
    verifier: F,
) -> Result<PathBuf, String>
where
    F: Fn(&Path) -> Result<(), String>,
{
    if !is_allowed_pt_filename(file_name) {
        return Err(format!(
            "rejected disallowed pluggable transport executable name '{file_name}'"
        ));
    }

    // Prefer installed `<exe_dir>/pt` over user-writable `<data_dir>/pt` to prevent shadowing.
    let mut roots: Vec<(&Path, bool)> = Vec::with_capacity(2);
    if let Some(dir) = exe_dir.filter(|p| !p.as_os_str().is_empty()) {
        roots.push((dir, false));
    }
    if !data_dir.as_os_str().is_empty() {
        roots.push((data_dir, true));
    }

    for (root, is_user_writable_data_dir) in roots {
        let Ok(canon_root) = std::fs::canonicalize(root) else {
            continue;
        };
        let pt_dir = canon_root.join("pt");
        let pt_meta = match std::fs::symlink_metadata(&pt_dir) {
            Ok(m) => m,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => {
                return Err(format!(
                    "failed inspecting pluggable transport directory '{}': {e}",
                    pt_dir.display()
                ));
            }
        };
        if is_symlink_or_reparse(&pt_meta) {
            return Err(format!(
                "pluggable transport directory '{}' must not be a symlink or reparse point",
                pt_dir.display()
            ));
        }
        if !pt_meta.is_dir() {
            return Err(format!(
                "pluggable transport path '{}' is not a directory",
                pt_dir.display()
            ));
        }
        if is_user_writable_data_dir {
            check_data_dir_pt_acl(&pt_dir)?;
        }
        let canon_pt_dir = std::fs::canonicalize(&pt_dir).map_err(|e| {
            format!(
                "failed canonicalizing pluggable transport directory '{}': {e}",
                pt_dir.display()
            )
        })?;
        if !is_strictly_contained_with_sep(&canon_root, &canon_pt_dir) {
            return Err(format!(
                "pluggable transport directory '{}' escaped allowed root '{}'",
                canon_pt_dir.display(),
                canon_root.display()
            ));
        }

        let candidate = canon_pt_dir.join(file_name);
        let cand_meta = match std::fs::symlink_metadata(&candidate) {
            Ok(m) => m,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => {
                return Err(format!(
                    "failed inspecting pluggable transport binary '{}': {e}",
                    candidate.display()
                ));
            }
        };
        if is_symlink_or_reparse(&cand_meta) {
            return Err(format!(
                "pluggable transport binary '{}' must not be a symlink or reparse point",
                candidate.display()
            ));
        }
        if !cand_meta.is_file() {
            return Err(format!(
                "pluggable transport path '{}' is not a regular file",
                candidate.display()
            ));
        }
        let canon_cand = std::fs::canonicalize(&candidate).map_err(|e| {
            format!(
                "failed canonicalizing pluggable transport binary '{}': {e}",
                candidate.display()
            )
        })?;
        if !is_strictly_contained_with_sep(&canon_pt_dir, &canon_cand)
            || !is_strictly_contained_with_sep(&canon_root, &canon_cand)
        {
            return Err(format!(
                "pluggable transport binary '{}' escaped allowed pt directory '{}'",
                canon_cand.display(),
                canon_pt_dir.display()
            ));
        }
        verifier(&canon_cand)?;
        return Ok(canon_cand);
    }

    Err(format!(
        "pluggable transport binary '{file_name}' not found under canonicalized <exe_dir>/pt or <data_dir>/pt"
    ))
}
