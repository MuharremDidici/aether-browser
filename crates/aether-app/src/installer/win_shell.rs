use super::paths::{
    build_staged_cleanup_dir_cmd_args, copy_sibling_webview2_loader_if_present,
    default_install_dir, is_staged_temp_cleanup_helper, paths_equal_ci, resolve_system_cmd_exe,
};
use std::path::Path;
use windows::core::{Interface, HSTRING, PCWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellExecuteW, ShellLink};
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

pub(super) fn show_info_box(title: &str, message: &str, is_error: bool) {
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

pub(super) fn create_shortcut(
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

pub(super) fn open_default_apps() -> Result<(), String> {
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

pub(super) fn schedule_self_dir_cleanup(dir: &Path) {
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
    copy_sibling_webview2_loader_if_present(&cur_exe, &stage_dir);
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

pub(super) fn run_native_self_dir_cleanup(pid: u32, dir: &Path) {
    use std::os::windows::process::CommandExt;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if !paths_equal_ci(dir, &default_install_dir()) {
        return;
    }
    let Ok(cur_exe) = std::env::current_exe() else {
        return;
    };
    if !is_staged_temp_cleanup_helper(&cur_exe, &std::env::temp_dir()) {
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
    if let Some(raw_cmd_args) = build_staged_cleanup_dir_cmd_args(&cur_exe) {
        let cmd_exe = resolve_system_cmd_exe();
        let _ = std::process::Command::new(cmd_exe)
            .raw_arg(raw_cmd_args)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}
