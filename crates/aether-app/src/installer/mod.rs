//! Native Windows per-user installer, Start Menu / Desktop shortcut generator,
//! Windows Registry registration (Uninstall, App Paths, Default Web Browser),
//! and CLI startup argument dispatcher for Aether Browser.

mod cli;
mod install_ops;
mod paths;
#[cfg(target_os = "windows")]
mod win_reg;
#[cfg(target_os = "windows")]
mod win_shell;

#[cfg(test)]
mod tests;

pub use cli::{handle_cli_action_if_needed, resolve_startup_arg_to_url, CliLaunchOverrides};
#[cfg(test)]
pub use cli::{parse_cli_args, CliAction};
pub use install_ops::{get_install_status, install_app, open_windows_default_apps_settings};
pub use paths::installed_exe_path;
#[cfg(test)]
pub(crate) use paths::{
    command_points_to_exe, copy_sibling_webview2_loader_if_present, install_location_matches,
    is_staged_temp_cleanup_helper,
};

pub(super) const APP_DISPLAY_NAME: &str = "Aether Browser";
pub(super) const APP_PUBLISHER: &str = "Aether Browser Team";
pub(super) const APP_DESCRIPTION: &str =
    "Ultra-low CPU/GPU, privacy-first native Rust desktop web browser";
pub(super) const EXE_NAME: &str = "aether-browser.exe";
pub(super) const ICON_NAME: &str = "aether-icon.ico";

pub(super) const UNINSTALL_REG_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\AetherBrowser";
pub(super) const INNO_UNINSTALL_REG_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{8E9F4A17-B3A5-4F3C-9F3E-6B1D0A5E2110}_is1";
pub(super) const APP_PATHS_REG_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\App Paths\aether-browser.exe";
pub(super) const REGISTERED_APPS_REG_SUBKEY: &str = r"Software\RegisteredApplications";
pub(super) const START_MENU_INTERNET_SUBKEY: &str =
    r"Software\Clients\StartMenuInternet\AetherBrowser";
pub(super) const CAPABILITIES_REG_SUBKEY: &str =
    r"Software\Clients\StartMenuInternet\AetherBrowser\Capabilities";
pub(super) const PROG_ID_SUBKEY: &str = r"Software\Classes\AetherHTML";
pub(super) const PROG_ID_NAME: &str = "AetherHTML";
pub(super) const PROG_ID_PDF_SUBKEY: &str = r"Software\Classes\AetherPDF";
pub(super) const PROG_ID_PDF_NAME: &str = "AetherPDF";
pub(super) const PROG_ID_WEBP_SUBKEY: &str = r"Software\Classes\AetherWEBP";
pub(super) const PROG_ID_WEBP_NAME: &str = "AetherWEBP";
