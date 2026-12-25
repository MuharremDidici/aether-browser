use super::install_ops::{install_app, uninstall_app};
#[cfg(target_os = "windows")]
use super::win_reg::register_windows_integration;
#[cfg(target_os = "windows")]
use super::win_shell::{run_native_self_dir_cleanup, show_info_box};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliLaunchOverrides {
    pub profile_id: String,
    pub user_data_dir: Option<PathBuf>,
    pub app_url: Option<String>,
    pub pwa_id: Option<String>,
    pub workspace_id: Option<String>,
}

impl Default for CliLaunchOverrides {
    fn default() -> Self {
        Self {
            profile_id: "default".to_string(),
            user_data_dir: None,
            app_url: None,
            pwa_id: None,
            workspace_id: None,
        }
    }
}

fn sanitize_cli_launch_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || trimmed.starts_with('-') {
        return None;
    }
    trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .then(|| trimmed.to_string())
}

fn validate_cli_app_url(raw: &str) -> Option<String> {
    aether_core::pwa::validate_public_pwa_url(raw)
        .ok()
        .map(|u| u.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupLaunchOptions {
    pub startup_urls: Vec<String>,
    pub new_window: bool,
    pub data_dir: Option<PathBuf>,
    pub overrides: CliLaunchOverrides,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliAction {
    RunNormal {
        startup_urls: Vec<String>,
        new_window: bool,
        data_dir: Option<PathBuf>,
        overrides: CliLaunchOverrides,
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
    let mut overrides = CliLaunchOverrides::default();
    let mut pid: u32 = 0;
    let mut target_exe: Option<PathBuf> = None;
    let mut staged_exe: Option<PathBuf> = None;
    let mut sha256: Option<String> = None;
    let mut new_version: Option<String> = None;
    let mut elevated = false;
    let mut cleanup_dir: Option<PathBuf> = None;
    let mut startup_urls = Vec::new();

    let mut end_of_options = false;
    let mut i = 0usize;
    while i < raw_vec.len() {
        let arg = raw_vec[i].as_str();
        if arg.is_empty() {
            i += 1;
            continue;
        }
        if !end_of_options && arg == "--" {
            end_of_options = true;
            i += 1;
            continue;
        }
        if end_of_options {
            if let Some(url) = resolve_startup_arg_to_url(arg) {
                startup_urls.push(url);
            }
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
            "--profile" => {
                if let Some(val) = take_flag_value(&raw_vec, &mut i) {
                    overrides.profile_id = crate::app_runtime::sanitize_profile_id(&val);
                }
            }
            "--user-data-dir" => {
                if let Some(val) = take_flag_value(&raw_vec, &mut i) {
                    overrides.user_data_dir = Some(PathBuf::from(val));
                }
            }
            "--app" => {
                if let Some(val) = take_flag_value(&raw_vec, &mut i) {
                    overrides.app_url = validate_cli_app_url(&val);
                }
            }
            "--pwa" => {
                if let Some(val) = take_flag_value(&raw_vec, &mut i) {
                    overrides.pwa_id = sanitize_cli_launch_id(&val);
                }
            }
            "--workspace" => {
                if let Some(val) = take_flag_value(&raw_vec, &mut i) {
                    overrides.workspace_id = sanitize_cli_launch_id(&val);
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
            _ if lower.starts_with("--profile=") => {
                if let Some((_, val)) = arg.split_once('=') {
                    let trimmed = val.trim();
                    if !trimmed.is_empty() {
                        overrides.profile_id = crate::app_runtime::sanitize_profile_id(trimmed);
                    }
                }
            }
            _ if lower.starts_with("--user-data-dir=") => {
                if let Some((_, val)) = arg.split_once('=') {
                    let trimmed = val.trim();
                    if !trimmed.is_empty() && !trimmed.starts_with("--") {
                        overrides.user_data_dir = Some(PathBuf::from(trimmed));
                    }
                }
            }
            _ if lower.starts_with("--app=") => {
                if let Some((_, val)) = arg.split_once('=') {
                    let trimmed = val.trim();
                    if !trimmed.is_empty() && !trimmed.starts_with("--") {
                        overrides.app_url = validate_cli_app_url(trimmed);
                    }
                }
            }
            _ if lower.starts_with("--pwa=") => {
                if let Some((_, val)) = arg.split_once('=') {
                    let trimmed = val.trim();
                    if !trimmed.is_empty() {
                        overrides.pwa_id = sanitize_cli_launch_id(trimmed);
                    }
                }
            }
            _ if lower.starts_with("--workspace=") => {
                if let Some((_, val)) = arg.split_once('=') {
                    let trimmed = val.trim();
                    if !trimmed.is_empty() {
                        overrides.workspace_id = sanitize_cli_launch_id(trimmed);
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
            overrides,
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
        "htm" | "html" | "shtml" | "xhtml" | "pdf" | "png" | "jpg" | "jpeg" | "webp" | "txt"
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

/// Processes CLI installer flags (`--install`, `--uninstall`, `--register-browser`, `--new-window`)
/// before starting the GUI. Returns `Some(StartupLaunchOptions)` if normal browser startup should proceed.
pub fn handle_cli_action_if_needed() -> Option<StartupLaunchOptions> {
    match parse_cli_args(std::env::args()) {
        CliAction::RunNormal {
            startup_urls,
            new_window,
            data_dir,
            overrides,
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
                overrides,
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
                        show_info_box(
                            "Aether Browser Installation Complete",
                            &format!(
                                "Aether Browser has been installed on Windows:\n{}\n\n\
                                 • Added to Start Menu and Windows Search\n\
                                 • Registered in Installed Apps (Uninstall)\n\
                                 • Available as a Default Web Browser",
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
                        show_info_box("Aether Browser Install Error", &e, true);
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
                        show_info_box(
                            "Aether Browser Uninstalled",
                            "Aether Browser shortcuts and Windows registry entries have been removed.\n\
                             (Your profile and bookmark data remain preserved in AppData.)",
                            false,
                        );
                    }
                }
                Err(e) => {
                    if !silent {
                        #[cfg(target_os = "windows")]
                        show_info_box("Aether Browser Uninstall Error", &e, true);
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
                    let _ = register_windows_integration(&exe, dir);
                }
            }
            None
        }
        CliAction::ApplyUpdate(args) => {
            if let Err(err) = crate::updater::run_native_apply_update(&args) {
                #[cfg(target_os = "windows")]
                show_info_box("Aether Browser Update Error", &err, true);
                #[cfg(not(target_os = "windows"))]
                eprintln!("Update error: {err}");
            }
            None
        }
        CliAction::CleanupInstallDir { pid, dir } => {
            #[cfg(target_os = "windows")]
            run_native_self_dir_cleanup(pid, &dir);
            #[cfg(not(target_os = "windows"))]
            let _ = (pid, dir);
            None
        }
    }
}
