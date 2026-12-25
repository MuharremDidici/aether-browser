use super::{APP_DISPLAY_NAME, EXE_NAME};
use std::path::{Path, PathBuf};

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

pub(super) fn program_files_installed_exe_path() -> Option<PathBuf> {
    std::env::var_os("ProgramFiles")
        .or_else(|| std::env::var_os("PROGRAMFILES"))
        .map(PathBuf::from)
        .map(|base| base.join(APP_DISPLAY_NAME).join(EXE_NAME))
}

pub(super) fn start_menu_shortcut_path() -> Option<PathBuf> {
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

pub(super) fn all_users_start_menu_shortcut_path() -> Option<PathBuf> {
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

pub(super) fn desktop_shortcut_path() -> Option<PathBuf> {
    dirs::desktop_dir()
        .or_else(|| std::env::var_os("USERPROFILE").map(|u| PathBuf::from(u).join("Desktop")))
        .map(|d| d.join(format!("{APP_DISPLAY_NAME}.lnk")))
}

pub(super) fn paths_equal_ci(a: &Path, b: &Path) -> bool {
    let a_canon = std::fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let b_canon = std::fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    a_canon
        .to_string_lossy()
        .eq_ignore_ascii_case(&b_canon.to_string_lossy())
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn resolve_system_cmd_exe() -> PathBuf {
    let sys_root = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    sys_root.join("System32").join("cmd.exe")
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn has_unsafe_cmd_chars(s: &str) -> bool {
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
pub(super) fn build_staged_cleanup_dir_cmd_args(self_exe: &Path) -> Option<String> {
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
            if let Err(err) = std::fs::copy(&src_dll, &dst_dll) {
                eprintln!(
                    "[aether-installer] warning: failed copying WebView2Loader.dll to {}: {err}",
                    dst_dll.display()
                );
            }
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
pub(super) fn replace_installed_exe(source_exe: &Path, target_exe: &Path) -> Result<(), String> {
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

    if old_exe.exists() {
        if let Err(err) = std::fs::remove_file(&old_exe) {
            eprintln!(
                "[aether-installer] warning: failed removing stale {}: {err}",
                old_exe.display()
            );
        }
    }
    let moved_existing = if target_exe.exists() {
        std::fs::rename(target_exe, &old_exe).is_ok()
    } else {
        false
    };

    if let Err(rename_err) = std::fs::rename(&temp_exe, target_exe) {
        if moved_existing {
            if let Err(restore_err) = std::fs::rename(&old_exe, target_exe) {
                eprintln!(
                    "[aether-installer] warning: failed restoring {}: {restore_err}",
                    target_exe.display()
                );
            }
        }
        if let Err(rm_err) = std::fs::remove_file(&temp_exe) {
            eprintln!(
                "[aether-installer] warning: failed removing temp {}: {rm_err}",
                temp_exe.display()
            );
        }
        std::fs::copy(source_exe, target_exe).map_err(|copy_err| {
            format!(
                "Failed to stage executable ({rename_err}; retry failed: {copy_err}). Close running Aether Browser instances and retry."
            )
        })?;
    }
    if old_exe.exists() {
        if let Err(err) = std::fs::remove_file(&old_exe) {
            eprintln!(
                "[aether-installer] warning: failed removing backup {}: {err}",
                old_exe.display()
            );
        }
    }
    Ok(())
}
