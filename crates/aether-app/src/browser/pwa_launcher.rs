//! Native OS shortcut creation, removal, and standalone window launching for installed PWAs.

use aether_core::pwa::{validate_public_pwa_url, InstalledWebApp};
use std::path::{Path, PathBuf};
use std::process::Command;

const MAX_SHORTCUT_NAME_LEN: usize = 64;
const MAX_CLI_TOKEN_LEN: usize = 128;
const DEFAULT_SHORTCUT_NAME: &str = "Aether Web App";
const WINDOWS_APPS_DIR_NAME: &str = "Aether Apps";
#[cfg(not(target_os = "windows"))]
const UNIX_APPS_DIR_NAME: &str = "aether-apps";

/// Sanitizes an installed web app display name into a safe OS shortcut filename stem
/// (without extension), blocking traversal, forbidden characters, control chars,
/// trailing dots/spaces, and Windows reserved device names.
pub(super) fn sanitize_shortcut_filename(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len().min(MAX_SHORTCUT_NAME_LEN));
    let mut last_was_space = false;
    for ch in raw.chars() {
        if ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
            if !last_was_space && !cleaned.is_empty() {
                cleaned.push(' ');
                last_was_space = true;
            }
            continue;
        }
        if ch.is_whitespace() {
            if !last_was_space && !cleaned.is_empty() {
                cleaned.push(' ');
                last_was_space = true;
            }
            continue;
        }
        cleaned.push(ch);
        last_was_space = false;
    }

    let trimmed = cleaned
        .trim_matches(|c: char| c.is_whitespace() || c == '.')
        .chars()
        .take(MAX_SHORTCUT_NAME_LEN)
        .collect::<String>()
        .trim_matches(|c: char| c.is_whitespace() || c == '.')
        .to_string();

    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return DEFAULT_SHORTCUT_NAME.to_string();
    }

    let stem_upper = trimmed
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    let is_reserved_win_name = matches!(
        stem_upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if is_reserved_win_name {
        format!("_{trimmed}")
    } else {
        trimmed
    }
}

/// Validates a CLI identifier (`app_id` or `workspace_id`) against flag injection and whitespace.
pub(super) fn sanitize_cli_token(raw: &str, max_len: usize) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > max_len {
        return Err("PWA CLI identifier is empty or exceeds maximum length".to_string());
    }
    if trimmed.starts_with('-') {
        return Err("PWA CLI identifier must not start with '-'".to_string());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err("PWA CLI identifier contains invalid characters".to_string());
    }
    Ok(trimmed.to_string())
}

/// Builds strictly validated standalone launch arguments for an installed PWA:
/// `["--pwa=<app_id>", "--app=<start_url>", "--workspace=<workspace_id>"]`.
pub(super) fn build_pwa_launch_args(app: &InstalledWebApp) -> Result<Vec<String>, String> {
    let app_id = sanitize_cli_token(&app.app_id, MAX_CLI_TOKEN_LEN)?;
    let start_url = validate_public_pwa_url(&app.start_url)?;
    let workspace_id = sanitize_cli_token(&app.workspace_id, MAX_CLI_TOKEN_LEN)?;
    Ok(vec![
        format!("--pwa={app_id}"),
        format!("--app={start_url}"),
        format!("--workspace={workspace_id}"),
    ])
}

/// Quotes a single argument according to Windows `CommandLineToArgvW` rules.
#[cfg_attr(not(any(test, target_os = "windows")), allow(dead_code))]
fn quote_windows_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| matches!(c, ' ' | '\t' | '"')) {
        return arg.to_string();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                backslashes = 0;
                out.push(ch);
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

/// Joins CLI args into a single `CommandLineToArgvW`-safe string for `IShellLinkW::SetArguments`.
#[cfg_attr(not(any(test, target_os = "windows")), allow(dead_code))]
pub(super) fn format_windows_shortcut_args(args: &[String]) -> String {
    args.iter()
        .map(|a| quote_windows_arg(a))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg_attr(all(target_os = "windows", not(test)), allow(dead_code))]
fn escape_desktop_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_control() {
            continue;
        }
        if ch == '\\' {
            out.push_str("\\\\");
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg_attr(all(target_os = "windows", not(test)), allow(dead_code))]
fn escape_desktop_exec_arg(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        if ch.is_control() {
            continue;
        }
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '$' => out.push_str("\\$"),
            '`' => out.push_str("\\`"),
            '%' => out.push_str("%%"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// Formats a freedesktop.org `.desktop` entry for non-Windows PWA shortcuts.
#[cfg_attr(all(target_os = "windows", not(test)), allow(dead_code))]
pub(super) fn format_desktop_entry(
    app: &InstalledWebApp,
    exe_path: &Path,
    args: &[String],
) -> Result<String, String> {
    let app_id = sanitize_cli_token(&app.app_id, MAX_CLI_TOKEN_LEN)?;
    let exe_str = exe_path
        .to_str()
        .ok_or_else(|| "Executable path is not valid UTF-8".to_string())?;
    let name = escape_desktop_string(app.short_name.as_deref().unwrap_or(&app.name));
    let safe_name = if name.trim().is_empty() {
        DEFAULT_SHORTCUT_NAME.to_string()
    } else {
        name.trim().to_string()
    };
    let mut exec_parts = Vec::with_capacity(args.len() + 1);
    exec_parts.push(escape_desktop_exec_arg(exe_str));
    for arg in args {
        exec_parts.push(escape_desktop_exec_arg(arg));
    }
    let exec_line = exec_parts.join(" ");
    let icon_line = escape_desktop_exec_arg(exe_str);
    Ok(format!(
        "[Desktop Entry]\n\
         Version=1.0\n\
         Type=Application\n\
         Name={safe_name}\n\
         Comment=Aether Browser Web App\n\
         Exec={exec_line}\n\
         Icon={icon_line}\n\
         Terminal=false\n\
         Categories=Network;WebBrowser;\n\
         StartupWMClass=aether-pwa-{app_id}\n"
    ))
}

fn short_app_id_suffix(app_id: &str) -> String {
    let cleaned: String = app_id
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(24)
        .collect();
    if cleaned.is_empty() {
        "unknown".to_string()
    } else {
        cleaned
    }
}

fn pwa_shortcut_filename(app: &InstalledWebApp, ext: &str) -> String {
    let raw = app.short_name.as_deref().unwrap_or(&app.name);
    let stem = sanitize_shortcut_filename(raw);
    let suffix = short_app_id_suffix(&app.app_id);
    format!("{stem} ({suffix}).{ext}")
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn pwa_shortcut_path_in_base(
    base_dir: &Path,
    apps_dir_name: &str,
    app: &InstalledWebApp,
    ext: &str,
) -> PathBuf {
    base_dir
        .join(apps_dir_name)
        .join(pwa_shortcut_filename(app, ext))
}

fn resolve_pwa_shortcut_dir() -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .or_else(dirs::config_dir)
            .ok_or_else(|| "Unable to locate %APPDATA% for PWA Start Menu shortcut".to_string())?;
        Ok(appdata
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join(WINDOWS_APPS_DIR_NAME))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let xdg_data = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(dirs::data_local_dir)
            .ok_or_else(|| "Unable to locate XDG data dir for PWA .desktop entry".to_string())?;
        Ok(xdg_data.join("applications").join(UNIX_APPS_DIR_NAME))
    }
}

fn resolve_pwa_shortcut_path(app: &InstalledWebApp) -> Result<PathBuf, String> {
    let dir = resolve_pwa_shortcut_dir()?;
    #[cfg(target_os = "windows")]
    let filename = pwa_shortcut_filename(app, "lnk");
    #[cfg(not(target_os = "windows"))]
    let filename = pwa_shortcut_filename(app, "desktop");
    Ok(dir.join(filename))
}

#[cfg(target_os = "windows")]
struct ComGuard(bool);

#[cfg(target_os = "windows")]
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Balances the successful `CoInitializeEx` call made on this thread.
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    }
}

#[cfg(target_os = "windows")]
fn create_windows_lnk_shortcut(
    lnk_path: &Path,
    target_exe: &Path,
    args_str: &str,
    description: &str,
) -> Result<(), String> {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    if let Some(parent) = lnk_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create PWA shortcut directory: {e}"))?;
    }
    // SAFETY: Initializes STA COM for `IShellLinkW`; `_com_guard` uninitializes on success.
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

        let args_h = HSTRING::from(args_str);
        shell_link
            .SetArguments(&args_h)
            .map_err(|e| format!("IShellLinkW::SetArguments failed: {e}"))?;

        if let Some(working_dir) = target_exe.parent() {
            let wd_h = HSTRING::from(working_dir.as_os_str());
            shell_link
                .SetWorkingDirectory(&wd_h)
                .map_err(|e| format!("IShellLinkW::SetWorkingDirectory failed: {e}"))?;
        }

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

/// Creates a native OS shortcut for an installed PWA:
/// - Windows: `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Aether Apps\<name>.lnk`
/// - Non-Windows: `$XDG_DATA_HOME/applications/aether-apps/<name>.desktop`
pub fn create_pwa_shortcut(app: &InstalledWebApp) -> Result<PathBuf, String> {
    let args = build_pwa_launch_args(app)?;
    let exe_path =
        std::env::current_exe().map_err(|e| format!("Failed to resolve current_exe: {e}"))?;
    let shortcut_path = resolve_pwa_shortcut_path(app)?;

    #[cfg(target_os = "windows")]
    {
        let args_str = format_windows_shortcut_args(&args);
        let desc = format!("{} (Aether App)", app.name);
        create_windows_lnk_shortcut(&shortcut_path, &exe_path, &args_str, &desc)?;
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Some(parent) = shortcut_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create PWA desktop dir: {e}"))?;
        }
        let content = format_desktop_entry(app, &exe_path, &args)?;
        std::fs::write(&shortcut_path, content)
            .map_err(|e| format!("Failed to write PWA .desktop entry: {e}"))?;
    }

    Ok(shortcut_path)
}

pub(super) fn remove_pwa_shortcut_at(
    expected_dir: &Path,
    shortcut_path: &Path,
) -> Result<(), String> {
    if shortcut_path.parent() != Some(expected_dir) {
        return Err("Refusing to remove shortcut outside the Aether Apps directory".to_string());
    }
    match std::fs::symlink_metadata(shortcut_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err("Refusing to remove non-regular PWA shortcut path".to_string());
            }
            std::fs::remove_file(shortcut_path)
                .map_err(|e| format!("Failed to remove PWA shortcut: {e}"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Failed to inspect PWA shortcut: {e}")),
    }
}

/// Removes the native OS shortcut for an installed PWA if present.
pub fn remove_pwa_shortcut(app: &InstalledWebApp) -> Result<(), String> {
    let expected_dir = resolve_pwa_shortcut_dir()?;
    let shortcut_path = app
        .shortcut_path
        .as_deref()
        .map(PathBuf::from)
        .filter(|p| p.parent() == Some(expected_dir.as_path()))
        .unwrap_or_else(|| {
            resolve_pwa_shortcut_path(app).unwrap_or_else(|_| {
                expected_dir.join(pwa_shortcut_filename(
                    app,
                    if cfg!(target_os = "windows") {
                        "lnk"
                    } else {
                        "desktop"
                    },
                ))
            })
        });
    remove_pwa_shortcut_at(&expected_dir, &shortcut_path)
}

/// Spawns a standalone Aether Browser window for the given installed PWA.
pub fn launch_pwa_window(app: &InstalledWebApp) -> Result<(), String> {
    let args = build_pwa_launch_args(app)?;
    let exe_path =
        std::env::current_exe().map_err(|e| format!("Failed to resolve current_exe: {e}"))?;
    Command::new(exe_path)
        .args(&args)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to launch PWA window: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_core::pwa::DisplayMode;

    fn sample_app(
        name: &str,
        start_url: &str,
        app_id: &str,
        workspace_id: &str,
    ) -> InstalledWebApp {
        InstalledWebApp {
            app_id: app_id.to_string(),
            manifest_url: start_url.to_string(),
            start_url: start_url.to_string(),
            scope: "https://example.com/".to_string(),
            name: name.to_string(),
            short_name: None,
            display: DisplayMode::Standalone,
            window_controls_overlay: false,
            theme_color: None,
            background_color: None,
            icon_url: None,
            icons: Vec::new(),
            workspace_id: workspace_id.to_string(),
            installed_at: 0,
            shortcut_path: None,
        }
    }

    #[test]
    fn sanitize_shortcut_filename_blocks_traversal_forbidden_and_reserved_names() {
        assert_eq!(sanitize_shortcut_filename("Linear"), "Linear");
        assert_eq!(
            sanitize_shortcut_filename("  ../evil:app<>\"/\\|?*\n  "),
            "evil app"
        );
        assert_eq!(
            sanitize_shortcut_filename("   ...  "),
            DEFAULT_SHORTCUT_NAME
        );
        assert_eq!(sanitize_shortcut_filename(".."), DEFAULT_SHORTCUT_NAME);
        assert_eq!(sanitize_shortcut_filename("CON"), "_CON");
        assert_eq!(sanitize_shortcut_filename("nul.txt"), "_nul.txt");
        assert_eq!(sanitize_shortcut_filename("com1"), "_com1");
        let long_name = "é".repeat(120);
        let truncated = sanitize_shortcut_filename(&long_name);
        assert_eq!(truncated.chars().count(), MAX_SHORTCUT_NAME_LEN);
    }

    #[test]
    fn sanitize_cli_token_and_build_pwa_launch_args_enforce_safety() {
        assert!(sanitize_cli_token("pwa-0123abcd", 128).is_ok());
        assert!(sanitize_cli_token("ws_work.01", 128).is_ok());
        assert!(sanitize_cli_token("", 128).is_err());
        assert!(sanitize_cli_token("--evil", 128).is_err());
        assert!(sanitize_cli_token("has space", 128).is_err());
        assert!(sanitize_cli_token("a/b", 128).is_err());

        let app = sample_app(
            "Docs",
            "https://example.com/docs",
            "pwa-abcdef0123456789",
            "ws-work",
        );
        assert_eq!(
            build_pwa_launch_args(&app).unwrap(),
            vec![
                "--pwa=pwa-abcdef0123456789",
                "--app=https://example.com/docs",
                "--workspace=ws-work",
            ]
        );

        let ssrf = sample_app("Local", "http://127.0.0.1/admin", "pwa-1", "ws-default");
        assert!(build_pwa_launch_args(&ssrf).is_err());
        let bad_scheme = sample_app("Bad", "javascript:alert(1)", "pwa-1", "ws-default");
        assert!(build_pwa_launch_args(&bad_scheme).is_err());
        let bad_id = sample_app("BadId", "https://example.com/", "--inject", "ws-default");
        assert!(build_pwa_launch_args(&bad_id).is_err());
    }

    #[test]
    fn windows_args_and_desktop_entry_escape_properly() {
        let args = vec![
            "--pwa=pwa-123".to_string(),
            "--app=https://example.com/a b\"c\\".to_string(),
        ];
        assert_eq!(
            format_windows_shortcut_args(&args),
            "--pwa=pwa-123 \"--app=https://example.com/a b\\\"c\\\\\""
        );

        let app = sample_app(
            "My $App\n100%",
            "https://example.com/app",
            "pwa-123",
            "ws-work",
        );
        let entry = format_desktop_entry(
            &app,
            Path::new("/opt/aether/aether browser"),
            &[
                "--pwa=pwa-123".to_string(),
                "--app=https://example.com/a%20b$x".to_string(),
            ],
        )
        .unwrap();
        assert!(entry.contains("[Desktop Entry]"));
        assert!(entry.contains("Type=Application"));
        assert!(entry.contains("Name=My $App100%"));
        assert!(entry.contains("Exec=\"/opt/aether/aether browser\" \"--pwa=pwa-123\" \"--app=https://example.com/a%%20b\\$x\""));
        assert!(entry.contains("StartupWMClass=aether-pwa-pwa-123"));
    }

    #[test]
    fn shortcut_path_and_remove_enforce_directory_boundary() {
        let base = std::env::temp_dir().join(format!("aether-pwa-test-{}", uuid::Uuid::new_v4()));
        let apps_dir = base.join(WINDOWS_APPS_DIR_NAME);
        std::fs::create_dir_all(&apps_dir).unwrap();
        let app = sample_app("Linear", "https://linear.app/", "pwa-1", "ws-work");
        let app_clone = sample_app("Linear", "https://evil.example/", "pwa-2", "ws-work");
        let lnk = pwa_shortcut_path_in_base(&base, WINDOWS_APPS_DIR_NAME, &app, "lnk");
        let lnk_clone = pwa_shortcut_path_in_base(&base, WINDOWS_APPS_DIR_NAME, &app_clone, "lnk");
        assert_eq!(lnk.parent(), Some(apps_dir.as_path()));
        assert_eq!(
            lnk.file_name().and_then(|s| s.to_str()),
            Some("Linear (pwa-1).lnk")
        );
        assert_ne!(lnk, lnk_clone);

        std::fs::write(&lnk, b"dummy").unwrap();
        assert!(remove_pwa_shortcut_at(&apps_dir, &lnk).is_ok());
        assert!(!lnk.exists());
        // Removing missing file is a clean no-op
        assert!(remove_pwa_shortcut_at(&apps_dir, &lnk).is_ok());
        // Escaped path is rejected
        assert!(remove_pwa_shortcut_at(&apps_dir, &base.join("outside.lnk")).is_err());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_lnk_shortcut_round_trips_to_disk() {
        let dir = std::env::temp_dir().join(format!("aether-pwa-lnk-{}", uuid::Uuid::new_v4()));
        let lnk_path = dir.join("Test App.lnk");
        let exe = std::env::current_exe().unwrap();
        let app = sample_app(
            "Test App",
            "https://example.com/",
            "pwa-abcdef01",
            "ws-default",
        );
        let args_str = format_windows_shortcut_args(&build_pwa_launch_args(&app).unwrap());
        create_windows_lnk_shortcut(&lnk_path, &exe, &args_str, "Test App (Aether App)").unwrap();
        let meta = std::fs::metadata(&lnk_path).unwrap();
        assert!(meta.len() > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
