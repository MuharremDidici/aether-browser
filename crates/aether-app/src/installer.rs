//! Native Windows per-user installer, Start Menu / Desktop shortcut generator,
//! Windows Registry registration (Uninstall, App Paths, Default Web Browser),
//! and CLI startup argument dispatcher for Aether Browser.

use aether_core::models::APP_VERSION;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const APP_DISPLAY_NAME: &str = "Aether Browser";
const APP_PUBLISHER: &str = "Aether Browser Team";
const APP_DESCRIPTION: &str =
    "Ultra-low CPU/GPU, privacy-first native Rust desktop web browser";
const EXE_NAME: &str = "aether-browser.exe";
const ICON_NAME: &str = "aether-icon.ico";

const UNINSTALL_REG_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\AetherBrowser";
const INNO_UNINSTALL_REG_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{8E9F4A17-B3A5-4F3C-9F3E-6B1D0A5E2110}_is1";
const APP_PATHS_REG_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\App Paths\aether-browser.exe";
const REGISTERED_APPS_REG_SUBKEY: &str = r"Software\RegisteredApplications";
const START_MENU_INTERNET_SUBKEY: &str =
    r"Software\Clients\StartMenuInternet\AetherBrowser";
const CAPABILITIES_REG_SUBKEY: &str =
    r"Software\Clients\StartMenuInternet\AetherBrowser\Capabilities";
const PROG_ID_SUBKEY: &str = r"Software\Classes\AetherHTML";
const PROG_ID_NAME: &str = "AetherHTML";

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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliAction {
    RunNormal {
        startup_urls: Vec<String>,
        new_window: bool,
    },
    Install { silent: bool, desktop_shortcut: bool },
    Uninstall { silent: bool },
    RegisterBrowser,
}

pub fn parse_cli_args<I, S>(args: I) -> CliAction
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut install = false;
    let mut uninstall = false;
    let mut silent = false;
    let mut desktop_shortcut = true;
    let mut register_browser = false;
    let mut new_window = false;
    let mut startup_urls = Vec::new();

    for raw in args.into_iter().skip(1) {
        let arg = raw.as_ref().trim();
        if arg.is_empty() {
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
            _ if arg.starts_with('-') => {}
            _ => {
                if let Some(url) = resolve_startup_arg_to_url(arg) {
                    startup_urls.push(url);
                }
            }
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
        }
    }
}

fn resolve_startup_arg_to_url(arg: &str) -> Option<String> {
    let lower = arg.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("aether://")
    {
        return Some(arg.to_string());
    }
    let path = Path::new(arg);
    if path.is_file() {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(
            ext.as_str(),
            "htm" | "html" | "shtml" | "xhtml" | "pdf" | "webp" | "svg" | "txt"
        ) {
            let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            if let Ok(u) = url::Url::from_file_path(&abs) {
                return Some(u.to_string());
            }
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
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{Interface, HSTRING, PCWSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW,
        RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ,
        KEY_WRITE, REG_DWORD, REG_SZ,
    };
    use windows::Win32::UI::Shell::{
        IShellLinkW, SHChangeNotify, ShellExecuteW, ShellLink, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, SW_SHOWNORMAL,
    };

    fn to_wide_null(s: &str) -> Vec<u16> {
        let mut w: Vec<u16> = OsStr::new(s).encode_wide().collect();
        w.push(0);
        w
    }

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    struct RegKeyGuard(HKEY);
    impl Drop for RegKeyGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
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
        unsafe {
            let _ = MessageBoxW(None, &m, &t, flags);
        }
    }

    fn reg_create_key(subkey: &str) -> Result<RegKeyGuard, String> {
        let wide = to_wide_null(subkey);
        let mut hkey = HKEY::default();
        let status = unsafe { RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr()), &mut hkey) };
        if status.is_err() {
            return Err(format!("RegCreateKeyW({subkey}) failed: {status:?}"));
        }
        Ok(RegKeyGuard(hkey))
    }

    fn reg_set_sz(subkey: &str, name: Option<&str>, value: &str) -> Result<(), String> {
        let key = reg_create_key(subkey)?;
        let val_w = to_wide_null(value);
        let bytes = unsafe {
            std::slice::from_raw_parts(val_w.as_ptr().cast::<u8>(), val_w.len() * 2)
        };
        let name_w = name.map(to_wide_null);
        let name_pcw = name_w
            .as_ref()
            .map(|w| PCWSTR(w.as_ptr()))
            .unwrap_or(PCWSTR::null());
        let status = unsafe { RegSetValueExW(key.0, name_pcw, Some(0), REG_SZ, Some(bytes)) };
        if status.is_err() {
            return Err(format!("RegSetValueExW({subkey}) failed: {status:?}"));
        }
        Ok(())
    }

    fn reg_set_dword(subkey: &str, name: &str, value: u32) -> Result<(), String> {
        let key = reg_create_key(subkey)?;
        let name_w = to_wide_null(name);
        let bytes = value.to_le_bytes();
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
            return Err(format!("RegSetValueExW({subkey}\\{name}) failed: {status:?}"));
        }
        Ok(())
    }

    fn reg_value_exists(root: HKEY, subkey: &str, name: Option<&str>) -> bool {
        let sub_w = to_wide_null(subkey);
        let mut hkey = HKEY::default();
        let status =
            unsafe { RegOpenKeyExW(root, PCWSTR(sub_w.as_ptr()), Some(0), KEY_READ, &mut hkey) };
        if status.is_err() {
            return false;
        }
        let _guard = RegKeyGuard(hkey);
        let name_w = name.map(to_wide_null);
        let name_pcw = name_w
            .as_ref()
            .map(|w| PCWSTR(w.as_ptr()))
            .unwrap_or(PCWSTR::null());
        let query = unsafe { RegQueryValueExW(hkey, name_pcw, None, None, None, None) };
        query.is_ok()
    }

    fn reg_delete_tree(subkey: &str) {
        let sub_w = to_wide_null(subkey);
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(sub_w.as_ptr()));
        }
    }

    fn reg_delete_value(subkey: &str, name: &str) {
        let sub_w = to_wide_null(subkey);
        let mut hkey = HKEY::default();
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
            let name_w = to_wide_null(name);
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
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let _com_guard = ComGuard(hr.is_ok());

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

    pub fn register_windows_integration(
        exe_path: &Path,
        install_dir: &Path,
    ) -> Result<(), String> {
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
        reg_set_sz(UNINSTALL_REG_SUBKEY, Some("UninstallString"), &uninstall_cmd)?;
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

        reg_set_sz(CAPABILITIES_REG_SUBKEY, Some("ApplicationName"), APP_DISPLAY_NAME)?;
        reg_set_sz(
            CAPABILITIES_REG_SUBKEY,
            Some("ApplicationDescription"),
            APP_DESCRIPTION,
        )?;
        reg_set_sz(CAPABILITIES_REG_SUBKEY, Some("ApplicationIcon"), &icon_loc)?;

        let url_assoc = format!(r"{CAPABILITIES_REG_SUBKEY}\URLAssociations");
        reg_set_sz(&url_assoc, Some("http"), PROG_ID_NAME)?;
        reg_set_sz(&url_assoc, Some("https"), PROG_ID_NAME)?;

        let file_assoc = format!(r"{CAPABILITIES_REG_SUBKEY}\FileAssociations");
        for ext in [".htm", ".html", ".shtml", ".xhtml", ".webp", ".pdf"] {
            reg_set_sz(&file_assoc, Some(ext), PROG_ID_NAME)?;
        }

        reg_set_sz(PROG_ID_SUBKEY, None, "Aether HTML Document")?;
        reg_set_sz(&format!(r"{PROG_ID_SUBKEY}\DefaultIcon"), None, &icon_loc)?;
        reg_set_sz(
            &format!(r"{PROG_ID_SUBKEY}\shell\open\command"),
            None,
            &open_url_cmd,
        )?;

        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
        Ok(())
    }

    pub fn unregister_windows_integration() {
        reg_delete_tree(UNINSTALL_REG_SUBKEY);
        reg_delete_tree(APP_PATHS_REG_SUBKEY);
        reg_delete_value(REGISTERED_APPS_REG_SUBKEY, APP_DISPLAY_NAME);
        reg_delete_tree(START_MENU_INTERNET_SUBKEY);
        reg_delete_tree(PROG_ID_SUBKEY);
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
    }

    pub fn is_registered_in_registry() -> bool {
        let has_uninstall = reg_value_exists(HKEY_CURRENT_USER, UNINSTALL_REG_SUBKEY, Some("DisplayName"))
            || reg_value_exists(HKEY_CURRENT_USER, INNO_UNINSTALL_REG_SUBKEY, Some("DisplayName"))
            || reg_value_exists(HKEY_LOCAL_MACHINE, UNINSTALL_REG_SUBKEY, Some("DisplayName"))
            || reg_value_exists(HKEY_LOCAL_MACHINE, INNO_UNINSTALL_REG_SUBKEY, Some("DisplayName"));
        let has_registered_app =
            reg_value_exists(HKEY_CURRENT_USER, REGISTERED_APPS_REG_SUBKEY, Some(APP_DISPLAY_NAME))
                || reg_value_exists(HKEY_LOCAL_MACHINE, REGISTERED_APPS_REG_SUBKEY, Some(APP_DISPLAY_NAME));
        has_uninstall && has_registered_app
    }

    pub fn open_default_apps() -> Result<(), String> {
        let op = HSTRING::from("open");
        let target = HSTRING::from("ms-settings:defaultapps");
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
        let dir_str = dir.to_string_lossy().replace('"', "");
        let cmd_arg = format!("timeout /T 1 /NOBREAK > nul & rmdir /S /Q \"{dir_str}\"");
        let _ = std::process::Command::new("cmd.exe")
            .args(["/C", &cmd_arg])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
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
            let temp_exe = install_dir.join(format!("{EXE_NAME}.tmp"));
            std::fs::copy(&current_exe, &temp_exe)
                .map_err(|e| format!("Failed to copy executable to install folder: {e}"))?;
            if let Err(rename_err) = std::fs::rename(&temp_exe, &target_exe) {
                let _ = std::fs::remove_file(&temp_exe);
                std::fs::copy(&current_exe, &target_exe).map_err(|copy_err| {
                    format!(
                        "Failed to stage executable ({rename_err}; retry failed: {copy_err}). Close running Aether Browser instances and retry."
                    )
                })?;
            }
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
        } => Some(StartupLaunchOptions {
            startup_urls,
            new_window,
        }),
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
            }
        );
        assert_eq!(
            parse_cli_args(["aether-browser.exe", "--new-window", "https://rust-lang.org"]),
            CliAction::RunNormal {
                startup_urls: vec!["https://rust-lang.org".to_string()],
                new_window: true,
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
}
