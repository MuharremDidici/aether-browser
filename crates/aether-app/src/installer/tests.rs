use super::paths::{
    build_staged_cleanup_dir_cmd_args, has_unsafe_cmd_chars, replace_installed_exe,
};
use super::{
    command_points_to_exe, copy_sibling_webview2_loader_if_present, install_location_matches,
    is_staged_temp_cleanup_helper, parse_cli_args, resolve_startup_arg_to_url, CliAction,
    CliLaunchOverrides, APP_PATHS_REG_SUBKEY, CAPABILITIES_REG_SUBKEY, PROG_ID_NAME, PROG_ID_PDF_NAME,
    PROG_ID_WEBP_NAME, START_MENU_INTERNET_SUBKEY, UNINSTALL_REG_SUBKEY,
};
use std::path::{Path, PathBuf};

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
            overrides: CliLaunchOverrides::default(),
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
            overrides: CliLaunchOverrides::default(),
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
            overrides: CliLaunchOverrides::default(),
        }
    );
    assert_eq!(
        parse_cli_args(["aether-browser.exe", "--data-dir=C:\\Temp\\aether-smoke-eq"]),
        CliAction::RunNormal {
            startup_urls: Vec::new(),
            new_window: false,
            data_dir: Some(PathBuf::from("C:\\Temp\\aether-smoke-eq")),
            overrides: CliLaunchOverrides::default(),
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
            overrides: CliLaunchOverrides::default(),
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
            overrides: CliLaunchOverrides::default(),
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
