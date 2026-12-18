//! Native Windows per-user installer, Start Menu / Desktop shortcut generator,
//! Windows Registry registration (Uninstall, App Paths, Default Web Browser),
//! and CLI startup argument dispatcher for Aether Browser.

use aether_core::models::APP_VERSION;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const APP_DISPLAY_NAME: &str = "Aether Browser";
const APP_PUBLISHER: &str = "Aether Browser Team";
const APP_DESCRIPTION: &str = "Ultra-low CPU/GPU, privacy-first native Rust desktop web browser";
const EXE_NAME: &str = "aether-browser.exe";
const ICON_NAME: &str = "aether-icon.ico";

const UNINSTALL_REG_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\AetherBrowser";
const INNO_UNINSTALL_REG_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{8E9F4A17-B3A5-4F3C-9F3E-6B1D0A5E2110}_is1";
const APP_PATHS_REG_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\App Paths\aether-browser.exe";
const REGISTERED_APPS_REG_SUBKEY: &str = r"Software\RegisteredApplications";
const START_MENU_INTERNET_SUBKEY: &str = r"Software\Clients\StartMenuInternet\AetherBrowser";
const CAPABILITIES_REG_SUBKEY: &str =
    r"Software\Clients\StartMenuInternet\AetherBrowser\Capabilities";
const PROG_ID_SUBKEY: &str = r"Software\Classes\AetherHTML";
const PROG_ID_NAME: &str = "AetherHTML";
const PROG_ID_PDF_SUBKEY: &str = r"Software\Classes\AetherPDF";
const PROG_ID_PDF_NAME: &str = "AetherPDF";
const PROG_ID_WEBP_SUBKEY: &str = r"Software\Classes\AetherWEBP";
const PROG_ID_WEBP_NAME: &str = "AetherWEBP";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstallStatus {
    pub installed: bool,
    pub install_path: String,
    pub is_running_installed: bool,
    pub has_start_menu_shortcut: bool,
    pub has_desktop_shortcut: bool,
    pub is_registered_browser: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupLaunchOptions {
    pub startup_urls: Vec<String>,
    pub new_window: bool,
    pub data_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliAction {
    RunNormal {
        startup_urls: Vec<String>,
        new_window: bool,
        data_dir: Option<PathBuf>,
    },
    Install {
        silent: bool,
        desktop_shortcut: bool,
    },
    Uninstall {
        silent: bool,
    },
    RegisterBrowser,
    ApplyUpdate(crate::updater::ApplyUpdateArgs),
    CleanupInstallDir {
        pid: u32,
        dir: PathBuf,
    },
}

fn take_flag_value(raw_vec: &[String], i: &mut usize) -> Option<String> {
    let val = raw_vec.get(*i + 1)?.trim();
    if val.is_empty() || val.starts_with("--") {
        return None;
    }
    *i += 1;
    Some(val.to_string())
}

pub fn parse_cli_args<I, S>(args: I) -> CliAction
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let raw_vec: Vec<String> = args
        .into_iter()
        .skip(1)
        .map(|s| s.as_ref().trim().to_string())
        .collect();
    let mut install = false;
    let mut uninstall = false;
    let mut silent = false;
    let mut desktop_shortcut = true;
    let mut register_browser = false;
    let mut new_window = false;
    let mut apply_update = false;
    let mut cleanup_install_dir = false;
    let mut data_dir: Option<PathBuf> = None;
    let mut pid: u32 = 0;
    let mut target_exe: Option<PathBuf> = None;
    let mut staged_exe: Option<PathBuf> = None;
    let mut sha256: Option<String> = None;
    let mut new_version: Option<String> = None;
    let mut elevated = false;
    let mut cleanup_dir: Option<PathBuf> = None;
    let mut startup_urls = Vec::new();

    let mut i = 0usize;
    while i < raw_vec.len() {
        let arg = raw_vec[i].as_str();
        if arg.is_empty() {
            i += 1;
            continue;
        }
        let lower = arg.to_ascii_lowercase();
        match lower.as_str() {
            "--install" => install = true,
            "--install-silent" => {
                install = true;
                silent = true;
            }
            "--no-desktop-shortcut" => desktop_shortcut = false,
            "--uninstall" => uninstall = true,
            "--uninstall-silent" => {
                uninstall = true;
                silent = true;
            }
            "--register-browser" => register_browser = true,
            "--new-window" => new_window = true,
            "--silent" => silent = true,
            "--apply-update" => apply_update = true,
            "--cleanup-install-dir" => cleanup_install_dir = true,
            "--elevated" => elevated = true,
            "--pid" => {
                if let Some(val) = take_flag_value(&raw_vec, &mut i) {
                    pid = val.parse::<u32>().unwrap_or(0);
                }
            }
            "--target" => {
                if let Some(val) = take_flag_value(&raw_vec, &mut i) {
                    target_exe = Some(PathBuf::from(val));
                }
            }
            "--staged" => {
                if let Some(val) = take_flag_value(&raw_vec, &mut i) {
                    staged_exe = Some(PathBuf::from(val));
                }
            }
            "--sha256" => {
                if let Some(val) = take_flag_value(&raw_vec, &mut i) {
                    sha256 = Some(val);
                }
            }
            "--version" => {
                if let Some(val) = take_flag_value(&raw_vec, &mut i) {
                    new_version = Some(val);
                }
            }
            "--dir" => {
                if let Some(val) = take_flag_value(&raw_vec, &mut i) {
                    cleanup_dir = Some(PathBuf::from(val));
                }
            }
            "--data-dir" => {
                if let Some(val) = take_flag_value(&raw_vec, &mut i) {
                    data_dir = Some(PathBuf::from(val));
                }
            }
            _ if lower.starts_with("--data-dir=") => {
                if let Some((_, val)) = arg.split_once('=') {
                    let trimmed = val.trim();
                    if !trimmed.is_empty() && !trimmed.starts_with("--") {
                        data_dir = Some(PathBuf::from(trimmed));
                    }
                }
            }
            _ if arg.starts_with('-') => {}
            _ => {
                if let Some(url) = resolve_startup_arg_to_url(arg) {
                    startup_urls.push(url);
                }
            }
        }
        i += 1;
    }

    if apply_update {
        if let (Some(target), Some(staged), Some(hash)) = (target_exe, staged_exe, sha256) {
            return CliAction::ApplyUpdate(crate::updater::ApplyUpdateArgs {
                pid,
                target_exe: target,
                staged_exe: staged,
                sha256: hash,
                new_version,
                elevated,
                data_dir,
            });
        }
    }
    if cleanup_install_dir {
        if let Some(dir) = cleanup_dir {
            return CliAction::CleanupInstallDir { pid, dir };
        }
    }
    if uninstall {
        CliAction::Uninstall { silent }
    } else if install {
        CliAction::Install {
            silent,
            desktop_shortcut,
        }
    } else if register_browser {
        CliAction::RegisterBrowser
    } else {
        CliAction::RunNormal {
            startup_urls,
            new_window,
            data_dir,
        }
    }
}

fn is_safe_local_file_ext(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "htm"
            | "html"
            | "shtml"
            | "xhtml"
            | "pdf"
            | "svg"
            | "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "txt"
    )
}

pub fn resolve_startup_arg_to_url(arg: &str) -> Option<String> {
    if arg.chars().any(char::is_control) {
        return None;
    }
    let trimmed = arg.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("aether://")
    {
        return Some(trimmed.to_string());
    }
    if lower.starts_with("file://") {
        if let Ok(parsed) = url::Url::parse(trimmed) {
            if let Ok(path) = parsed.to_file_path() {
                if path.is_file() && is_safe_local_file_ext(&path) {
                    let abs = std::fs::canonicalize(&path).unwrap_or(path);
                    if let Ok(u) = url::Url::from_file_path(&abs) {
                        return Some(u.to_string());
                    }
                }
            }
        }
        return None;
    }
    let path = Path::new(trimmed);
    if path.is_file() && is_safe_local_file_ext(path) {
        let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if let Ok(u) = url::Url::from_file_path(&abs) {
            return Some(u.to_string());
        }
    }
    None
}

pub fn default_install_dir() -> PathBuf {
    let local_base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(dirs::data_local_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    local_base.join("Programs").join(APP_DISPLAY_NAME)
}

pub fn installed_exe_path() -> PathBuf {
    default_install_dir().join(EXE_NAME)
}

fn program_files_installed_exe_path() -> Option<PathBuf> {
    std::env::var_os("ProgramFiles")
        .or_else(|| std::env::var_os("PROGRAMFILES"))
        .map(PathBuf::from)
        .map(|base| base.join(APP_DISPLAY_NAME).join(EXE_NAME))
}

fn start_menu_shortcut_path() -> Option<PathBuf> {
    let roaming = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(dirs::config_dir)?;
    Some(
        roaming
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join(format!("{APP_DISPLAY_NAME}.lnk")),
    )
}

fn all_users_start_menu_shortcut_path() -> Option<PathBuf> {
    std::env::var_os("ProgramData")
        .or_else(|| std::env::var_os("ALLUSERSPROFILE"))
        .map(PathBuf::from)
        .map(|base| {
            base.join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join(format!("{APP_DISPLAY_NAME}.lnk"))
        })
}

fn desktop_shortcut_path() -> Option<PathBuf> {
    dirs::desktop_dir()
        .or_else(|| std::env::var_os("USERPROFILE").map(|u| PathBuf::from(u).join("Desktop")))
        .map(|d| d.join(format!("{APP_DISPLAY_NAME}.lnk")))
}

fn paths_equal_ci(a: &Path, b: &Path) -> bool {
    let a_canon = std::fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let b_canon = std::fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    a_canon
        .to_string_lossy()
        .eq_ignore_ascii_case(&b_canon.to_string_lossy())
}

#[cfg(target_os = "windows")]
mod win {
    use super::*;
    use crate::limiter::to_wide_str;
    use windows::core::{Interface, HSTRING, PCWSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW,
        RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ,
        KEY_WRITE, REG_DWORD, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
    };
    use windows::Win32::UI::Shell::{
        IShellLinkW, SHChangeNotify, ShellExecuteW, ShellLink, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, SW_SHOWNORMAL,
    };

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: Balances the successful `CoInitializeEx` call made on this thread.
                unsafe { CoUninitialize() };
            }
        }
    }

    struct RegKeyGuard(HKEY);
    impl Drop for RegKeyGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: Closes the registry key handle owned by this guard.
                unsafe {
                    let _ = RegCloseKey(self.0);
                }
            }
        }
    }

    pub fn show_info_box(title: &str, message: &str, is_error: bool) {
        let t = HSTRING::from(title);
        let m = HSTRING::from(message);
        let flags = MB_OK
            | if is_error {
                MB_ICONERROR
            } else {
                MB_ICONINFORMATION
            };
        // SAFETY: `m` and `t` are valid null-terminated UTF-16 `HSTRING`s for `MessageBoxW`.
        unsafe {
            let _ = MessageBoxW(None, &m, &t, flags);
        }
    }

    fn reg_create_key(subkey: &str) -> Result<RegKeyGuard, String> {
        let wide = to_wide_str(subkey);
        let mut hkey = HKEY::default();
        // SAFETY: `wide` is null-terminated UTF-16 and `hkey` receives the opened HKCU handle.
        let status = unsafe { RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr()), &mut hkey) };
        if status.is_err() {
            return Err(format!("RegCreateKeyW({subkey}) failed: {status:?}"));
        }
        Ok(RegKeyGuard(hkey))
    }

    fn reg_set_sz(subkey: &str, name: Option<&str>, value: &str) -> Result<(), String> {
        let key = reg_create_key(subkey)?;
        let val_w = to_wide_str(value);
        // SAFETY: `val_w` is an initialized UTF-16 buffer; viewing it as `val_w.len() * 2` bytes is valid.
        let bytes =
            unsafe { std::slice::from_raw_parts(val_w.as_ptr().cast::<u8>(), val_w.len() * 2) };
        let name_w = name.map(to_wide_str);
        let name_pcw = name_w
            .as_ref()
            .map(|w| PCWSTR(w.as_ptr()))
            .unwrap_or(PCWSTR::null());
        // SAFETY: `key.0` is an open writable registry handle and `name_pcw` / `bytes` stay live for the call.
        let status = unsafe { RegSetValueExW(key.0, name_pcw, Some(0), REG_SZ, Some(bytes)) };
        if status.is_err() {
            return Err(format!("RegSetValueExW({subkey}) failed: {status:?}"));
        }
        Ok(())
    }

    fn reg_set_dword(subkey: &str, name: &str, value: u32) -> Result<(), String> {
        let key = reg_create_key(subkey)?;
        let name_w = to_wide_str(name);
        let bytes = value.to_le_bytes();
        // SAFETY: `key.0` is an open writable registry handle and `bytes` is a 4-byte little-endian DWORD.
        let status = unsafe {
            RegSetValueExW(
                key.0,
                PCWSTR(name_w.as_ptr()),
                Some(0),
                REG_DWORD,
                Some(&bytes),
            )
        };
        if status.is_err() {
            return Err(format!(
                "RegSetValueExW({subkey}\\{name}) failed: {status:?}"
            ));
        }
        Ok(())
    }

    fn reg_value_exists(root: HKEY, subkey: &str, name: Option<&str>) -> bool {
        let sub_w = to_wide_str(subkey);
        let mut hkey = HKEY::default();
        // SAFETY: `sub_w` is null-terminated UTF-16 and `hkey` receives a read-only registry handle.
        let status =
            unsafe { RegOpenKeyExW(root, PCWSTR(sub_w.as_ptr()), Some(0), KEY_READ, &mut hkey) };
        if status.is_err() {
            return false;
        }
        let _guard = RegKeyGuard(hkey);
        let name_w = name.map(to_wide_str);
        let name_pcw = name_w
            .as_ref()
            .map(|w| PCWSTR(w.as_ptr()))
            .unwrap_or(PCWSTR::null());
        // SAFETY: `hkey` is an open registry handle guarded by `_guard` and `name_pcw` is null-terminated UTF-16.
        let query = unsafe { RegQueryValueExW(hkey, name_pcw, None, None, None, None) };
        query.is_ok()
    }

    fn reg_read_sz(root: HKEY, subkey: &str, name: Option<&str>) -> Option<String> {
        let sub_w = to_wide_str(subkey);
        let mut hkey = HKEY::default();
        // SAFETY: `sub_w` is null-terminated UTF-16 and `hkey` receives a read-only registry handle.
        let status =
            unsafe { RegOpenKeyExW(root, PCWSTR(sub_w.as_ptr()), Some(0), KEY_READ, &mut hkey) };
        if status.is_err() {
            return None;
        }
        let _guard = RegKeyGuard(hkey);
        let name_w = name.map(to_wide_str);
        let name_pcw = name_w
            .as_ref()
            .map(|w| PCWSTR(w.as_ptr()))
            .unwrap_or(PCWSTR::null());
        let mut val_type = REG_VALUE_TYPE(0);
        let mut cb_data: u32 = 0;
        // SAFETY: Sizing query on open `hkey` with `None` data buffer to learn required byte length.
        let probe = unsafe {
            RegQueryValueExW(
                hkey,
                name_pcw,
                None,
                Some(&mut val_type),
                None,
                Some(&mut cb_data),
            )
        };
        if probe.is_err() || cb_data == 0 || (val_type != REG_SZ && val_type != REG_EXPAND_SZ) {
            return None;
        }
        let mut buf = vec![0u16; (cb_data as usize).div_ceil(2)];
        // SAFETY: `buf` is allocated with at least `cb_data` bytes for reading the UTF-16 registry string.
        let read_res = unsafe {
            RegQueryValueExW(
                hkey,
                name_pcw,
                None,
                Some(&mut val_type),
                Some(buf.as_mut_ptr().cast::<u8>()),
                Some(&mut cb_data),
            )
        };
        if read_res.is_err() {
            return None;
        }
        let u16_len = (cb_data as usize / 2).min(buf.len());
        let end = buf[..u16_len]
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(u16_len);
        Some(String::from_utf16_lossy(&buf[..end]))
    }

    fn reg_delete_tree(subkey: &str) {
        let sub_w = to_wide_str(subkey);
        // SAFETY: `sub_w` is a null-terminated UTF-16 subkey path under `HKEY_CURRENT_USER`.
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(sub_w.as_ptr()));
        }
    }

    fn reg_delete_value(subkey: &str, name: &str) {
        let sub_w = to_wide_str(subkey);
        let mut hkey = HKEY::default();
        // SAFETY: Opens `sub_w` under `HKEY_CURRENT_USER` with write access.
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(sub_w.as_ptr()),
                Some(0),
                KEY_WRITE,
                &mut hkey,
            )
        };
        if status.is_ok() {
            let _guard = RegKeyGuard(hkey);
            let name_w = to_wide_str(name);
            // SAFETY: Deletes `name_w` from the open writable registry key guarded by `_guard`.
            unsafe {
                let _ = RegDeleteValueW(hkey, PCWSTR(name_w.as_ptr()));
            }
        }
    }

    pub fn create_shortcut(
        lnk_path: &Path,
        target_exe: &Path,
        working_dir: &Path,
        description: &str,
    ) -> Result<(), String> {
        if let Some(parent) = lnk_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create shortcut dir: {e}"))?;
        }
        // SAFETY: Initializes STA COM for `IShellLinkW`; `_com_guard` balances with `CoUninitialize`.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let _com_guard = ComGuard(hr.is_ok());

        // SAFETY: COM is initialized on this thread; creates `ShellLink` and saves the `.lnk` file.
        unsafe {
            let shell_link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("CoCreateInstance(ShellLink) failed: {e}"))?;

            let target_h = HSTRING::from(target_exe.as_os_str());
            shell_link
                .SetPath(&target_h)
                .map_err(|e| format!("IShellLinkW::SetPath failed: {e}"))?;

            let wd_h = HSTRING::from(working_dir.as_os_str());
            shell_link
                .SetWorkingDirectory(&wd_h)
                .map_err(|e| format!("IShellLinkW::SetWorkingDirectory failed: {e}"))?;

            let desc_h = HSTRING::from(description);
            shell_link
                .SetDescription(&desc_h)
                .map_err(|e| format!("IShellLinkW::SetDescription failed: {e}"))?;

            shell_link
                .SetIconLocation(&target_h, 0)
                .map_err(|e| format!("IShellLinkW::SetIconLocation failed: {e}"))?;

            let persist: IPersistFile = shell_link
                .cast()
                .map_err(|e| format!("QueryInterface(IPersistFile) failed: {e}"))?;
            let lnk_h = HSTRING::from(lnk_path.as_os_str());
            persist
                .Save(&lnk_h, true)
                .map_err(|e| format!("IPersistFile::Save failed: {e}"))?;
        }
        Ok(())
    }

    pub fn register_windows_integration(exe_path: &Path, install_dir: &Path) -> Result<(), String> {
        let exe_str = exe_path.to_string_lossy().to_string();
        let dir_str = install_dir.to_string_lossy().to_string();
        let icon_loc = format!("{exe_str},0");
        let open_cmd = format!("\"{exe_str}\"");
        let open_url_cmd = format!("\"{exe_str}\" \"%1\"");
        let uninstall_cmd = format!("\"{exe_str}\" --uninstall");
        let quiet_uninstall_cmd = format!("\"{exe_str}\" --uninstall-silent");
        let size_kb = std::fs::metadata(exe_path)
            .map(|m| ((m.len() / 1024).max(1024)) as u32)
            .unwrap_or(10_240);

        // 1. Installed Apps / Programs & Features (HKCU)
        reg_set_sz(UNINSTALL_REG_SUBKEY, Some("DisplayName"), APP_DISPLAY_NAME)?;
        reg_set_sz(UNINSTALL_REG_SUBKEY, Some("DisplayIcon"), &icon_loc)?;
        reg_set_sz(UNINSTALL_REG_SUBKEY, Some("DisplayVersion"), APP_VERSION)?;
        reg_set_sz(UNINSTALL_REG_SUBKEY, Some("Publisher"), APP_PUBLISHER)?;
        reg_set_sz(UNINSTALL_REG_SUBKEY, Some("InstallLocation"), &dir_str)?;
        reg_set_sz(
            UNINSTALL_REG_SUBKEY,
            Some("UninstallString"),
            &uninstall_cmd,
        )?;
        reg_set_sz(
            UNINSTALL_REG_SUBKEY,
            Some("QuietUninstallString"),
            &quiet_uninstall_cmd,
        )?;
        reg_set_sz(
            UNINSTALL_REG_SUBKEY,
            Some("URLInfoAbout"),
            "https://github.com/MuharremDidici/aether-browser",
        )?;
        reg_set_dword(UNINSTALL_REG_SUBKEY, "NoModify", 1)?;
        reg_set_dword(UNINSTALL_REG_SUBKEY, "NoRepair", 1)?;
        reg_set_dword(UNINSTALL_REG_SUBKEY, "EstimatedSize", size_kb)?;

        // 2. Win+R / Shell App Paths
        reg_set_sz(APP_PATHS_REG_SUBKEY, None, &exe_str)?;
        reg_set_sz(APP_PATHS_REG_SUBKEY, Some("Path"), &dir_str)?;

        // 3. Default Web Browser Registration (StartMenuInternet + RegisteredApplications + ProgId)
        reg_set_sz(
            REGISTERED_APPS_REG_SUBKEY,
            Some(APP_DISPLAY_NAME),
            CAPABILITIES_REG_SUBKEY,
        )?;
        reg_set_sz(START_MENU_INTERNET_SUBKEY, None, APP_DISPLAY_NAME)?;
        reg_set_sz(
            &format!(r"{START_MENU_INTERNET_SUBKEY}\DefaultIcon"),
            None,
            &icon_loc,
        )?;
        reg_set_sz(
            &format!(r"{START_MENU_INTERNET_SUBKEY}\shell\open\command"),
            None,
            &open_cmd,
        )?;

        reg_set_sz(
            CAPABILITIES_REG_SUBKEY,
            Some("ApplicationName"),
            APP_DISPLAY_NAME,
        )?;
        reg_set_sz(
            CAPABILITIES_REG_SUBKEY,
            Some("ApplicationDescription"),
            APP_DESCRIPTION,
        )?;
        reg_set_sz(CAPABILITIES_REG_SUBKEY, Some("ApplicationIcon"), &icon_loc)?;

        let url_assoc = format!(r"{CAPABILITIES_REG_SUBKEY}\URLAssociations");
        reg_set_sz(&url_assoc, Some("http"), PROG_ID_NAME)?;
        reg_set_sz(&url_assoc, Some("https"), PROG_ID_NAME)?;

        let startmenu_caps = format!(r"{CAPABILITIES_REG_SUBKEY}\Startmenu");
        reg_set_sz(&startmenu_caps, Some("StartMenuInternet"), "AetherBrowser")?;

        let file_assoc = format!(r"{CAPABILITIES_REG_SUBKEY}\FileAssociations");
        for ext in [".htm", ".html", ".shtml", ".xhtml"] {
            reg_set_sz(&file_assoc, Some(ext), PROG_ID_NAME)?;
            reg_set_sz(
                &format!(r"Software\Classes\{ext}\OpenWithProgids"),
                Some(PROG_ID_NAME),
                "",
            )?;
        }
        reg_set_sz(&file_assoc, Some(".pdf"), PROG_ID_PDF_NAME)?;
        reg_set_sz(
            r"Software\Classes\.pdf\OpenWithProgids",
            Some(PROG_ID_PDF_NAME),
            "",
        )?;
        reg_set_sz(&file_assoc, Some(".webp"), PROG_ID_WEBP_NAME)?;
        reg_set_sz(
            r"Software\Classes\.webp\OpenWithProgids",
            Some(PROG_ID_WEBP_NAME),
            "",
        )?;

        for (subkey, desc) in [
            (PROG_ID_SUBKEY, "Aether HTML Document"),
            (PROG_ID_PDF_SUBKEY, "Aether PDF Document"),
            (PROG_ID_WEBP_SUBKEY, "Aether WebP Image"),
        ] {
            reg_set_sz(subkey, None, desc)?;
            reg_set_sz(&format!(r"{subkey}\DefaultIcon"), None, &icon_loc)?;
            reg_set_sz(
                &format!(r"{subkey}\shell\open\command"),
                None,
                &open_url_cmd,
            )?;
        }

        // SAFETY: Broadcasts file/protocol association refresh notification to Windows Shell.
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
        Ok(())
    }

    pub fn unregister_windows_integration() {
        let expected_dir = super::default_install_dir();
        let expected_exe = super::installed_exe_path();
        let mut removed_any = false;

        let uninstall_loc = reg_read_sz(
            HKEY_CURRENT_USER,
            UNINSTALL_REG_SUBKEY,
            Some("InstallLocation"),
        );
        if super::install_location_matches(uninstall_loc.as_deref(), &expected_dir) {
            reg_delete_tree(UNINSTALL_REG_SUBKEY);
            removed_any = true;
        }

        let app_path_exe = reg_read_sz(HKEY_CURRENT_USER, APP_PATHS_REG_SUBKEY, None);
        let app_path_dir = reg_read_sz(HKEY_CURRENT_USER, APP_PATHS_REG_SUBKEY, Some("Path"));
        if super::command_points_to_exe(app_path_exe.as_deref().unwrap_or(""), &expected_exe)
            || super::install_location_matches(app_path_dir.as_deref(), &expected_dir)
        {
            reg_delete_tree(APP_PATHS_REG_SUBKEY);
            removed_any = true;
        }

        let start_cmd = reg_read_sz(
            HKEY_CURRENT_USER,
            &format!(r"{START_MENU_INTERNET_SUBKEY}\shell\open\command"),
            None,
        );
        if super::command_points_to_exe(start_cmd.as_deref().unwrap_or(""), &expected_exe) {
            reg_delete_value(REGISTERED_APPS_REG_SUBKEY, APP_DISPLAY_NAME);
            reg_delete_tree(START_MENU_INTERNET_SUBKEY);
            removed_any = true;
        }

        for (subkey, exts, prog_id) in [
            (
                PROG_ID_SUBKEY,
                &[".htm", ".html", ".shtml", ".xhtml"][..],
                PROG_ID_NAME,
            ),
            (PROG_ID_PDF_SUBKEY, &[".pdf"][..], PROG_ID_PDF_NAME),
            (PROG_ID_WEBP_SUBKEY, &[".webp"][..], PROG_ID_WEBP_NAME),
        ] {
            let prog_cmd = reg_read_sz(
                HKEY_CURRENT_USER,
                &format!(r"{subkey}\shell\open\command"),
                None,
            );
            if super::command_points_to_exe(prog_cmd.as_deref().unwrap_or(""), &expected_exe) {
                reg_delete_tree(subkey);
                for ext in exts {
                    reg_delete_value(&format!(r"Software\Classes\{ext}\OpenWithProgids"), prog_id);
                }
                removed_any = true;
            }
        }

        if removed_any {
            // SAFETY: Broadcasts association removal refresh to Windows Shell.
            unsafe {
                SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
            }
        }
    }

    pub fn is_registered_in_registry() -> bool {
        let has_uninstall =
            reg_value_exists(HKEY_CURRENT_USER, UNINSTALL_REG_SUBKEY, Some("DisplayName"))
                || reg_value_exists(
                    HKEY_CURRENT_USER,
                    INNO_UNINSTALL_REG_SUBKEY,
                    Some("DisplayName"),
                )
                || reg_value_exists(
                    HKEY_LOCAL_MACHINE,
                    UNINSTALL_REG_SUBKEY,
                    Some("DisplayName"),
                )
                || reg_value_exists(
                    HKEY_LOCAL_MACHINE,
                    INNO_UNINSTALL_REG_SUBKEY,
                    Some("DisplayName"),
                );
        let has_registered_app = reg_value_exists(
            HKEY_CURRENT_USER,
            REGISTERED_APPS_REG_SUBKEY,
            Some(APP_DISPLAY_NAME),
        ) || reg_value_exists(
            HKEY_LOCAL_MACHINE,
            REGISTERED_APPS_REG_SUBKEY,
            Some(APP_DISPLAY_NAME),
        );
        has_uninstall && has_registered_app
    }

    pub fn open_default_apps() -> Result<(), String> {
        let op = HSTRING::from("open");
        let target = HSTRING::from("ms-settings:defaultapps");
        // SAFETY: `op` and `target` are valid null-terminated UTF-16 `HSTRING`s for `ShellExecuteW`.
        let res = unsafe {
            ShellExecuteW(
                None,
                &op,
                &target,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (res.0 as isize) <= 32 {
            return Err(format!("Failed to open Windows Default Apps ({:?})", res.0));
        }
        Ok(())
    }

    pub fn schedule_self_dir_cleanup(dir: &Path) {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let Ok(cur_exe) = std::env::current_exe() else {
            return;
        };
        let stage_dir = std::env::temp_dir().join(format!(
            "aether-uninstall-cleanup-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        if std::fs::create_dir_all(&stage_dir).is_err() {
            return;
        }
        let temp_helper = stage_dir.join("aether-uninstall-cleanup.exe");
        if std::fs::copy(&cur_exe, &temp_helper).is_err() {
            let _ = std::fs::remove_dir_all(&stage_dir);
            return;
        }
        super::copy_sibling_webview2_loader_if_present(&cur_exe, &stage_dir);
        let pid_str = std::process::id().to_string();
        let dir_str = dir.to_string_lossy().into_owned();
        if std::process::Command::new(&temp_helper)
            .args([
                "--cleanup-install-dir",
                "--pid",
                &pid_str,
                "--dir",
                &dir_str,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .is_err()
        {
            let _ = std::fs::remove_dir_all(&stage_dir);
        }
    }

    pub fn run_native_self_dir_cleanup(pid: u32, dir: &Path) {
        use std::os::windows::process::CommandExt;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        };

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        if !super::paths_equal_ci(dir, &super::default_install_dir()) {
            return;
        }
        let Ok(cur_exe) = std::env::current_exe() else {
            return;
        };
        if !super::is_staged_temp_cleanup_helper(&cur_exe, &std::env::temp_dir()) {
            return;
        }
        if pid != 0 && pid != std::process::id() {
            // SAFETY: Opens a synchronize-only handle to `pid`, waits up to 15s for exit, and closes it.
            unsafe {
                if let Ok(proc_h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                    let _ = WaitForSingleObject(proc_h, 15_000);
                    let _ = CloseHandle(proc_h);
                }
            }
        }
        for _ in 0..10 {
            if !dir.exists() || std::fs::remove_dir_all(dir).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        if let Some(raw_cmd_args) = super::build_staged_cleanup_dir_cmd_args(&cur_exe) {
            let cmd_exe = super::resolve_system_cmd_exe();
            let _ = std::process::Command::new(cmd_exe)
                .raw_arg(raw_cmd_args)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn resolve_system_cmd_exe() -> PathBuf {
    let sys_root = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    sys_root.join("System32").join("cmd.exe")
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn has_unsafe_cmd_chars(s: &str) -> bool {
    s.chars()
        .any(|c| c.is_control() || matches!(c, '%' | '&' | '|' | '<' | '>' | '^' | '!' | '"'))
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn is_staged_temp_cleanup_helper(cur_exe: &Path, temp_dir: &Path) -> bool {
    let Ok(canon_exe) = cur_exe.canonicalize() else {
        return false;
    };
    let Ok(canon_temp) = temp_dir.canonicalize() else {
        return false;
    };
    if !canon_exe.is_file() || !canon_exe.starts_with(&canon_temp) {
        return false;
    }
    let Some(parent) = canon_exe.parent() else {
        return false;
    };
    if parent == canon_temp {
        return false;
    }
    let parent_ok = parent
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| {
            n.to_ascii_lowercase()
                .starts_with("aether-uninstall-cleanup-")
        });
    let exe_ok = canon_exe
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("aether-uninstall-cleanup.exe"));
    parent_ok && exe_ok
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn build_staged_cleanup_dir_cmd_args(self_exe: &Path) -> Option<String> {
    let parent = self_exe.parent()?;
    let raw_dir = parent.to_string_lossy();
    let trimmed_dir = raw_dir.trim();
    if trimmed_dir.is_empty() || has_unsafe_cmd_chars(trimmed_dir) {
        return None;
    }
    let folder_ok = parent
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| {
            n.to_ascii_lowercase()
                .starts_with("aether-uninstall-cleanup-")
        });
    if !folder_ok {
        return None;
    }
    Some(format!(
        "/C ping 127.0.0.1 -n 3 >NUL & rmdir /S /Q \"{trimmed_dir}\""
    ))
}

pub(crate) fn copy_sibling_webview2_loader_if_present(source_exe: &Path, target_dir: &Path) {
    let Some(parent) = source_exe.parent() else {
        return;
    };
    let src_dll = parent.join("WebView2Loader.dll");
    if src_dll.is_file() {
        let dst_dll = target_dir.join("WebView2Loader.dll");
        if !paths_equal_ci(&src_dll, &dst_dll) {
            let _ = std::fs::copy(&src_dll, &dst_dll);
        }
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn install_location_matches(reg_val: Option<&str>, expected_dir: &Path) -> bool {
    let Some(raw) = reg_val.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let clean = raw.trim_matches('"').trim_end_matches(['\\', '/']);
    let exp_clean = expected_dir
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_string();
    paths_equal_ci(Path::new(clean), Path::new(&exp_clean))
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn command_points_to_exe(cmd: &str, expected_exe: &Path) -> bool {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return false;
    }
    let exe_token = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else {
        trimmed.split_whitespace().next().unwrap_or("")
    };
    if exe_token.is_empty() {
        return false;
    }
    paths_equal_ci(Path::new(exe_token), expected_exe)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn replace_installed_exe(source_exe: &Path, target_exe: &Path) -> Result<(), String> {
    let parent = target_exe
        .parent()
        .ok_or_else(|| "Target executable has no parent directory".to_string())?;
    let file_name = target_exe
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(EXE_NAME);
    let temp_exe = parent.join(format!("{file_name}.tmp"));
    let old_exe = parent.join(format!("{file_name}.old"));

    std::fs::copy(source_exe, &temp_exe)
        .map_err(|e| format!("Failed to copy executable to install folder: {e}"))?;

    let _ = std::fs::remove_file(&old_exe);
    let moved_existing = if target_exe.exists() {
        std::fs::rename(target_exe, &old_exe).is_ok()
    } else {
        false
    };

    if let Err(rename_err) = std::fs::rename(&temp_exe, target_exe) {
        if moved_existing {
            let _ = std::fs::rename(&old_exe, target_exe);
        }
        let _ = std::fs::remove_file(&temp_exe);
        std::fs::copy(source_exe, target_exe).map_err(|copy_err| {
            format!(
                "Failed to stage executable ({rename_err}; retry failed: {copy_err}). Close running Aether Browser instances and retry."
            )
        })?;
    }
    let _ = std::fs::remove_file(&old_exe);
    Ok(())
}

pub fn get_install_status() -> InstallStatus {
    let per_user_exe = installed_exe_path();
    let machine_exe = program_files_installed_exe_path();
    let current_exe = std::env::current_exe().ok();
    let running_machine = current_exe
        .as_ref()
        .zip(machine_exe.as_ref())
        .map(|(cur, m)| paths_equal_ci(cur, m))
        .unwrap_or(false);
    let running_per_user = current_exe
        .as_ref()
        .map(|cur| paths_equal_ci(cur, &per_user_exe))
        .unwrap_or(false);

    let active_installed_exe = if running_machine {
        machine_exe.clone().unwrap_or_else(|| per_user_exe.clone())
    } else if running_per_user || per_user_exe.is_file() {
        per_user_exe.clone()
    } else if let Some(ref m_exe) = machine_exe {
        if m_exe.is_file() {
            m_exe.clone()
        } else {
            per_user_exe.clone()
        }
    } else {
        per_user_exe.clone()
    };

    let installed_bin = active_installed_exe.is_file();
    let is_running_installed = running_per_user || running_machine;
    let has_start_menu_shortcut = start_menu_shortcut_path()
        .map(|p| p.is_file())
        .unwrap_or(false)
        || all_users_start_menu_shortcut_path()
            .map(|p| p.is_file())
            .unwrap_or(false);
    let has_desktop_shortcut = desktop_shortcut_path()
        .map(|p| p.is_file())
        .unwrap_or(false);
    #[cfg(target_os = "windows")]
    let is_registered_browser = win::is_registered_in_registry();
    #[cfg(not(target_os = "windows"))]
    let is_registered_browser = false;

    InstallStatus {
        installed: installed_bin && (has_start_menu_shortcut || is_registered_browser),
        install_path: active_installed_exe.to_string_lossy().to_string(),
        is_running_installed,
        has_start_menu_shortcut,
        has_desktop_shortcut,
        is_registered_browser,
    }
}

pub fn install_app(desktop_shortcut: bool) -> Result<InstallStatus, String> {
    #[cfg(target_os = "windows")]
    {
        const ICON_BYTES: &[u8] = include_bytes!("../../../assets/aether-icon.ico");

        let install_dir = default_install_dir();
        std::fs::create_dir_all(&install_dir)
            .map_err(|e| format!("Failed to create install directory: {e}"))?;

        let target_exe = install_dir.join(EXE_NAME);
        let current_exe = std::env::current_exe()
            .map_err(|e| format!("Failed to locate current executable: {e}"))?;

        if !paths_equal_ci(&current_exe, &target_exe) {
            replace_installed_exe(&current_exe, &target_exe)?;
            copy_sibling_webview2_loader_if_present(&current_exe, &install_dir);
        }

        let icon_path = install_dir.join(ICON_NAME);
        let _ = std::fs::write(&icon_path, ICON_BYTES);

        if let Some(start_lnk) = start_menu_shortcut_path() {
            win::create_shortcut(&start_lnk, &target_exe, &install_dir, APP_DESCRIPTION)?;
        }
        if desktop_shortcut {
            if let Some(desk_lnk) = desktop_shortcut_path() {
                win::create_shortcut(&desk_lnk, &target_exe, &install_dir, APP_DESCRIPTION)?;
            }
        }

        win::register_windows_integration(&target_exe, &install_dir)?;
        Ok(get_install_status())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = desktop_shortcut;
        Err("Windows installation is only supported on Windows".to_string())
    }
}

pub fn uninstall_app() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        if let Some(start_lnk) = start_menu_shortcut_path() {
            let _ = std::fs::remove_file(start_lnk);
        }
        if let Some(desk_lnk) = desktop_shortcut_path() {
            let _ = std::fs::remove_file(desk_lnk);
        }
        win::unregister_windows_integration();

        let install_dir = default_install_dir();
        if install_dir.is_dir() {
            let target_exe = install_dir.join(EXE_NAME);
            let running_installed = std::env::current_exe()
                .map(|cur| paths_equal_ci(&cur, &target_exe))
                .unwrap_or(false);
            if running_installed {
                win::schedule_self_dir_cleanup(&install_dir);
            } else {
                let _ = std::fs::remove_dir_all(&install_dir);
            }
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Windows uninstallation is only supported on Windows".to_string())
    }
}

pub fn open_windows_default_apps_settings() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        win::open_default_apps()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Windows Default Apps is only supported on Windows".to_string())
    }
}

/// Processes CLI installer flags (`--install`, `--uninstall`, `--register-browser`, `--new-window`)
/// before starting the GUI. Returns `Some(StartupLaunchOptions)` if normal browser startup should proceed.
pub fn handle_cli_action_if_needed() -> Option<StartupLaunchOptions> {
    match parse_cli_args(std::env::args()) {
        CliAction::RunNormal {
            startup_urls,
            new_window,
            data_dir,
        } => {
            let resolved_data_dir = data_dir.or_else(|| {
                std::env::var_os("AETHER_DATA_DIR")
                    .map(|v| v.to_string_lossy().trim().to_string())
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
            });
            Some(StartupLaunchOptions {
                startup_urls,
                new_window,
                data_dir: resolved_data_dir,
            })
        }
        CliAction::Install {
            silent,
            desktop_shortcut,
        } => {
            match install_app(desktop_shortcut) {
                Ok(status) => {
                    if !silent {
                        #[cfg(target_os = "windows")]
                        win::show_info_box(
                            "Aether Browser Kurulumu Tamamlandı",
                            &format!(
                                "Aether Browser Windows'a başarıyla kuruldu:\n{}\n\n\
                                 • Başlat Menüsü ve Windows Arama'ya eklendi\n\
                                 • Programlar (Kaldır) listesine kaydedildi\n\
                                 • Varsayılan Web Tarayıcısı olarak seçilebilir",
                                status.install_path
                            ),
                            false,
                        );
                        #[cfg(not(target_os = "windows"))]
                        let _ = status;
                    }
                }
                Err(e) => {
                    if !silent {
                        #[cfg(target_os = "windows")]
                        win::show_info_box("Aether Browser Install Error", &e, true);
                        #[cfg(not(target_os = "windows"))]
                        eprintln!("Install error: {e}");
                    }
                }
            }
            None
        }
        CliAction::Uninstall { silent } => {
            match uninstall_app() {
                Ok(()) => {
                    if !silent {
                        #[cfg(target_os = "windows")]
                        win::show_info_box(
                            "Aether Browser Kaldırıldı",
                            "Aether Browser kısayolları ve Windows kayıtları kaldırıldı.\n\
                             (Profil/yer imi verileriniz güvenlik için AppData içinde korunur.)",
                            false,
                        );
                    }
                }
                Err(e) => {
                    if !silent {
                        #[cfg(target_os = "windows")]
                        win::show_info_box("Aether Browser Uninstall Error", &e, true);
                        #[cfg(not(target_os = "windows"))]
                        eprintln!("Uninstall error: {e}");
                    }
                }
            }
            None
        }
        CliAction::RegisterBrowser => {
            #[cfg(target_os = "windows")]
            if let Ok(exe) = std::env::current_exe() {
                if let Some(dir) = exe.parent() {
                    let _ = win::register_windows_integration(&exe, dir);
                }
            }
            None
        }
        CliAction::ApplyUpdate(args) => {
            if let Err(err) = crate::updater::run_native_apply_update(&args) {
                #[cfg(target_os = "windows")]
                win::show_info_box("Aether Browser Update Error", &err, true);
                #[cfg(not(target_os = "windows"))]
                eprintln!("Update error: {err}");
            }
            None
        }
        CliAction::CleanupInstallDir { pid, dir } => {
            #[cfg(target_os = "windows")]
            win::run_native_self_dir_cleanup(pid, &dir);
            #[cfg(not(target_os = "windows"))]
            let _ = (pid, dir);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_cli_args_recognizes_install_uninstall_and_urls() {
        assert_eq!(
            parse_cli_args(["aether-browser.exe", "--install"]),
            CliAction::Install {
                silent: false,
                desktop_shortcut: true
            }
        );
        assert_eq!(
            parse_cli_args([
                "aether-browser.exe",
                "--install-silent",
                "--no-desktop-shortcut"
            ]),
            CliAction::Install {
                silent: true,
                desktop_shortcut: false
            }
        );
        assert_eq!(
            parse_cli_args(["aether-browser.exe", "--uninstall"]),
            CliAction::Uninstall { silent: false }
        );
        assert_eq!(
            parse_cli_args(["aether-browser.exe", "--uninstall-silent"]),
            CliAction::Uninstall { silent: true }
        );
        assert_eq!(
            parse_cli_args(["aether-browser.exe", "--register-browser"]),
            CliAction::RegisterBrowser
        );
        assert_eq!(
            parse_cli_args([
                "aether-browser.exe",
                "--some-unknown-flag",
                "https://example.com/path?a=1",
                "aether://settings"
            ]),
            CliAction::RunNormal {
                startup_urls: vec![
                    "https://example.com/path?a=1".to_string(),
                    "aether://settings".to_string()
                ],
                new_window: false,
                data_dir: None,
            }
        );
        assert_eq!(
            parse_cli_args([
                "aether-browser.exe",
                "--new-window",
                "https://rust-lang.org"
            ]),
            CliAction::RunNormal {
                startup_urls: vec!["https://rust-lang.org".to_string()],
                new_window: true,
                data_dir: None,
            }
        );
        assert_eq!(
            parse_cli_args([
                "aether-browser.exe",
                "--data-dir",
                "C:\\Temp\\aether-smoke",
                "https://example.com"
            ]),
            CliAction::RunNormal {
                startup_urls: vec!["https://example.com".to_string()],
                new_window: false,
                data_dir: Some(PathBuf::from("C:\\Temp\\aether-smoke")),
            }
        );
        assert_eq!(
            parse_cli_args(["aether-browser.exe", "--data-dir=C:\\Temp\\aether-smoke-eq"]),
            CliAction::RunNormal {
                startup_urls: Vec::new(),
                new_window: false,
                data_dir: Some(PathBuf::from("C:\\Temp\\aether-smoke-eq")),
            }
        );
    }

    #[test]
    fn registry_paths_are_hkcu_safe_and_consistent() {
        assert!(CAPABILITIES_REG_SUBKEY.starts_with(START_MENU_INTERNET_SUBKEY));
        assert!(UNINSTALL_REG_SUBKEY.contains("AetherBrowser"));
        assert!(APP_PATHS_REG_SUBKEY.ends_with("aether-browser.exe"));
        assert_eq!(PROG_ID_NAME, "AetherHTML");
    }

    #[test]
    fn resolves_safe_local_file_urls_and_rejects_unsafe_ones() {
        let tmp = std::env::temp_dir().join(format!("aether-cli-file-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let html = tmp.join("doc.html");
        let exe = tmp.join("bad.exe");
        std::fs::write(&html, "<h1>hi</h1>").unwrap();
        std::fs::write(&exe, b"MZ").unwrap();

        let html_uri = url::Url::from_file_path(&html).unwrap().to_string();
        assert!(resolve_startup_arg_to_url(&html_uri).is_some());
        assert!(resolve_startup_arg_to_url(&html.to_string_lossy()).is_some());

        let exe_uri = url::Url::from_file_path(&exe).unwrap().to_string();
        assert_eq!(resolve_startup_arg_to_url(&exe_uri), None);
        assert_eq!(resolve_startup_arg_to_url(&exe.to_string_lossy()), None);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn cli_parser_rejects_flag_values_and_control_chars_in_startup_urls() {
        assert_eq!(
            parse_cli_args([
                "aether-browser.exe",
                "--data-dir",
                "--new-window",
                "https://example.com"
            ]),
            CliAction::RunNormal {
                startup_urls: vec!["https://example.com".to_string()],
                new_window: true,
                data_dir: None,
            }
        );
        assert_eq!(
            parse_cli_args([
                "aether-browser.exe",
                "--apply-update",
                "--target",
                "--staged"
            ]),
            CliAction::RunNormal {
                startup_urls: Vec::new(),
                new_window: false,
                data_dir: None,
            }
        );

        assert_eq!(
            resolve_startup_arg_to_url("https://example.com/\nfoo"),
            None
        );
        assert_eq!(resolve_startup_arg_to_url("http://example.com/\rbar"), None);
        assert_eq!(resolve_startup_arg_to_url("aether://settings\x00"), None);
        assert_eq!(resolve_startup_arg_to_url("https://example.com/\t"), None);
        assert_eq!(
            resolve_startup_arg_to_url("https://example.com/ok"),
            Some("https://example.com/ok".to_string())
        );

        let cmd = build_staged_cleanup_dir_cmd_args(Path::new(
            r"C:\Temp\aether-uninstall-cleanup-1-abc\aether-uninstall-cleanup.exe",
        ))
        .unwrap();
        assert_eq!(
            cmd,
            r#"/C ping 127.0.0.1 -n 3 >NUL & rmdir /S /Q "C:\Temp\aether-uninstall-cleanup-1-abc""#
        );
        assert!(build_staged_cleanup_dir_cmd_args(Path::new(
            r"C:\Temp\aether-uninstall-cleanup-1\%TEMP%\aether-uninstall-cleanup.exe"
        ))
        .is_none());
        assert!(build_staged_cleanup_dir_cmd_args(Path::new("bad\"path.exe")).is_none());

        let tmp = std::env::temp_dir().join(format!("aether-replace-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let src = tmp.join("new.exe");
        let dst = tmp.join("aether-browser.exe");
        std::fs::write(&src, b"new-bin").unwrap();
        std::fs::write(&dst, b"old-bin").unwrap();
        replace_installed_exe(&src, &dst).unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"new-bin");
        assert!(!tmp.join("aether-browser.exe.old").exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn install_ownership_checks_and_webview2_loader_sibling_copy() {
        let dir = PathBuf::from(r"C:\Users\Alice\AppData\Local\AetherBrowser");
        let exe = dir.join("aether-browser.exe");
        assert!(install_location_matches(
            Some(r#""C:\Users\Alice\AppData\Local\AetherBrowser\""#),
            &dir
        ));
        assert!(!install_location_matches(
            Some(r"C:\Program Files\Aether Browser"),
            &dir
        ));
        assert!(!install_location_matches(None, &dir));

        assert!(command_points_to_exe(
            r#""C:\Users\Alice\AppData\Local\AetherBrowser\aether-browser.exe" "%1""#,
            &exe
        ));
        assert!(!command_points_to_exe(
            r#""C:\Program Files\Aether Browser\aether-browser.exe" "%1""#,
            &exe
        ));

        let tmp = std::env::temp_dir().join(format!("aether-dll-copy-{}", uuid::Uuid::new_v4()));
        let src_dir = tmp.join("src");
        let dst_dir = tmp.join("dst");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();
        let src_exe = src_dir.join("aether-browser.exe");
        std::fs::write(&src_exe, b"MZ").unwrap();
        std::fs::write(src_dir.join("WebView2Loader.dll"), b"dll-bytes").unwrap();

        copy_sibling_webview2_loader_if_present(&src_exe, &dst_dir);
        assert_eq!(
            std::fs::read(dst_dir.join("WebView2Loader.dll")).unwrap(),
            b"dll-bytes"
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn cmd_injection_guard_staged_cleanup_helper_and_split_progids() {
        assert!(!has_unsafe_cmd_chars(
            r"C:\Users\Alice\AppData\Local\Temp\aether-uninstall-cleanup-12-ab"
        ));
        for ch in ["%", "&", "|", "<", ">", "^", "!", "\"", "\n", "\r", "\0"] {
            assert!(
                has_unsafe_cmd_chars(&format!(r"C:\Temp\bad{ch}dir")),
                "expected {ch:?} to be rejected by has_unsafe_cmd_chars"
            );
        }

        let temp_root = std::env::temp_dir();
        let staged_dir = temp_root.join(format!(
            "aether-uninstall-cleanup-99-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&staged_dir).unwrap();
        let valid_helper = staged_dir.join("aether-uninstall-cleanup.exe");
        let bad_name = staged_dir.join("other.exe");
        std::fs::write(&valid_helper, b"MZ").unwrap();
        std::fs::write(&bad_name, b"MZ").unwrap();
        assert!(is_staged_temp_cleanup_helper(&valid_helper, &temp_root));
        assert!(!is_staged_temp_cleanup_helper(&bad_name, &temp_root));
        assert!(!is_staged_temp_cleanup_helper(
            &temp_root.join("aether-uninstall-cleanup.exe"),
            &temp_root
        ));
        assert!(!is_staged_temp_cleanup_helper(
            Path::new(r"C:\Program Files\Aether Browser\aether-uninstall-cleanup.exe"),
            &temp_root
        ));
        let _ = std::fs::remove_dir_all(&staged_dir);

        assert_ne!(PROG_ID_NAME, PROG_ID_PDF_NAME);
        assert_ne!(PROG_ID_NAME, PROG_ID_WEBP_NAME);
        assert_ne!(PROG_ID_PDF_NAME, PROG_ID_WEBP_NAME);
    }
}
