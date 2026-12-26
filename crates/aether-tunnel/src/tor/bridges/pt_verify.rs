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
fn check_windows_handle_dacl(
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
fn check_windows_pt_dir_acl(pt_dir: &Path) -> Result<(), String> {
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

fn check_pt_binary_handle_acl(file: &std::fs::File, path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = file
            .metadata()
            .map_err(|e| format!("failed checking permissions on '{}': {e}", path.display()))?;
        let mode = meta.permissions().mode();
        if (mode & 0o022) != 0 {
            return Err(format!(
                "pluggable transport binary '{}' must not be group- or world-writable (mode {mode:o})",
                path.display()
            ));
        }
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::io::AsRawHandle;
        check_windows_handle_dacl(file.as_raw_handle() as _, path)?;
    }
    #[cfg(all(not(unix), not(target_os = "windows")))]
    {
        let _ = (file, path);
    }
    Ok(())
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
                GENERIC_READ | windows_sys::Win32::Storage::FileSystem::READ_CONTROL,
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

fn sha256_handle_hex_borrowed(file: &mut std::fs::File, path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Seek, SeekFrom};
    const MAX_PT_BINARY_BYTES: u64 = 128 * 1024 * 1024;
    file.seek(SeekFrom::Start(0)).map_err(|e| {
        format!(
            "failed rewinding pluggable transport binary '{}': {e}",
            path.display()
        )
    })?;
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
    let _ = file.seek(SeekFrom::Start(0));
    Ok(aether_core::crypto_util::hex_encode(&hasher.finalize()))
}

/// Computes lowercase hex SHA-256 of a file using a reparse-safe open handle bounded to 128 MiB.
pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let (mut file, _size) = open_regular_pt_binary(path)?;
    sha256_handle_hex_borrowed(&mut file, path)
}

fn verify_pt_binary_handle(
    file: &mut std::fs::File,
    path: &Path,
    expected_sha256_hex: Option<&str>,
) -> Result<(), String> {
    let size = file
        .metadata()
        .map_err(|e| {
            format!(
                "failed inspecting pluggable transport binary '{}': {e}",
                path.display()
            )
        })?
        .len();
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
        let actual = sha256_handle_hex_borrowed(file, path)?;
        let expected_lower = expected.to_ascii_lowercase();
        if !aether_core::crypto_util::constant_time_eq(actual.as_bytes(), expected_lower.as_bytes())
        {
            return Err(format!(
                "pluggable transport binary '{}' failed SHA-256 integrity verification",
                path.display()
            ));
        }
    }
    Ok(())
}

/// Pre-launch integrity verification hook for pluggable transport binaries.
/// Opens the file without following symlinks/reparse points, verifies it is non-empty via handle
/// metadata, and hashes that same handle when a pinned SHA-256 hex digest is supplied.
pub fn verify_pt_binary_file(path: &Path, expected_sha256_hex: Option<&str>) -> Result<(), String> {
    let (mut file, _size) = open_regular_pt_binary(path)?;
    verify_pt_binary_handle(&mut file, path, expected_sha256_hex)
}

#[cfg(target_os = "windows")]
fn normalize_hex_thumbprint(raw: &str) -> Option<String> {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|&c| c != ':' && !c.is_ascii_whitespace())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if clean.len() == 64 && clean.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(clean)
    } else {
        None
    }
}

#[cfg(target_os = "windows")]
fn verify_pt_signer_pin(
    signer_thumbprint: &str,
    signer_org: &str,
    signer_cn: &str,
    transport: &str,
) -> Result<(), String> {
    let specific_key = allowed_pt_binary_name(transport).map(|base| {
        format!(
            "AETHER_PT_SIGNER_THUMBPRINT_{}",
            base.to_ascii_uppercase().replace('-', "_")
        )
    });
    let env_thumb = specific_key
        .as_deref()
        .and_then(|k| std::env::var(k).ok())
        .or_else(|| std::env::var("AETHER_PT_SIGNER_THUMBPRINT").ok());
    if let Some(raw_pin) = env_thumb {
        let Some(expected) = normalize_hex_thumbprint(&raw_pin) else {
            return Err(
                "configured AETHER_PT_SIGNER_THUMBPRINT is invalid (expected 64-hex SHA-256)"
                    .into(),
            );
        };
        if aether_core::crypto_util::constant_time_eq(
            signer_thumbprint.as_bytes(),
            expected.as_bytes(),
        ) {
            return Ok(());
        }
        return Err(
            "pluggable transport signer certificate does not match pinned AETHER_PT_SIGNER_THUMBPRINT"
                .into(),
        );
    }

    if let Some(release_pin) = option_env!("AETHER_RELEASE_CERT_THUMBPRINT") {
        if let Some(expected) = normalize_hex_thumbprint(release_pin) {
            if aether_core::crypto_util::constant_time_eq(
                signer_thumbprint.as_bytes(),
                expected.as_bytes(),
            ) {
                return Ok(());
            }
        }
    }

    // Default pinned publishers for official Tor Project pluggable transport binaries.
    let is_tor_project = matches!(
        signer_org.trim(),
        "The Tor Project, Inc." | "The Tor Project" | "Tor Project, Inc."
    ) || matches!(
        signer_cn.trim(),
        "The Tor Project, Inc." | "Tor Project, Inc."
    );
    if is_tor_project {
        return Ok(());
    }

    Err(format!(
        "pluggable transport signer '{signer_cn}' (O='{signer_org}', thumbprint={signer_thumbprint}) is not pinned; configure AETHER_PT_SHA256 or AETHER_PT_SIGNER_THUMBPRINT"
    ))
}

#[cfg(target_os = "windows")]
fn verify_pt_authenticode_windows_handle(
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

fn env_is_truthy(key: &str) -> bool {
    std::env::var(key)
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
}

/// Handle-pinned pre-launch verification policy:
/// - Fails closed when `AETHER_PT_SHA256_<BINARY>` or `AETHER_PT_SHA256` is configured and
///   either empty, malformed, or mismatched.
/// - On Windows release builds (`!cfg!(any(test, debug_assertions))`), ALWAYS requires a valid
///   pinned Authenticode signature (`AETHER_PT_ALLOW_UNSIGNED` is disabled in release builds).
/// - On Windows test/debug builds, runs Authenticode + signer-pin verification and rejects invalid
///   signatures; unsigned binaries are rejected when `AETHER_PT_REQUIRE_SIGNATURE=1` unless
///   `AETHER_PT_ALLOW_UNSIGNED=1`.
pub(in crate::tor) fn verify_pt_binary_with_policy_handle(
    file: &mut std::fs::File,
    path: &Path,
    transport: &str,
) -> Result<(), String> {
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
        verify_pt_binary_handle(file, path, Some(trimmed))?;
        return Ok(());
    }

    verify_pt_binary_handle(file, path, None)?;

    #[cfg(target_os = "windows")]
    {
        #[cfg(any(test, debug_assertions))]
        let require_sig = if env_is_truthy("AETHER_PT_ALLOW_UNSIGNED") {
            false
        } else {
            env_is_truthy("AETHER_PT_REQUIRE_SIGNATURE")
        };
        #[cfg(not(any(test, debug_assertions)))]
        let require_sig = {
            let _ = env_is_truthy; // suppress unused warning in release builds
            true
        };
        verify_pt_authenticode_windows_handle(file, path, transport, require_sig)?;
    }

    Ok(())
}

/// Default pre-launch verification policy for pluggable transport binaries.
pub fn verify_pt_binary_with_policy(path: &Path, transport: &str) -> Result<(), String> {
    let (mut file, _size) = open_regular_pt_binary(path)?;
    verify_pt_binary_with_policy_handle(&mut file, path, transport)
}

/// Verified pluggable transport binary holding its `FILE_SHARE_READ`-only handle open until
/// dropped so the file cannot be modified or replaced between verification and process spawn.
pub struct VerifiedPtBinary {
    pub path: PathBuf,
    _handle: std::fs::File,
}

impl VerifiedPtBinary {
    pub fn into_parts(self) -> (PathBuf, std::fs::File) {
        (self.path, self._handle)
    }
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

#[cfg(all(test, target_os = "windows"))]
pub(in crate::tor) fn restrict_file_acl_for_test(file: &Path) -> Result<(), String> {
    let out = std::process::Command::new("icacls")
        .arg(file)
        .args(["/inheritance:r", "/grant:r"])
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

/// Variant of `resolve_pt_binary_path_with_verifier` that returns the verified path together
/// with its open `FILE_SHARE_READ`-only handle so callers can keep it pinned through spawn.
pub(in crate::tor) fn resolve_pt_binary_path_pinned_with_verifier<F>(
    data_dir: &Path,
    exe_dir: Option<&Path>,
    transport: &str,
    verifier: F,
) -> Result<VerifiedPtBinary, String>
where
    F: Fn(&Path, &mut std::fs::File) -> Result<(), String>,
{
    let base_name = allowed_pt_binary_name(transport)
        .ok_or_else(|| format!("unsupported Tor pluggable transport '{transport}'"))?;
    let file_name = pt_binary_filename(base_name);
    resolve_pt_binary_file_pinned_with_verifier(data_dir, exe_dir, &file_name, verifier)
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
    resolve_pt_binary_path_pinned_with_verifier(data_dir, exe_dir, transport, |path, _file| {
        verifier(path)
    })
    .map(|v| v.path)
}

#[cfg(test)]
pub(in crate::tor) fn resolve_pt_binary_file(
    data_dir: &Path,
    exe_dir: Option<&Path>,
    file_name: &str,
) -> Result<PathBuf, String> {
    resolve_pt_binary_file_pinned_with_verifier(data_dir, exe_dir, file_name, |path, file| {
        verify_pt_binary_handle(file, path, None)
    })
    .map(|v| v.path)
}

pub(super) fn resolve_pt_binary_file_pinned_with_verifier<F>(
    data_dir: &Path,
    exe_dir: Option<&Path>,
    file_name: &str,
    verifier: F,
) -> Result<VerifiedPtBinary, String>
where
    F: Fn(&Path, &mut std::fs::File) -> Result<(), String>,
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
            // Check BOTH parent `<data_dir>` and `<data_dir>/pt` DACLs against untrusted write ACEs.
            check_data_dir_pt_acl(&canon_root)?;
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
        // Keep `FILE_SHARE_READ`-only handle open across DACL check, verification, and spawn.
        let (mut file, _size) = open_regular_pt_binary(&canon_cand)?;
        if is_user_writable_data_dir {
            check_pt_binary_handle_acl(&file, &canon_cand)?;
        }
        verifier(&canon_cand, &mut file)?;
        return Ok(VerifiedPtBinary {
            path: canon_cand,
            _handle: file,
        });
    }

    Err(format!(
        "pluggable transport binary '{file_name}' not found under canonicalized <exe_dir>/pt or <data_dir>/pt"
    ))
}
