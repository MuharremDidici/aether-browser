use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use arti_client::config::BridgeConfigBuilder;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeLineError {
    pub index: usize,
    pub line: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default)]
pub struct ParsedBridges {
    pub valid_lines: Vec<String>,
    pub builders: Vec<BridgeConfigBuilder>,
    pub transports: Vec<String>,
    pub warnings: Vec<BridgeLineError>,
}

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
    if !matches!((comps.next(), comps.next()), (Some(Component::Normal(_)), None)) {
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
pub(super) fn is_strictly_contained_with_sep(parent: &Path, child: &Path) -> bool {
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

/// Hard upper bound on serialized Tor bridge cache files read from disk (256 KiB).
const MAX_BRIDGE_CACHE_FILE_BYTES: u64 = 256 * 1024;

/// Verifies a pluggable transport directory under user-writable `<data_dir>/pt`.
///
/// Trust boundary note:
/// - `<exe_dir>/pt` is always preferred over `<data_dir>/pt` so user-writable state cannot
///   shadow the installed application binaries.
/// - On Unix, `<data_dir>/pt` must not be group- or world-writable (`mode & 0o022 == 0`).
/// - On Windows, `<data_dir>/pt` must have a non-null DACL where every write-granting
///   `ACCESS_ALLOWED_ACE` belongs strictly to the current user, `LocalSystem`, `Administrators`,
///   or `CreatorOwner`.
fn check_data_dir_pt_acl(pt_dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::symlink_metadata(pt_dir)
            .map_err(|e| format!("failed checking permissions on '{}': {e}", pt_dir.display()))?
            .permissions()
            .mode();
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
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, ERROR_SUCCESS, HANDLE, HLOCAL};
    use windows_sys::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{
        CreateWellKnownSid, EqualSid, GetAce, GetTokenInformation, TokenUser,
        WinBuiltinAdministratorsSid, WinCreatorOwnerSid, WinLocalSystemSid, ACCESS_ALLOWED_ACE,
        ACL, DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_MAX_SID_SIZE,
        TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_APPEND_DATA, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, FILE_WRITE_EA,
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
        let ok = unsafe { CreateWellKnownSid(sid_type, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut cb) };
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

    // SAFETY: Queries current process token user SID, trusted well-known SIDs, and the
    // directory DACL via documented Win32 APIs using aligned `Vec<usize>` buffers; releases
    // `token` with `CloseHandle` and `sd` with `LocalFree` before returning.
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

        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let status = GetNamedSecurityInfoW(
            wide_path.as_ptr(),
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
        let res = (|| -> Result<(), String> {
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
                let ace_sid = std::ptr::addr_of!((*ace).SidStart).cast_mut().cast::<c_void>();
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
        res
    }
}

/// Computes lowercase hex SHA-256 of a file using an open handle bounded to 128 MiB.
pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    const MAX_PT_BINARY_BYTES: u64 = 128 * 1024 * 1024;
    let file = std::fs::File::open(path)
        .map_err(|e| format!("failed opening pluggable transport binary '{}': {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut limited = file.take(MAX_PT_BINARY_BYTES + 1);
    let mut buf = [0u8; 8192];
    let mut total = 0u64;
    loop {
        let n = limited
            .read(&mut buf)
            .map_err(|e| format!("failed reading pluggable transport binary '{}': {e}", path.display()))?;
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

/// Pre-launch integrity verification hook for pluggable transport binaries.
/// Verifies a pinned lowercase/uppercase SHA-256 hex digest when supplied, and rejects empty files.
pub fn verify_pt_binary_file(path: &Path, expected_sha256_hex: Option<&str>) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("failed inspecting pluggable transport binary '{}': {e}", path.display()))?;
    if is_symlink_or_reparse(&meta) || !meta.is_file() || meta.len() == 0 {
        return Err(format!(
            "pluggable transport binary '{}' is invalid, empty, or a reparse point",
            path.display()
        ));
    }
    if let Some(expected) = expected_sha256_hex.map(str::trim).filter(|s| !s.is_empty()) {
        if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("invalid pinned SHA-256 hex digest format for pluggable transport".into());
        }
        let actual = sha256_file_hex(path)?;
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
        WinVerifyTrust, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CHOICE_FILE,
        WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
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
    let mut trust_data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        pPolicyCallbackData: std::ptr::null_mut(),
        pSIPClientData: std::ptr::null_mut(),
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &mut file_info,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        hWVTStateData: std::ptr::null_mut(),
        pwszURLReference: std::ptr::null_mut(),
        dwProvFlags: 0,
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
        eprintln!(
            "[aether-tunnel] warning: pluggable transport '{}' has no Authenticode signature (set AETHER_PT_REQUIRE_SIGNATURE=1 to reject unsigned binaries)",
            path.display()
        );
        return Ok(());
    }
    Err(format!(
        "pluggable transport binary '{}' failed Windows Authenticode verification (status {status:#x})",
        path.display()
    ))
}

/// Default pre-launch verification policy for `build_tor_client_config`:
/// - Fails closed when `AETHER_PT_SHA256_<BINARY>` or `AETHER_PT_SHA256` is configured and
///   either malformed or mismatched.
/// - On Windows, runs Authenticode verification via `WinVerifyTrust`, rejecting any invalid or
///   tampered signature unconditionally and rejecting unsigned binaries when
///   `AETHER_PT_REQUIRE_SIGNATURE=1` (or `true`).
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
        let require_sig = std::env::var("AETHER_PT_REQUIRE_SIGNATURE")
            .ok()
            .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"));
        verify_pt_authenticode_windows(path, require_sig)?;
    }

    Ok(())
}

#[cfg(all(test, target_os = "windows"))]
pub(super) fn restrict_dir_acl_for_test(dir: &Path) -> Result<(), String> {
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
pub(super) fn resolve_pt_binary_file(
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

/// Parses Tor bridge / pluggable transport lines using Arti's `BridgeConfigBuilder`.
/// Blank lines and `#` comments are skipped; malformed lines are ignored gracefully and
/// returned as structured `BridgeLineError` warnings.
pub fn parse_tor_bridge_lines(lines: &[String]) -> ParsedBridges {
    let mut out = ParsedBridges::default();
    for (idx, raw) in lines.iter().enumerate() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.chars().any(|c| c.is_control() && c != '\t') {
            out.warnings.push(BridgeLineError {
                index: idx,
                line: trimmed.chars().take(120).collect(),
                reason: "bridge line contains disallowed control characters".into(),
            });
            continue;
        }
        let builder = match BridgeConfigBuilder::from_str(trimmed) {
            Ok(b) => b,
            Err(err) => {
                out.warnings.push(BridgeLineError {
                    index: idx,
                    line: trimmed.chars().take(120).collect(),
                    reason: format!("invalid bridge line: {err}"),
                });
                continue;
            }
        };
        let built = match builder.build() {
            Ok(cfg) => cfg,
            Err(err) => {
                out.warnings.push(BridgeLineError {
                    index: idx,
                    line: trimmed.chars().take(120).collect(),
                    reason: format!("invalid bridge configuration: {err}"),
                });
                continue;
            }
        };
        let canonical = built.to_string();
        if out
            .valid_lines
            .iter()
            .any(|existing| existing == &canonical)
        {
            continue;
        }
        if let Some(tp) = builder.get_transport() {
            let tp_clean = tp.trim();
            if !tp_clean.is_empty()
                && tp_clean != "-"
                && !tp_clean.eq_ignore_ascii_case("bridge")
                && !out
                    .transports
                    .iter()
                    .any(|t| t.eq_ignore_ascii_case(tp_clean))
            {
                out.transports.push(tp_clean.to_string());
            }
        }
        out.valid_lines.push(canonical);
        out.builders.push(builder);
    }
    out
}

pub(crate) fn sanitize_bridge_lines(lines: &[String]) -> Vec<String> {
    parse_tor_bridge_lines(lines).valid_lines
}

pub const DEFAULT_DIRECT_PROBE_TIMEOUT_MS: u64 = 10_000;
pub const DEFAULT_STALL_BOOTSTRAP_PCT: u8 = 25;
pub const DEFAULT_BRIDGE_CACHE_TTL_MS: u64 = 7 * 24 * 60 * 60 * 1000;
pub const BRIDGE_CACHE_VERSION: u32 = 1;
const MAX_CACHED_BRIDGES: usize = 64;

/// Supported Tor pluggable transport families for censored-region bridge discovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TorBridgeTransport {
    #[serde(rename = "obfs4")]
    Obfs4,
    #[serde(rename = "webtunnel")]
    WebTunnel,
    #[serde(rename = "snowflake")]
    Snowflake,
    #[serde(rename = "meek_lite")]
    MeekLite,
    #[serde(rename = "conjure")]
    Conjure,
    #[serde(rename = "direct")]
    Direct,
}

impl TorBridgeTransport {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Obfs4 => "obfs4",
            Self::WebTunnel => "webtunnel",
            Self::Snowflake => "snowflake",
            Self::MeekLite => "meek_lite",
            Self::Conjure => "conjure",
            Self::Direct => "direct",
        }
    }

    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "obfs4" => Some(Self::Obfs4),
            "webtunnel" | "web-tunnel" => Some(Self::WebTunnel),
            "snowflake" => Some(Self::Snowflake),
            "meek_lite" | "meek-lite" | "meek" => Some(Self::MeekLite),
            "conjure" => Some(Self::Conjure),
            "direct" | "vanilla" | "bridge" => Some(Self::Direct),
            _ => None,
        }
    }

    pub const fn pt_binary_name(&self) -> Option<&'static str> {
        match self {
            Self::Obfs4 | Self::MeekLite => Some("obfs4proxy"),
            Self::WebTunnel => Some("webtunnel-client"),
            Self::Snowflake => Some("snowflake-client"),
            Self::Conjure => Some("conjure-client"),
            Self::Direct => None,
        }
    }
}

/// Validates and classifies a single Tor bridge line into its canonical string and
/// `TorBridgeTransport` (`obfs4`, `webtunnel`, `snowflake`, `meek_lite`, `conjure`, or `direct`).
pub fn classify_bridge_transport(raw_line: &str) -> Result<(String, TorBridgeTransport), String> {
    let trimmed = raw_line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return Err("bridge line is empty or a comment".into());
    }
    if trimmed.chars().any(|c| c.is_control() && c != '\t') {
        return Err("bridge line contains disallowed control characters".into());
    }
    let builder = BridgeConfigBuilder::from_str(trimmed)
        .map_err(|e| format!("invalid bridge line syntax: {e}"))?;
    let built = builder
        .build()
        .map_err(|e| format!("invalid bridge configuration: {e}"))?;
    let canonical = built.to_string();

    let transport = match builder.get_transport().map(str::trim) {
        None | Some("") | Some("-") => TorBridgeTransport::Direct,
        Some(tp) if tp.eq_ignore_ascii_case("bridge") => TorBridgeTransport::Direct,
        Some(tp) => TorBridgeTransport::parse_str(tp)
            .ok_or_else(|| format!("unsupported Tor pluggable transport '{tp}'"))?,
    };
    Ok((canonical, transport))
}

/// State machine phases for automated Tor bridge discovery in censored networks.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BridgeDiscoveryState {
    #[default]
    Idle,
    ProbingDirect {
        started_at_ms: u64,
    },
    DirectConnected,
    CensoredFallback {
        reason: String,
        triggered_at_ms: u64,
    },
    FetchingBridges {
        transport: TorBridgeTransport,
        attempt: u32,
    },
    BridgesReady {
        active_transport: TorBridgeTransport,
        bridge_count: usize,
    },
    Failed {
        error: String,
    },
}

/// Validated cached bridge record stored locally for fast subsequent reconnects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedBridgeRecord {
    pub line: String,
    pub transport: TorBridgeTransport,
    pub added_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_success_ms: Option<u64>,
}

/// Versioned serialized envelope for locally cached discovered Tor bridges.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorBridgeCacheEnvelope {
    pub version: u32,
    pub updated_at_ms: u64,
    pub expires_at_ms: u64,
    pub bridges: Vec<CachedBridgeRecord>,
}

/// State machine driving direct-guard probing -> censored fallback -> pluggable transport
/// classification (`obfs4`/`webtunnel`/`snowflake`/`meek_lite`/`conjure`) -> local bridge cache
/// serialization & validation.
#[derive(Debug, Clone)]
pub struct TorBridgeDiscovery {
    state: BridgeDiscoveryState,
    probe_timeout_ms: u64,
    stall_threshold_pct: u8,
    cache_ttl_ms: u64,
    preferred_transports: Vec<TorBridgeTransport>,
    cached_bridges: Vec<CachedBridgeRecord>,
    cache_updated_at_ms: u64,
}

impl Default for TorBridgeDiscovery {
    fn default() -> Self {
        Self::new()
    }
}

impl TorBridgeDiscovery {
    pub fn new() -> Self {
        Self {
            state: BridgeDiscoveryState::Idle,
            probe_timeout_ms: DEFAULT_DIRECT_PROBE_TIMEOUT_MS,
            stall_threshold_pct: DEFAULT_STALL_BOOTSTRAP_PCT,
            cache_ttl_ms: DEFAULT_BRIDGE_CACHE_TTL_MS,
            preferred_transports: vec![
                TorBridgeTransport::WebTunnel,
                TorBridgeTransport::Snowflake,
                TorBridgeTransport::Obfs4,
                TorBridgeTransport::MeekLite,
                TorBridgeTransport::Conjure,
            ],
            cached_bridges: Vec::new(),
            cache_updated_at_ms: 0,
        }
    }

    pub fn with_probe_thresholds(
        mut self,
        probe_timeout_ms: u64,
        stall_threshold_pct: u8,
        cache_ttl_ms: u64,
    ) -> Self {
        self.probe_timeout_ms = probe_timeout_ms.max(100);
        self.stall_threshold_pct = stall_threshold_pct.clamp(1, 99);
        self.cache_ttl_ms = cache_ttl_ms.max(1_000);
        self
    }

    pub fn state(&self) -> &BridgeDiscoveryState {
        &self.state
    }

    pub fn cached_bridges(&self) -> &[CachedBridgeRecord] {
        &self.cached_bridges
    }

    pub fn cached_bridge_lines(&self) -> Vec<String> {
        self.cached_bridges.iter().map(|b| b.line.clone()).collect()
    }

    pub fn cached_bridges_for(&self, transport: TorBridgeTransport) -> Vec<String> {
        self.cached_bridges
            .iter()
            .filter(|b| b.transport == transport)
            .map(|b| b.line.clone())
            .collect()
    }

    /// Enters the initial direct Tor guard probe phase.
    pub fn start_probe(&mut self, now_ms: u64) -> &BridgeDiscoveryState {
        self.state = BridgeDiscoveryState::ProbingDirect {
            started_at_ms: now_ms,
        };
        &self.state
    }

    /// Updates probe state from Arti bootstrap progress; triggers `CensoredFallback` if direct
    /// bootstrap stalls below `stall_threshold_pct` past `probe_timeout_ms`.
    pub fn record_probe_progress(
        &mut self,
        bootstrap_pct: u8,
        now_ms: u64,
    ) -> &BridgeDiscoveryState {
        if bootstrap_pct >= 100 {
            self.state = BridgeDiscoveryState::DirectConnected;
            return &self.state;
        }
        if let BridgeDiscoveryState::ProbingDirect { started_at_ms } = self.state {
            let elapsed = now_ms.saturating_sub(started_at_ms);
            if elapsed >= self.probe_timeout_ms && bootstrap_pct < self.stall_threshold_pct {
                self.state = BridgeDiscoveryState::CensoredFallback {
                    reason: format!(
                        "direct Tor guard probe stalled at {bootstrap_pct}% after {elapsed}ms"
                    ),
                    triggered_at_ms: now_ms,
                };
            }
        }
        &self.state
    }

    /// Immediately transitions from probing into `CensoredFallback` on explicit guard failure
    /// (e.g. TCP RST, TLS block, or unreachable directory guards).
    pub fn record_probe_failure(
        &mut self,
        reason: impl Into<String>,
        now_ms: u64,
    ) -> &BridgeDiscoveryState {
        let msg = reason.into();
        let clean_reason = if msg.trim().is_empty() {
            "direct Tor guards blocked or unreachable".to_string()
        } else {
            msg
        };
        self.state = BridgeDiscoveryState::CensoredFallback {
            reason: clean_reason,
            triggered_at_ms: now_ms,
        };
        &self.state
    }

    /// Advances from `CensoredFallback` (or retries from `FetchingBridges`) to fetch bridges for
    /// `transport_hint` or the next prioritized transport (`webtunnel` -> `snowflake` -> `obfs4`
    /// -> `meek_lite` -> `conjure`).
    pub fn begin_bridge_fetch(
        &mut self,
        transport_hint: Option<TorBridgeTransport>,
    ) -> Result<TorBridgeTransport, String> {
        let (transport, attempt) = match &self.state {
            BridgeDiscoveryState::CensoredFallback { .. }
            | BridgeDiscoveryState::Idle
            | BridgeDiscoveryState::Failed { .. } => {
                let tp = transport_hint
                    .or_else(|| self.preferred_transports.first().copied())
                    .unwrap_or(TorBridgeTransport::WebTunnel);
                (tp, 1)
            }
            BridgeDiscoveryState::FetchingBridges { transport, attempt } => {
                let next_tp = transport_hint.unwrap_or_else(|| {
                    let pos = self
                        .preferred_transports
                        .iter()
                        .position(|t| t == transport)
                        .unwrap_or(0);
                    self.preferred_transports[(pos + 1) % self.preferred_transports.len()]
                });
                (next_tp, attempt.saturating_add(1))
            }
            BridgeDiscoveryState::ProbingDirect { .. } => {
                return Err("cannot fetch bridges while direct probe is still running".into());
            }
            BridgeDiscoveryState::DirectConnected => {
                return Err("direct Tor connection already succeeded".into());
            }
            BridgeDiscoveryState::BridgesReady { .. } => {
                let tp = transport_hint
                    .or_else(|| self.preferred_transports.first().copied())
                    .unwrap_or(TorBridgeTransport::WebTunnel);
                (tp, 1)
            }
        };

        self.state = BridgeDiscoveryState::FetchingBridges { transport, attempt };
        Ok(transport)
    }

    /// Validates, classifies, deduplicates, and caches discovered bridge lines, transitioning to
    /// `BridgesReady` (or `Failed` if no valid bridge lines were supplied).
    pub fn install_discovered_bridges(
        &mut self,
        raw_lines: &[String],
        now_ms: u64,
    ) -> Result<Vec<CachedBridgeRecord>, String> {
        let mut installed = Vec::new();
        let mut seen = Vec::new();
        for raw in raw_lines {
            if let Ok((canonical, transport)) = classify_bridge_transport(raw) {
                if !seen.contains(&canonical) {
                    seen.push(canonical.clone());
                    installed.push(CachedBridgeRecord {
                        line: canonical,
                        transport,
                        added_at_ms: now_ms,
                        last_success_ms: None,
                    });
                    if installed.len() >= MAX_CACHED_BRIDGES {
                        break;
                    }
                }
            }
        }

        if installed.is_empty() {
            self.state = BridgeDiscoveryState::Failed {
                error: "no valid Tor bridge lines discovered".into(),
            };
            return Err("no valid Tor bridge lines discovered".into());
        }

        let active_transport = installed[0].transport;
        let bridge_count = installed.len();
        self.cached_bridges = installed.clone();
        self.cache_updated_at_ms = now_ms;
        self.state = BridgeDiscoveryState::BridgesReady {
            active_transport,
            bridge_count,
        };
        Ok(installed)
    }

    /// Records a successful connection using `line` so cached bridge freshness is preserved.
    pub fn mark_bridge_success(&mut self, line: &str, now_ms: u64) -> bool {
        let Ok((canonical, _)) = classify_bridge_transport(line) else {
            return false;
        };
        if let Some(rec) = self.cached_bridges.iter_mut().find(|b| b.line == canonical) {
            rec.last_success_ms = Some(now_ms);
            self.cache_updated_at_ms = now_ms;
            true
        } else {
            false
        }
    }

    /// Serializes the validated local bridge cache into a versioned JSON envelope.
    pub fn serialize_cache(&self, now_ms: u64) -> Result<String, String> {
        let updated_at_ms = if self.cache_updated_at_ms > 0 {
            self.cache_updated_at_ms
        } else {
            now_ms
        };
        let envelope = TorBridgeCacheEnvelope {
            version: BRIDGE_CACHE_VERSION,
            updated_at_ms,
            expires_at_ms: updated_at_ms.saturating_add(self.cache_ttl_ms),
            bridges: self.cached_bridges.clone(),
        };
        serde_json::to_string_pretty(&envelope)
            .map_err(|e| format!("failed to serialize Tor bridge cache: {e}"))
    }

    /// Parses, validates, and loads a serialized local bridge cache envelope.
    /// Rejects unsupported schema versions, expired caches, malformed bridge lines, and
    /// transport classification mismatches.
    pub fn load_and_validate_cache(
        &mut self,
        json_raw: &str,
        now_ms: u64,
    ) -> Result<usize, String> {
        let envelope: TorBridgeCacheEnvelope = serde_json::from_str(json_raw)
            .map_err(|e| format!("invalid Tor bridge cache JSON: {e}"))?;
        if envelope.version != BRIDGE_CACHE_VERSION {
            return Err(format!(
                "unsupported Tor bridge cache version {}",
                envelope.version
            ));
        }
        if envelope.updated_at_ms > envelope.expires_at_ms {
            return Err("invalid Tor bridge cache timestamps".into());
        }
        if envelope.expires_at_ms <= now_ms {
            return Err("Tor bridge cache has expired".into());
        }

        let mut validated = Vec::new();
        let mut seen = Vec::new();
        for rec in envelope.bridges {
            let (canonical, classified) = classify_bridge_transport(&rec.line)?;
            if classified != rec.transport {
                return Err(format!(
                    "bridge transport mismatch for '{}': declared {:?}, classified {:?}",
                    canonical, rec.transport, classified
                ));
            }
            if !seen.contains(&canonical) {
                seen.push(canonical.clone());
                validated.push(CachedBridgeRecord {
                    line: canonical,
                    transport: classified,
                    added_at_ms: rec.added_at_ms,
                    last_success_ms: rec.last_success_ms,
                });
                if validated.len() >= MAX_CACHED_BRIDGES {
                    break;
                }
            }
        }

        if validated.is_empty() {
            return Err("Tor bridge cache contains no valid bridges".into());
        }

        let active_transport = validated[0].transport;
        let count = validated.len();
        self.cached_bridges = validated;
        self.cache_updated_at_ms = envelope.updated_at_ms;
        self.state = BridgeDiscoveryState::BridgesReady {
            active_transport,
            bridge_count: count,
        };
        Ok(count)
    }

    pub fn save_cache_to_path(&self, path: &Path, now_ms: u64) -> Result<(), String> {
        let payload = self.serialize_cache(now_ms)?;
        aether_core::storage::write_bytes_atomic(path, payload.as_bytes())
            .map_err(|e| format!("failed to persist Tor bridge cache: {e}"))
    }

    pub fn load_cache_from_path(&mut self, path: &Path, now_ms: u64) -> Result<usize, String> {
        use std::io::Read;
        let file = std::fs::File::open(path)
            .map_err(|e| format!("failed to read Tor bridge cache: {e}"))?;
        let mut bytes = Vec::new();
        file.take(MAX_BRIDGE_CACHE_FILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("failed to read Tor bridge cache: {e}"))?;
        if (bytes.len() as u64) > MAX_BRIDGE_CACHE_FILE_BYTES {
            return Err(format!(
                "Tor bridge cache exceeds {MAX_BRIDGE_CACHE_FILE_BYTES} byte limit"
            ));
        }
        let raw = String::from_utf8(bytes)
            .map_err(|_| "Tor bridge cache is not valid UTF-8".to_string())?;
        self.load_and_validate_cache(&raw, now_ms)
    }
}
