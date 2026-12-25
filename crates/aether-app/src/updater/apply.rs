//! Native Windows self-update path validation, zero-gap read-only staging locks,
//! post-elevation fail-closed verification, atomic replacement, and relaunch.

#[cfg(target_os = "windows")]
use super::authenticode::verify_authenticode_handle_matching_signer;
#[cfg(any(target_os = "windows", test))]
use super::authenticode::verify_authenticode_signature;
#[cfg(any(target_os = "windows", test))]
use super::{
    active_release_signing_public_key, has_configured_release_signing_key,
    is_release_signing_required, read_bounded_file, verify_signed_sums_sidecar,
    MAX_SHA_FILE_BYTES, MAX_SIG_FILE_BYTES,
};
#[cfg(target_os = "windows")]
use super::{format_win32_cmdline_arg, is_current_exe_authenticode_signed};
use super::{
    build_apply_update_cli_args, compute_binary_sha256_hex, parse_semver, sanitize_update_version,
    sums_sidecar_paths, updates_dir, verify_open_staged_binary, verify_staged_binary,
    ApplyUpdateArgs,
};
#[cfg(any(target_os = "windows", test))]
use super::should_require_authenticode;
use aether_core::storage::StorageManager;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Validates that `staged_exe` exists as a file and canonicalizes inside `updates_root`.
pub fn validate_staged_path_in_dir(
    staged_exe: &Path,
    updates_root: &Path,
) -> Result<PathBuf, String> {
    let canon_updates = updates_root
        .canonicalize()
        .map_err(|_| "Updates staging directory does not exist".to_string())?;
    let canon_staged = staged_exe
        .canonicalize()
        .map_err(|_| "Staged update executable no longer exists on disk".to_string())?;
    if !canon_staged.is_file() {
        return Err("Staged update binary path is not a file".into());
    }
    let in_dir = {
        #[cfg(target_os = "windows")]
        {
            let mut root_s = canon_updates.to_string_lossy().to_ascii_lowercase();
            if !root_s.ends_with(std::path::MAIN_SEPARATOR) {
                root_s.push(std::path::MAIN_SEPARATOR);
            }
            let staged_s = canon_staged.to_string_lossy().to_ascii_lowercase();
            staged_s.starts_with(&root_s)
        }
        #[cfg(not(target_os = "windows"))]
        {
            canon_staged.starts_with(&canon_updates) && canon_staged != canon_updates
        }
    };
    if !in_dir {
        return Err("Staged update binary path is outside the updates staging directory".into());
    }
    Ok(canon_staged)
}

#[cfg(target_os = "windows")]
fn program_files_known_folder_path() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        SHGetKnownFolderPath, FOLDERID_ProgramFiles, KF_FLAG_DEFAULT,
    };

    // SAFETY: `SHGetKnownFolderPath` returns a COM-allocated UTF-16 `PWSTR` freed with `CoTaskMemFree`.
    unsafe {
        let pwstr = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).ok()?;
        let path = if pwstr.is_null() {
            None
        } else {
            pwstr
                .to_string()
                .ok()
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
        };
        CoTaskMemFree(Some(pwstr.0 as *const core::ffi::c_void));
        path
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn known_aether_install_paths(elevated: bool) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let pf_opt = if elevated {
        // When elevated, strictly query Windows Known Folders API; never trust env vars or %LOCALAPPDATA%.
        program_files_known_folder_path()
    } else {
        program_files_known_folder_path().or_else(|| {
            std::env::var_os("ProgramFiles")
                .or_else(|| std::env::var_os("PROGRAMFILES"))
                .map(PathBuf::from)
        })
    };
    if let Some(pf) = pf_opt {
        paths.push(pf.join("Aether Browser").join("aether-browser.exe"));
    }
    if !elevated {
        paths.push(crate::installer::installed_exe_path());
    }
    paths
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn known_aether_install_paths(elevated: bool) -> Vec<PathBuf> {
    if elevated {
        Vec::new()
    } else {
        vec![crate::installer::installed_exe_path()]
    }
}

pub(crate) fn is_allowed_apply_target_exe(
    canon_target: &Path,
    elevated: bool,
    known_paths: &[PathBuf],
    current_exe: Option<&Path>,
) -> bool {
    let is_exe = canon_target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("exe"))
        .unwrap_or(false);
    if !canon_target.is_file() || !is_exe {
        return false;
    }
    let eq_ci = |a: &Path, b: &Path| {
        #[cfg(target_os = "windows")]
        {
            a.to_string_lossy()
                .eq_ignore_ascii_case(&b.to_string_lossy())
        }
        #[cfg(not(target_os = "windows"))]
        {
            a == b
        }
    };
    if known_paths.iter().any(|p| {
        p.canonicalize()
            .ok()
            .is_some_and(|cp| eq_ci(canon_target, &cp))
    }) {
        return true;
    }
    if !elevated {
        if let Some(cur) = current_exe {
            if let Ok(canon_cur) = cur.canonicalize() {
                if eq_ci(canon_target, &canon_cur) {
                    return true;
                }
            }
        }
    }
    false
}

/// Validates native apply-update paths and returns `(canon_staged, canon_target)`:
/// `staged_exe` must canonicalize inside `updates_root` and `target_exe` must canonicalize
/// to a known Aether install path (excluding per-user `%LOCALAPPDATA%` when elevated).
pub fn validate_native_apply_update_paths(
    staged_exe: &Path,
    target_exe: &Path,
    updates_root: &Path,
    elevated: bool,
) -> Result<(PathBuf, PathBuf), String> {
    let canon_staged = validate_staged_path_in_dir(staged_exe, updates_root)?;
    let canon_target = target_exe
        .canonicalize()
        .map_err(|_| "Target executable does not exist on disk".to_string())?;
    if !canon_target.is_file() {
        return Err("Target executable path is not a file".into());
    }
    let is_exe = canon_target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("exe"))
        .unwrap_or(false);
    if !is_exe {
        return Err("Target executable path must have a .exe extension".into());
    }
    let known = known_aether_install_paths(elevated);
    let cur = std::env::current_exe().ok();
    if !is_allowed_apply_target_exe(&canon_target, elevated, &known, cur.as_deref()) {
        return Err("Target executable is not an authorized Aether Browser install path".into());
    }
    Ok((canon_staged, canon_target))
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn ensure_elevated_verification_satisfied(
    elevated: bool,
    ed25519_verified: bool,
    authenticode_verified: bool,
) -> Result<(), String> {
    if elevated && !ed25519_verified && !authenticode_verified {
        return Err(
            "Elevated update refused: cryptographic signature verification (Ed25519 or Authenticode) is required"
                .into(),
        );
    }
    Ok(())
}

const VERSION_FLOOR_FILENAME: &str = ".version_floor";

/// Extracts the release semver from canonical portable filenames such as
/// `aether-browser-v4.6.2-windows-x64.exe`.
pub(crate) fn extract_version_from_release_filename(name: &str) -> Option<(u64, u64, u64)> {
    let lower = name.trim().to_ascii_lowercase();
    let mid = lower
        .strip_prefix("aether-browser-")?
        .strip_suffix("-windows-x64.exe")?;
    parse_semver(mid)
}

/// Reads an optional persisted monotonic version floor written after successful updates.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn read_persisted_version_floor(updates_root: &Path) -> Option<String> {
    let raw = fs::read_to_string(updates_root.join(VERSION_FLOOR_FILENAME)).ok()?;
    let trimmed = raw.trim();
    parse_semver(trimmed)?;
    Some(trimmed.to_string())
}

#[cfg(target_os = "windows")]
fn persist_version_floor(updates_root: &Path, version: &str) {
    if parse_semver(version).is_none() {
        return;
    }
    let path = updates_root.join(VERSION_FLOOR_FILENAME);
    if let Err(err) = aether_core::storage::write_bytes_atomic(&path, version.as_bytes()) {
        eprintln!("[aether-updater] warning: failed updating version floor: {err}");
    }
}

/// Enforces a strict monotonic version floor (`candidate > max(current, floor)`) and verifies
/// that canonical release filenames agree with `candidate_version` to block rollback/replay attacks.
pub(crate) fn enforce_monotonic_version_floor(
    current_version: &str,
    candidate_version: Option<&str>,
    floor_version: Option<&str>,
    staged_filename: Option<&str>,
) -> Result<(u64, u64, u64), String> {
    let cur = parse_semver(current_version)
        .ok_or_else(|| format!("Invalid running app version '{current_version}'"))?;
    let effective_floor = match floor_version.and_then(parse_semver) {
        Some(f) if f > cur => f,
        _ => cur,
    };
    let cand_raw = candidate_version
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "Update refused: missing version metadata required for rollback protection".to_string()
        })?;
    let cand = parse_semver(cand_raw)
        .ok_or_else(|| format!("Update refused: invalid candidate version '{cand_raw}'"))?;
    if cand <= effective_floor {
        return Err(format!(
            "Update refused (rollback/replay blocked): candidate version {}.{}.{} is not newer than floor {}.{}.{}",
            cand.0, cand.1, cand.2, effective_floor.0, effective_floor.1, effective_floor.2
        ));
    }
    if let Some(fname) = staged_filename {
        if let Some(fname_ver) = extract_version_from_release_filename(fname) {
            if fname_ver != cand {
                return Err(format!(
                    "Update refused: staged filename version {}.{}.{} does not match declared version {}.{}.{}",
                    fname_ver.0, fname_ver.1, fname_ver.2, cand.0, cand.1, cand.2
                ));
            }
        }
    }
    Ok(cand)
}

/// Verifies the detached Ed25519 `SHA256SUMS.txt.sig` sidecar for both elevated AND
/// non-elevated updates whenever a release public key is configured or signing is mandatory.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn verify_staged_sidecar_policy(
    staged_path: &Path,
    expected_sha256: &str,
    public_key: &[u8; 32],
    signing_required: bool,
) -> Result<bool, String> {
    let key_configured = has_configured_release_signing_key(public_key);
    if !key_configured && !signing_required {
        return Ok(false);
    }
    let (sums_path, sig_path) = sums_sidecar_paths(staged_path);
    let sums_bytes = read_bounded_file(&sums_path, MAX_SHA_FILE_BYTES)
        .map_err(|e| format!("Missing or oversized signed SHA256SUMS.txt sidecar: {e}"))?;
    let sig_bytes = read_bounded_file(&sig_path, MAX_SIG_FILE_BYTES)
        .map_err(|e| format!("Missing or oversized signed SHA256SUMS.txt.sig sidecar: {e}"))?;
    let staged_name = staged_path.file_name().and_then(|n| n.to_str());
    verify_signed_sums_sidecar(
        &sums_bytes,
        &sig_bytes,
        expected_sha256,
        staged_name,
        public_key,
        signing_required,
    )?;
    Ok(key_configured)
}

#[cfg(target_os = "windows")]
pub fn resolve_system_explorer_exe() -> PathBuf {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetWindowsDirectoryW(lp_buffer: *mut u16, u_size: u32) -> u32;
    }

    let mut buf = [0u16; 1024];
    // SAFETY: `buf` is a writable UTF-16 buffer of `buf.len()` code units passed to `GetWindowsDirectoryW`.
    let len = unsafe { GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) };
    if len > 0 && (len as usize) < buf.len() {
        let win_dir = String::from_utf16_lossy(&buf[..len as usize]);
        let path = PathBuf::from(win_dir);
        if path.is_absolute() {
            return path.join("explorer.exe");
        }
    }
    let fallback = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    fallback.join("explorer.exe")
}

/// Replaces `args.target_exe` with `args.staged_exe` after post-elevation SHA-256 verification.
#[cfg(test)]
pub fn apply_staged_update_to_target(args: &ApplyUpdateArgs) -> Result<(), String> {
    let sha_trimmed = args.sha256.trim();
    if sha_trimmed.len() != 64 || !sha_trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Post-elevation update requires a valid 64-char SHA-256 checksum".into());
    }

    let mut open_opts = OpenOptions::new();
    open_opts.read(true);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ (1): allow concurrent reads while blocking writers/rename-replace.
        open_opts.share_mode(1);
    }
    let mut staged_file = open_opts
        .open(&args.staged_exe)
        .map_err(|e| format!("Failed opening staged update executable: {e}"))?;

    let verified = verify_open_staged_binary(&mut staged_file, Some(sha_trimmed))?;
    if !verified {
        return Err("Post-elevation SHA-256 verification returned false".into());
    }
    staged_file
        .seek(SeekFrom::Start(0))
        .map_err(|e| format!("Failed rewinding verified staged executable: {e}"))?;

    let old_path = PathBuf::from(format!("{}.old", args.target_exe.to_string_lossy()));
    let _ = fs::remove_file(&old_path);

    let mut moved_old = false;
    for _ in 0..15 {
        if fs::rename(&args.target_exe, &old_path).is_ok() {
            moved_old = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    if !moved_old {
        return Err("Timed out waiting to move previous executable aside".into());
    }

    let write_res: io::Result<()> = (|| {
        let mut target_file = File::create(&args.target_exe)?;
        io::copy(&mut staged_file, &mut target_file)?;
        target_file.sync_all()?;
        Ok(())
    })();
    if let Err(copy_err) = write_res {
        let _ = fs::remove_file(&args.target_exe);
        if let Err(rollback_err) = fs::rename(&old_path, &args.target_exe) {
            return Err(format!(
                "Failed writing staged update into target: {copy_err}. Rollback failed ({rollback_err}); your previous executable is preserved at '{}' — rename it back to '{}' to recover.",
                old_path.display(),
                args.target_exe.display()
            ));
        }
        return Err(format!(
            "Failed writing staged update into target: {copy_err}"
        ));
    }

    drop(staged_file);
    if let Err(err) = fs::remove_file(&args.staged_exe) {
        eprintln!(
            "[aether-updater] warning: failed to remove staged update '{}': {err}",
            args.staged_exe.display()
        );
    }
    if fs::remove_file(&old_path).is_err() && args.elevated {
        #[cfg(target_os = "windows")]
        schedule_delete_on_reboot(&old_path);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn schedule_delete_on_reboot(path: &Path) {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};
    let path_h = HSTRING::from(path.as_os_str());
    // SAFETY: `path_h` is a valid null-terminated UTF-16 path and `PCWSTR::null()` schedules deletion on reboot.
    unsafe {
        let _ = MoveFileExW(&path_h, PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
    }
}

#[cfg(target_os = "windows")]
fn harden_updater_dll_search_order() {
    use windows::Win32::System::LibraryLoader::{
        SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    // SAFETY: Restricts process-wide implicit DLL search paths to System32 via Win32 `SetDefaultDllDirectories`.
    unsafe {
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
}

#[cfg(target_os = "windows")]
fn wait_for_parent_exit(pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };
    if pid == 0 || pid == std::process::id() {
        return;
    }
    // SAFETY: Opens a synchronize-only handle to `pid`, waits up to 45s for exit, and closes it before returning.
    unsafe {
        if let Ok(proc_h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            let _ = WaitForSingleObject(proc_h, 45_000);
            let _ = CloseHandle(proc_h);
        }
    }
}

#[cfg(target_os = "windows")]
fn update_uninstall_display_version(elevated: bool, version: &str) {
    use crate::limiter::to_wide_str;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_SZ,
    };

    let subkeys: &[(&str, HKEY)] = if elevated {
        &[(
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{8E9F4A17-B3A5-4F3C-9F3E-6B1D0A5E2110}_is1",
            HKEY_LOCAL_MACHINE,
        )]
    } else {
        &[
            (
                r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{8E9F4A17-B3A5-4F3C-9F3E-6B1D0A5E2110}_is1",
                HKEY_CURRENT_USER,
            ),
            (
                r"Software\Microsoft\Windows\CurrentVersion\Uninstall\AetherBrowser",
                HKEY_CURRENT_USER,
            ),
        ]
    };

    let val_name = to_wide_str("DisplayName");
    let ver_name = to_wide_str("DisplayVersion");
    let ver_wide = to_wide_str(version);
    // SAFETY: `ver_wide` is an initialized `Vec<u16>`; reinterpreting as `ver_wide.len() * 2` bytes is valid.
    let ver_bytes =
        unsafe { std::slice::from_raw_parts(ver_wide.as_ptr().cast::<u8>(), ver_wide.len() * 2) };

    for &(subkey, root) in subkeys {
        let sub_w = to_wide_str(subkey);
        let mut hkey = HKEY::default();
        // SAFETY: `sub_w` is null-terminated UTF-16 and `hkey` receives an opened registry key handle.
        if unsafe {
            RegOpenKeyExW(
                root,
                PCWSTR(sub_w.as_ptr()),
                Some(0),
                KEY_READ | KEY_WRITE,
                &mut hkey,
            )
        }
        .is_ok()
        {
            // SAFETY: `hkey` is an open registry handle and `val_name` is null-terminated UTF-16.
            if unsafe { RegQueryValueExW(hkey, PCWSTR(val_name.as_ptr()), None, None, None, None) }
                .is_ok()
            {
                // SAFETY: `hkey` is open for `KEY_WRITE`, `ver_name` is null-terminated UTF-16, and `ver_bytes` is UTF-16Z.
                let _ = unsafe {
                    RegSetValueExW(
                        hkey,
                        PCWSTR(ver_name.as_ptr()),
                        Some(0),
                        REG_SZ,
                        Some(ver_bytes),
                    )
                };
            }
            // SAFETY: Closes the registry handle opened by `RegOpenKeyExW` above.
            let _ = unsafe { RegCloseKey(hkey) };
        }
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn resolve_apply_update_data_dir(elevated: bool, arg_data_dir: Option<&Path>) -> PathBuf {
    // Ignore untrusted --data-dir when running elevated so an unprivileged caller cannot
    // redirect updates_root to an attacker-controlled directory.
    if elevated {
        StorageManager::default_data_dir()
    } else {
        arg_data_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(StorageManager::default_data_dir)
    }
}

#[cfg(target_os = "windows")]
struct ProtectedStagingGuard {
    path: PathBuf,
}

#[cfg(target_os = "windows")]
impl Drop for ProtectedStagingGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(target_os = "windows")]
fn replace_target_from_open_verified_file(
    target_exe: &Path,
    verified_file: &mut File,
    staged_exe: &Path,
    elevated: bool,
) -> Result<(), String> {
    verified_file
        .seek(SeekFrom::Start(0))
        .map_err(|e| format!("Failed rewinding verified staging file: {e}"))?;

    let old_path = PathBuf::from(format!("{}.old", target_exe.to_string_lossy()));
    let _ = fs::remove_file(&old_path);

    let mut moved_old = false;
    for _ in 0..15 {
        if fs::rename(target_exe, &old_path).is_ok() {
            moved_old = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    if !moved_old {
        return Err("Timed out waiting to move previous executable aside".into());
    }

    let write_res: io::Result<()> = (|| {
        let mut target_file = File::create(target_exe)?;
        io::copy(verified_file, &mut target_file)?;
        target_file.sync_all()?;
        Ok(())
    })();
    if let Err(copy_err) = write_res {
        let _ = fs::remove_file(target_exe);
        if let Err(rollback_err) = fs::rename(&old_path, target_exe) {
            return Err(format!(
                "Failed writing staged update into target: {copy_err}. Rollback failed ({rollback_err}); your previous executable is preserved at '{}' — rename it back to '{}' to recover.",
                old_path.display(),
                target_exe.display()
            ));
        }
        return Err(format!(
            "Failed writing staged update into target: {copy_err}"
        ));
    }

    if let Err(err) = fs::remove_file(staged_exe) {
        eprintln!(
            "[aether-updater] warning: failed to remove staged update '{}': {err}",
            staged_exe.display()
        );
    }
    let (sums_path, sig_path) = sums_sidecar_paths(staged_exe);
    let _ = fs::remove_file(&sums_path);
    let _ = fs::remove_file(&sig_path);
    if fs::remove_file(&old_path).is_err() && elevated {
        schedule_delete_on_reboot(&old_path);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn run_native_apply_update(args: &ApplyUpdateArgs) -> Result<(), String> {
    use std::os::windows::fs::OpenOptionsExt;

    harden_updater_dll_search_order();

    let runtime_data_dir = resolve_apply_update_data_dir(args.elevated, args.data_dir.as_deref());
    let upd_dir = updates_dir(&runtime_data_dir);
    let (canon_staged, canon_target) = validate_native_apply_update_paths(
        &args.staged_exe,
        &args.target_exe,
        &upd_dir,
        args.elevated,
    )?;
    let sha_trimmed = args.sha256.trim();
    if sha_trimmed.len() != 64 || !sha_trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Post-elevation update requires a valid 64-char SHA-256 checksum".into());
    }
    let persisted_floor = if args.elevated {
        None
    } else {
        read_persisted_version_floor(&upd_dir)
    };
    let staged_name_opt = canon_staged.file_name().and_then(|n| n.to_str());
    let verified_ver = enforce_monotonic_version_floor(
        aether_core::models::APP_VERSION,
        args.new_version.as_deref(),
        persisted_floor.as_deref(),
        staged_name_opt,
    )?;

    // Close the 45-second TOCTOU window: copy `canon_staged` into a freshly created staging file
    // inside the canonical target directory, then perform a zero-gap downgrade to a read-only
    // FILE_SHARE_READ (1) handle held across verify -> wait_for_parent_exit -> target replacement.
    let target_dir = canon_target
        .parent()
        .ok_or_else(|| "Target executable has no parent directory".to_string())?;
    let protected_path = target_dir.join(format!(
        ".aether-update-{}-{}.tmp",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));
    let mut protected_file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .share_mode(1)
        .open(&protected_path)
        .map_err(|e| format!("Failed creating protected staging file: {e}"))?;
    let _protected_guard = ProtectedStagingGuard {
        path: protected_path.clone(),
    };

    {
        let mut src = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&canon_staged)
            .map_err(|e| format!("Failed opening staged update executable: {e}"))?;
        io::copy(&mut src, &mut protected_file)
            .map_err(|e| format!("Failed copying update into protected staging file: {e}"))?;
        protected_file
            .sync_all()
            .map_err(|e| format!("Failed flushing protected staging file: {e}"))?;
    }

    // Zero-gap handle swap: bridge_ro holds read without FILE_SHARE_DELETE while protected_file
    // drops write access, then locked_ro takes exclusive read-only FILE_SHARE_READ (1).
    let bridge_ro = OpenOptions::new()
        .read(true)
        .share_mode(1 | 2)
        .open(&protected_path)
        .map_err(|e| format!("Failed opening bridge read-only staging handle: {e}"))?;
    drop(protected_file);
    let mut locked_ro = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&protected_path)
        .map_err(|e| format!("Failed acquiring read-only staging lock: {e}"))?;
    drop(bridge_ro);

    locked_ro
        .seek(SeekFrom::Start(0))
        .map_err(|e| format!("Failed rewinding locked staging file: {e}"))?;
    let verified = verify_open_staged_binary(&mut locked_ro, Some(sha_trimmed))?;
    if !verified {
        return Err("Protected staging SHA-256 verification returned false".into());
    }

    // Verify Ed25519 sidecar on BOTH elevated and non-elevated updates whenever configured or required.
    let pubkey = active_release_signing_public_key();
    let signing_required = is_release_signing_required();
    let ed25519_verified =
        verify_staged_sidecar_policy(&canon_staged, sha_trimmed, &pubkey, signing_required)?;

    if args.elevated {
        // NEVER instantiate StorageManager or read user-writable settings.json when elevated!
        let strict_sig = true;
        let mut authenticode_verified = false;
        let has_pinned_thumbprint = option_env!("AETHER_RELEASE_CERT_THUMBPRINT")
            .is_some_and(|v| !v.trim().is_empty());
        if has_pinned_thumbprint
            || should_require_authenticode(strict_sig, is_current_exe_authenticode_signed())
        {
            verify_authenticode_handle_matching_signer(
                &mut locked_ro,
                &protected_path,
                &canon_target,
            )?;
            authenticode_verified = true;
        }
        ensure_elevated_verification_satisfied(
            args.elevated,
            ed25519_verified,
            authenticode_verified,
        )?;
    }

    wait_for_parent_exit(args.pid);
    replace_target_from_open_verified_file(
        &canon_target,
        &mut locked_ro,
        &canon_staged,
        args.elevated,
    )?;
    drop(locked_ro);

    if !args.elevated {
        persist_version_floor(
            &upd_dir,
            &format!("{}.{}.{}", verified_ver.0, verified_ver.1, verified_ver.2),
        );
    }

    if let Some(ver) = sanitize_update_version(args.new_version.as_deref()) {
        update_uninstall_display_version(args.elevated, &ver);
    }
    if args.elevated {
        let _ = std::process::Command::new(resolve_system_explorer_exe())
            .arg(&canon_target)
            .spawn();
    } else {
        let _ = std::process::Command::new(&canon_target).spawn();
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn run_native_apply_update(_args: &ApplyUpdateArgs) -> Result<(), String> {
    Err("Native self-update is only supported on Windows".into())
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn validate_staged_update_for_spawn_with(
    canon_staged: &Path,
    expected_sha256: Option<&str>,
    strict_signature: bool,
    current_exe_signed: bool,
) -> Result<String, String> {
    if strict_signature {
        if expected_sha256
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_none()
        {
            return Err("Strict update verification requires a verified SHA-256 checksum".into());
        }
        if should_require_authenticode(strict_signature, current_exe_signed) {
            verify_authenticode_signature(canon_staged)?;
        }
    }
    let verified = verify_staged_binary(canon_staged, expected_sha256)?;
    if strict_signature && !verified {
        return Err("Pre-elevation SHA-256 verification failed".into());
    }
    match expected_sha256.map(str::trim).filter(|s| !s.is_empty()) {
        Some(exp) => Ok(exp.to_ascii_lowercase()),
        None if strict_signature => {
            Err("Strict update verification requires a verified SHA-256 checksum".into())
        }
        None => compute_binary_sha256_hex(canon_staged),
    }
}

#[cfg(target_os = "windows")]
pub fn spawn_windows_self_updater(
    staged_exe: &Path,
    expected_sha256: Option<&str>,
    strict_signature: bool,
    new_version: Option<&str>,
    data_dir: &Path,
) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let upd_dir = updates_dir(data_dir);
    let canon_staged = validate_staged_path_in_dir(staged_exe, &upd_dir)?;

    let sha256 = validate_staged_update_for_spawn_with(
        &canon_staged,
        expected_sha256,
        strict_signature,
        is_current_exe_authenticode_signed(),
    )?;
    let persisted_floor = read_persisted_version_floor(&upd_dir);
    let staged_name_opt = canon_staged.file_name().and_then(|n| n.to_str());
    enforce_monotonic_version_floor(
        aether_core::models::APP_VERSION,
        new_version,
        persisted_floor.as_deref(),
        staged_name_opt,
    )?;
    let pubkey = active_release_signing_public_key();
    let signing_required = is_release_signing_required();
    verify_staged_sidecar_policy(&canon_staged, &sha256, &pubkey, signing_required)?;

    let current_exe = std::env::current_exe()
        .map_err(|e| format!("Failed resolving current executable path: {e}"))?;
    let exe_dir = current_exe
        .parent()
        .ok_or_else(|| "Current executable has no parent directory".to_string())?;

    // Probe write permission before exiting: Program Files installs need UAC elevation
    let probe_path = exe_dir.join(format!(".aether-write-probe-{}", std::process::id()));
    let needs_elevation = match File::create(&probe_path) {
        Ok(f) => {
            drop(f);
            let _ = fs::remove_file(&probe_path);
            false
        }
        Err(_) => true,
    };

    // Invoke the installed protected executable directly (never stage/run an elevated helper
    // from user-writable updates/ where DLL hijacking could occur).
    let apply_args = ApplyUpdateArgs {
        pid: std::process::id(),
        target_exe: current_exe.clone(),
        staged_exe: canon_staged,
        sha256,
        new_version: new_version.map(String::from),
        elevated: needs_elevation,
        data_dir: if needs_elevation {
            None
        } else {
            Some(data_dir.to_path_buf())
        },
    };
    let cli_args = build_apply_update_cli_args(&apply_args);

    if !needs_elevation {
        std::process::Command::new(&current_exe)
            .args(&cli_args)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Failed launching native self-updater process: {e}"))?;
    } else {
        let verb = HSTRING::from("runas");
        let file = HSTRING::from(current_exe.as_os_str());
        let joined_params = cli_args
            .iter()
            .map(|a| format_win32_cmdline_arg(a))
            .collect::<Vec<_>>()
            .join(" ");
        let params = HSTRING::from(joined_params);
        // SAFETY: `verb`, `file`, and `params` are valid null-terminated UTF-16 `HSTRING`s for `ShellExecuteW`.
        let res = unsafe { ShellExecuteW(None, &verb, &file, &params, PCWSTR::null(), SW_HIDE) };
        let code = res.0 as isize;
        if code <= 32 {
            if code == 5 {
                return Err(
                    "Administrator permission (UAC) was cancelled. Approve the prompt to update Aether Browser in Program Files."
                        .into(),
                );
            }
            return Err(format!(
                "Failed launching elevated updater (ShellExecuteW code {code})"
            ));
        }
    }

    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn spawn_windows_self_updater(
    _staged_exe: &Path,
    _expected_sha256: Option<&str>,
    _strict_signature: bool,
    _new_version: Option<&str>,
    _data_dir: &Path,
) -> Result<(), String> {
    Err("Self-update relaunch is only supported on Windows".into())
}
