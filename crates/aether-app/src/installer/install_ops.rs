use super::paths::{
    all_users_start_menu_shortcut_path, desktop_shortcut_path, installed_exe_path, paths_equal_ci,
    program_files_installed_exe_path, start_menu_shortcut_path,
};
#[cfg(target_os = "windows")]
use super::paths::{
    copy_sibling_webview2_loader_if_present, default_install_dir, replace_installed_exe,
};
#[cfg(target_os = "windows")]
use super::win_reg::{
    is_registered_in_registry, register_windows_integration, unregister_windows_integration,
};
#[cfg(target_os = "windows")]
use super::win_shell::{create_shortcut, open_default_apps, schedule_self_dir_cleanup};
#[cfg(target_os = "windows")]
use super::{APP_DESCRIPTION, EXE_NAME, ICON_NAME};
use serde::{Deserialize, Serialize};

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
    let is_registered_browser = is_registered_in_registry();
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
        const ICON_BYTES: &[u8] = include_bytes!("../../../../assets/aether-icon.ico");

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
        if let Err(err) = std::fs::write(&icon_path, ICON_BYTES) {
            eprintln!(
                "[aether] failed to write installer icon {}: {err}",
                icon_path.display()
            );
        }

        if let Some(start_lnk) = start_menu_shortcut_path() {
            create_shortcut(&start_lnk, &target_exe, &install_dir, APP_DESCRIPTION)?;
        }
        if desktop_shortcut {
            if let Some(desk_lnk) = desktop_shortcut_path() {
                create_shortcut(&desk_lnk, &target_exe, &install_dir, APP_DESCRIPTION)?;
            }
        }

        register_windows_integration(&target_exe, &install_dir)?;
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
            if start_lnk.exists() {
                if let Err(err) = std::fs::remove_file(&start_lnk) {
                    eprintln!(
                        "[aether-installer] warning: failed removing start menu shortcut {}: {err}",
                        start_lnk.display()
                    );
                }
            }
        }
        if let Some(desk_lnk) = desktop_shortcut_path() {
            if desk_lnk.exists() {
                if let Err(err) = std::fs::remove_file(&desk_lnk) {
                    eprintln!(
                        "[aether-installer] warning: failed removing desktop shortcut {}: {err}",
                        desk_lnk.display()
                    );
                }
            }
        }
        unregister_windows_integration();

        let install_dir = default_install_dir();
        if install_dir.is_dir() {
            let target_exe = install_dir.join(EXE_NAME);
            let running_installed = std::env::current_exe()
                .map(|cur| paths_equal_ci(&cur, &target_exe))
                .unwrap_or(false);
            if running_installed {
                schedule_self_dir_cleanup(&install_dir);
            } else if let Err(err) = std::fs::remove_dir_all(&install_dir) {
                eprintln!(
                    "[aether-installer] warning: failed removing install dir {}: {err}",
                    install_dir.display()
                );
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
        open_default_apps()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Windows Default Apps is only supported on Windows".to_string())
    }
}
