use super::paths::{
    command_points_to_exe, default_install_dir, install_location_matches, installed_exe_path,
};
use super::{
    APP_DESCRIPTION, APP_DISPLAY_NAME, APP_PATHS_REG_SUBKEY, APP_PUBLISHER,
    CAPABILITIES_REG_SUBKEY, INNO_UNINSTALL_REG_SUBKEY, PROG_ID_NAME, PROG_ID_PDF_NAME,
    PROG_ID_PDF_SUBKEY, PROG_ID_SUBKEY, PROG_ID_WEBP_NAME, PROG_ID_WEBP_SUBKEY,
    REGISTERED_APPS_REG_SUBKEY, START_MENU_INTERNET_SUBKEY, UNINSTALL_REG_SUBKEY,
};
use crate::limiter::to_wide_str;
use aether_core::models::APP_VERSION;
use std::path::Path;
use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_DWORD,
    REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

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
    let bytes = unsafe { std::slice::from_raw_parts(val_w.as_ptr().cast::<u8>(), val_w.len() * 2) };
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

pub(super) fn register_windows_integration(
    exe_path: &Path,
    install_dir: &Path,
) -> Result<(), String> {
    let exe_str = exe_path.to_string_lossy().to_string();
    let dir_str = install_dir.to_string_lossy().to_string();
    let icon_loc = format!("{exe_str},0");
    let open_cmd = format!("\"{exe_str}\"");
    let open_url_cmd = format!("\"{exe_str}\" -- \"%1\"");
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

pub(super) fn unregister_windows_integration() {
    let expected_dir = default_install_dir();
    let expected_exe = installed_exe_path();
    let mut removed_any = false;

    let uninstall_loc = reg_read_sz(
        HKEY_CURRENT_USER,
        UNINSTALL_REG_SUBKEY,
        Some("InstallLocation"),
    );
    if install_location_matches(uninstall_loc.as_deref(), &expected_dir) {
        reg_delete_tree(UNINSTALL_REG_SUBKEY);
        removed_any = true;
    }

    let app_path_exe = reg_read_sz(HKEY_CURRENT_USER, APP_PATHS_REG_SUBKEY, None);
    let app_path_dir = reg_read_sz(HKEY_CURRENT_USER, APP_PATHS_REG_SUBKEY, Some("Path"));
    if command_points_to_exe(app_path_exe.as_deref().unwrap_or(""), &expected_exe)
        || install_location_matches(app_path_dir.as_deref(), &expected_dir)
    {
        reg_delete_tree(APP_PATHS_REG_SUBKEY);
        removed_any = true;
    }

    let start_cmd = reg_read_sz(
        HKEY_CURRENT_USER,
        &format!(r"{START_MENU_INTERNET_SUBKEY}\shell\open\command"),
        None,
    );
    if command_points_to_exe(start_cmd.as_deref().unwrap_or(""), &expected_exe) {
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
        if command_points_to_exe(prog_cmd.as_deref().unwrap_or(""), &expected_exe) {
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

pub(super) fn is_registered_in_registry() -> bool {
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
