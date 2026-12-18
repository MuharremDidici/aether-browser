use crate::events::UserEvent;
#[cfg(test)]
use aether_core::storage::StorageManager;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tao::event_loop::EventLoopProxy;
use tao::window::Icon;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SingleInstanceCommand {
    #[serde(default)]
    pub urls: Vec<String>,
    #[serde(default)]
    pub new_window: bool,
    #[serde(default)]
    pub focus: bool,
}

#[cfg(test)]
pub fn single_instance_pipe_name() -> String {
    single_instance_pipe_name_for_data_dir(None)
}

pub fn single_instance_pipe_name_for_data_dir(custom_data_dir: Option<&Path>) -> String {
    let raw_user = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "default".to_string());
    let sanitized: String = raw_user
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    let suffix = if sanitized.is_empty() {
        "default"
    } else {
        sanitized.as_str()
    };
    if let Some(dir) = custom_data_dir {
        let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let normalized = canon.to_string_lossy().to_ascii_lowercase();
        let digest = Sha256::digest(normalized.as_bytes());
        let tag = format!(
            "{:02x}{:02x}{:02x}{:02x}",
            digest[0], digest[1], digest[2], digest[3]
        );
        format!(r"\\.\pipe\AetherBrowserSingleInstance-{suffix}-{tag}")
    } else {
        format!(r"\\.\pipe\AetherBrowserSingleInstance-{suffix}")
    }
}

#[cfg(target_os = "windows")]
pub fn try_forward_to_running_instance(
    urls: &[String],
    new_window: bool,
    custom_data_dir: Option<&Path>,
) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_PIPE_BUSY, INVALID_HANDLE_VALUE,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FlushFileBuffers, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_WRITE,
        FILE_SHARE_NONE, OPEN_EXISTING, SECURITY_ANONYMOUS, SECURITY_SQOS_PRESENT,
    };
    use windows::Win32::System::Pipes::WaitNamedPipeW;

    let pipe_name = single_instance_pipe_name_for_data_dir(custom_data_dir);
    let pipe_h = HSTRING::from(&pipe_name);
    let cmd = SingleInstanceCommand {
        urls: urls.to_vec(),
        new_window,
        focus: true,
    };
    let Ok(mut payload) = serde_json::to_vec(&cmd) else {
        return false;
    };
    payload.push(b'\n');

    for attempt in 0..3 {
        // SAFETY: `pipe_h` is a null-terminated UTF-16 pipe name passed to Win32 `CreateFileW`.
        let handle = unsafe {
            CreateFileW(
                &pipe_h,
                FILE_GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL | SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
                None,
            )
        };
        match handle {
            Ok(h) if !h.is_invalid() && h != INVALID_HANDLE_VALUE => {
                let mut written = 0u32;
                // SAFETY: `h` is a valid opened named-pipe handle and `payload` stays alive for `WriteFile`.
                let ok = unsafe { WriteFile(h, Some(&payload), Some(&mut written), None) }.is_ok()
                    && written == payload.len() as u32;
                // SAFETY: Flushes and closes the valid pipe handle opened above.
                unsafe {
                    let _ = FlushFileBuffers(h);
                    let _ = CloseHandle(h);
                }
                return ok;
            }
            _ => {
                // SAFETY: Reads the calling thread's last Win32 error code after failed `CreateFileW`.
                let err = unsafe { GetLastError() };
                if err == ERROR_PIPE_BUSY && attempt < 2 {
                    // SAFETY: `pipe_h` is a valid null-terminated UTF-16 named-pipe path.
                    unsafe {
                        let _ = WaitNamedPipeW(&pipe_h, 150);
                    }
                    continue;
                }
                return false;
            }
        }
    }
    false
}

#[cfg(not(target_os = "windows"))]
pub fn try_forward_to_running_instance(
    _urls: &[String],
    _new_window: bool,
    _custom_data_dir: Option<&Path>,
) -> bool {
    false
}

/// Validates incoming single-instance launch URLs via `resolve_startup_arg_to_url`,
/// discarding disallowed schemes, control characters, and malformed URLs.
pub fn sanitize_single_instance_urls(raw_urls: Vec<String>) -> Vec<String> {
    raw_urls
        .into_iter()
        .filter_map(|raw| {
            if raw.chars().any(|c| c.is_control()) {
                return None;
            }
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return None;
            }
            let resolved = crate::installer::resolve_startup_arg_to_url(trimmed)?;
            if resolved.chars().any(|c| c.is_control()) {
                return None;
            }
            let parsed = url::Url::parse(&resolved).ok()?;
            match parsed.scheme() {
                "http" | "https" | "aether" | "file" => Some(resolved),
                _ => None,
            }
        })
        .collect()
}

#[cfg(target_os = "windows")]
struct CurrentUserPipeSecurity {
    _user_buf: Vec<u8>,
    _acl_buf: Vec<u8>,
    sd: windows::Win32::Security::SECURITY_DESCRIPTOR,
    sa: windows::Win32::Security::SECURITY_ATTRIBUTES,
}

#[cfg(target_os = "windows")]
fn build_current_user_only_pipe_security() -> Option<CurrentUserPipeSecurity> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        AddAccessAllowedAce, GetLengthSid, GetTokenInformation, InitializeAcl,
        InitializeSecurityDescriptor, SetSecurityDescriptorDacl, TokenUser, ACCESS_ALLOWED_ACE,
        ACL, ACL_REVISION, PSID, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, TOKEN_QUERY, TOKEN_USER,
    };
    const SECURITY_DESCRIPTOR_REVISION: u32 = 1;
    use windows::Win32::Storage::FileSystem::FILE_ALL_ACCESS;
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    // SAFETY: Queries the current process token SID and constructs an ACL/SECURITY_DESCRIPTOR
    // backed by heap buffers owned by the returned `CurrentUserPipeSecurity`.
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return None;
        }
        let mut needed = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
        if needed == 0 {
            let _ = CloseHandle(token);
            return None;
        }
        let mut user_buf = vec![0u8; needed as usize];
        if GetTokenInformation(
            token,
            TokenUser,
            Some(user_buf.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
        .is_err()
        {
            let _ = CloseHandle(token);
            return None;
        }
        let _ = CloseHandle(token);

        let token_user = &*(user_buf.as_ptr().cast::<TOKEN_USER>());
        let user_sid: PSID = token_user.User.Sid;
        let sid_len = GetLengthSid(user_sid) as usize;
        if sid_len == 0 {
            return None;
        }

        let acl_size = (std::mem::size_of::<ACL>() + std::mem::size_of::<ACCESS_ALLOWED_ACE>()
            - std::mem::size_of::<u32>()
            + sid_len
            + 3)
            & !3usize;
        let mut acl_buf = vec![0u8; acl_size];
        let acl_ptr = acl_buf.as_mut_ptr().cast::<ACL>();
        if InitializeAcl(acl_ptr, acl_size as u32, ACL_REVISION).is_err() {
            return None;
        }
        if AddAccessAllowedAce(acl_ptr, ACL_REVISION, FILE_ALL_ACCESS.0, user_sid).is_err() {
            return None;
        }

        let mut sd = SECURITY_DESCRIPTOR::default();
        if InitializeSecurityDescriptor(
            windows::Win32::Security::PSECURITY_DESCRIPTOR(
                (&mut sd as *mut SECURITY_DESCRIPTOR).cast(),
            ),
            SECURITY_DESCRIPTOR_REVISION,
        )
        .is_err()
        {
            return None;
        }
        if SetSecurityDescriptorDacl(
            windows::Win32::Security::PSECURITY_DESCRIPTOR(
                (&mut sd as *mut SECURITY_DESCRIPTOR).cast(),
            ),
            true,
            Some(acl_ptr),
            false,
        )
        .is_err()
        {
            return None;
        }

        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: (&mut sd as *mut SECURITY_DESCRIPTOR).cast(),
            bInheritHandle: false.into(),
        };

        Some(CurrentUserPipeSecurity {
            _user_buf: user_buf,
            _acl_buf: acl_buf,
            sd,
            sa,
        })
    }
}

#[cfg(target_os = "windows")]
pub fn start_single_instance_pipe_server(
    proxy: EventLoopProxy<UserEvent>,
    custom_data_dir: Option<&Path>,
) {
    use std::time::{Duration, Instant};
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE,
        WAIT_OBJECT_0,
    };
    use windows::Win32::Storage::FileSystem::{
        ReadFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_INBOUND,
    };
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows::Win32::System::Threading::{
        CreateEventW, ResetEvent, WaitForSingleObject, INFINITE,
    };
    use windows::Win32::System::IO::{CancelIo, GetOverlappedResult, OVERLAPPED};

    let pipe_name = single_instance_pipe_name_for_data_dir(custom_data_dir);
    let _ = std::thread::Builder::new()
        .name("aether-single-instance-pipe".into())
        .spawn(move || {
            // SAFETY: Creates a manual-reset Win32 event owned and closed by this worker thread.
            let Ok(event) = (unsafe { CreateEventW(None, true, false, None) }) else {
                return;
            };
            let pipe_h = HSTRING::from(&pipe_name);
            let mut pipe_sec = build_current_user_only_pipe_security();
            if let Some(ref mut sec) = pipe_sec {
                // Ensure sa.lpSecurityDescriptor points to the moved `sd` field on stack.
                sec.sa.lpSecurityDescriptor =
                    (&mut sec.sd as *mut windows::Win32::Security::SECURITY_DESCRIPTOR).cast();
            }
            let sa_ptr = pipe_sec
                .as_ref()
                .map(|s| &s.sa as *const windows::Win32::Security::SECURITY_ATTRIBUTES);

            // SAFETY: `pipe_h` is null-terminated UTF-16 and `sa_ptr` points to live `pipe_sec` security attributes.
            let h = unsafe {
                CreateNamedPipeW(
                    &pipe_h,
                    PIPE_ACCESS_INBOUND | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    1,
                    4096,
                    8192,
                    0,
                    sa_ptr,
                )
            };
            if h.is_invalid() || h == INVALID_HANDLE_VALUE {
                // SAFETY: Closes the event handle created above before exiting.
                unsafe {
                    let _ = CloseHandle(event);
                }
                return;
            }

            loop {
                // SAFETY: `event` is a valid manual-reset event handle owned by this thread.
                let _ = unsafe { ResetEvent(event) };
                let mut connect_ov = OVERLAPPED {
                    hEvent: event,
                    ..Default::default()
                };
                // SAFETY: `h` is a valid overlapped named pipe and `connect_ov` remains alive until I/O completes or is cancelled.
                let connected = match unsafe { ConnectNamedPipe(h, Some(&mut connect_ov)) } {
                    Ok(()) => true,
                    Err(_) => {
                        // SAFETY: Reads thread-local last error from `ConnectNamedPipe`.
                        let err = unsafe { GetLastError() };
                        if err == ERROR_PIPE_CONNECTED {
                            true
                        } else if err == ERROR_IO_PENDING {
                            // SAFETY: Waits on the valid manual-reset `event` handle.
                            let wait = unsafe { WaitForSingleObject(event, INFINITE) };
                            if wait == WAIT_OBJECT_0 {
                                let mut transferred = 0u32;
                                // SAFETY: `connect_ov` is signaled complete; retrieves overlapped status.
                                unsafe {
                                    GetOverlappedResult(h, &connect_ov, &mut transferred, false)
                                }
                                .is_ok()
                            } else {
                                // SAFETY: Cancels pending overlapped connect and waits for cancellation before dropping `connect_ov`.
                                let _ = unsafe { CancelIo(h) };
                                let mut transferred = 0u32;
                                // SAFETY: Synchronously drains cancelled overlapped I/O so `connect_ov` can safely go out of scope.
                                let _ = unsafe {
                                    GetOverlappedResult(h, &connect_ov, &mut transferred, true)
                                };
                                false
                            }
                        } else {
                            false
                        }
                    }
                };

                if connected {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let mut timed_out = false;
                    let deadline = Instant::now() + Duration::from_millis(1500);
                    while buf.len() < 32 * 1024 {
                        let remaining_ms = deadline
                            .saturating_duration_since(Instant::now())
                            .as_millis()
                            .min(1500) as u32;
                        if remaining_ms == 0 {
                            timed_out = true;
                            break;
                        }
                        // SAFETY: Resets owned manual-reset event prior to starting overlapped read.
                        let _ = unsafe { ResetEvent(event) };
                        let mut read_ov = OVERLAPPED {
                            hEvent: event,
                            ..Default::default()
                        };
                        let mut read_n = 0u32;
                        // SAFETY: `chunk` and `read_ov` remain alive until `ReadFile` completes or is cancelled and drained.
                        let read_res = unsafe {
                            ReadFile(h, Some(&mut chunk), Some(&mut read_n), Some(&mut read_ov))
                        };
                        match read_res {
                            Ok(()) => {
                                if read_n == 0 {
                                    break;
                                }
                                buf.extend_from_slice(&chunk[..read_n as usize]);
                            }
                            Err(_) => {
                                // SAFETY: Reads thread-local last error from `ReadFile`.
                                let err = unsafe { GetLastError() };
                                if err == ERROR_IO_PENDING {
                                    // SAFETY: Waits on owned `event` for at most `remaining_ms`.
                                    let wait = unsafe { WaitForSingleObject(event, remaining_ms) };
                                    if wait == WAIT_OBJECT_0 {
                                        let mut transferred = 0u32;
                                        // SAFETY: `read_ov` signaled complete; retrieves bytes transferred.
                                        if unsafe {
                                            GetOverlappedResult(
                                                h,
                                                &read_ov,
                                                &mut transferred,
                                                false,
                                            )
                                        }
                                        .is_err()
                                            || transferred == 0
                                        {
                                            break;
                                        }
                                        buf.extend_from_slice(&chunk[..transferred as usize]);
                                    } else {
                                        // SAFETY: Cancels pending read on timeout before `chunk` and `read_ov` drop.
                                        let _ = unsafe { CancelIo(h) };
                                        let mut transferred = 0u32;
                                        // SAFETY: Drains cancelled overlapped read so stack buffers are no longer referenced by kernel I/O.
                                        let _ = unsafe {
                                            GetOverlappedResult(h, &read_ov, &mut transferred, true)
                                        };
                                        timed_out = true;
                                        break;
                                    }
                                } else {
                                    break;
                                }
                            }
                        }
                    }

                    if !timed_out {
                        if let Ok(cmd) = serde_json::from_slice::<SingleInstanceCommand>(&buf) {
                            let urls = sanitize_single_instance_urls(cmd.urls);
                            if proxy
                                .send_event(UserEvent::ExternalLaunch {
                                    urls,
                                    new_window: cmd.new_window,
                                    focus: cmd.focus,
                                })
                                .is_err()
                            {
                                // SAFETY: Disconnects the active client from our owned pipe handle before exiting.
                                unsafe {
                                    let _ = DisconnectNamedPipe(h);
                                }
                                break;
                            }
                        }
                    }
                }
                // SAFETY: Disconnects current pipe client before awaiting the next connection.
                unsafe {
                    let _ = DisconnectNamedPipe(h);
                }
            }
            // SAFETY: Closes owned pipe and event handles when the server loop terminates.
            unsafe {
                let _ = CloseHandle(h);
                let _ = CloseHandle(event);
            }
        });
}

#[cfg(not(target_os = "windows"))]
pub fn start_single_instance_pipe_server(
    _proxy: EventLoopProxy<UserEvent>,
    _custom_data_dir: Option<&Path>,
) {
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn chrome_args_fingerprint(chrome_args: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"aether-chrome-v2:");
    hasher.update(chrome_args.as_bytes());
    let digest = hasher.finalize();
    format!(
        "{:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3]
    )
}

#[cfg(target_os = "windows")]
pub fn is_webview2_user_data_dir_locked(dir: &Path) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_SHARING_VIOLATION, INVALID_HANDLE_VALUE,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_NONE,
        OPEN_EXISTING,
    };

    for candidate in [
        dir.join("EBWebView").join("lockfile"),
        dir.join("EBWebView").join("Default").join("LOCK"),
    ] {
        if !candidate.exists() {
            continue;
        }
        let path_h = HSTRING::from(candidate.to_string_lossy().as_ref());
        // SAFETY: Probes exclusive file access on an existing lockfile path via `CreateFileW`.
        let handle = unsafe {
            CreateFileW(
                &path_h,
                (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        };
        match handle {
            // SAFETY: Closes the temporary file handle opened above.
            Ok(h) if !h.is_invalid() && h != INVALID_HANDLE_VALUE => unsafe {
                let _ = CloseHandle(h);
            },
            _ => {
                // SAFETY: Reads thread-local last error from failed `CreateFileW`.
                if unsafe { GetLastError() } == ERROR_SHARING_VIOLATION {
                    return true;
                }
            }
        }
    }
    false
}

#[cfg(not(target_os = "windows"))]
pub fn is_webview2_user_data_dir_locked(_dir: &Path) -> bool {
    false
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn resolve_chrome_webview_data_dir_in(base_data_dir: &Path, chrome_args: &str) -> PathBuf {
    let suffix = chrome_args_fingerprint(chrome_args);
    let primary = base_data_dir.join(format!("webview-chrome-{suffix}"));
    if is_webview2_user_data_dir_locked(&primary) {
        let pid_scoped = base_data_dir.join(format!(
            "webview-chrome-{suffix}-pid-{}",
            std::process::id()
        ));
        if std::fs::create_dir_all(&pid_scoped).is_ok() {
            return pid_scoped;
        }
        let temp_pid = std::env::temp_dir().join(format!(
            "aether-browser-webview-chrome-{suffix}-pid-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&temp_pid);
        return temp_pid;
    }
    if std::fs::create_dir_all(&primary).is_ok() {
        return primary;
    }
    let fallback = std::env::temp_dir().join(format!("aether-browser-webview-chrome-{suffix}"));
    let _ = std::fs::create_dir_all(&fallback);
    fallback
}

#[cfg(test)]
pub fn resolve_chrome_webview_data_dir(chrome_args: &str) -> PathBuf {
    resolve_chrome_webview_data_dir_in(&StorageManager::default_data_dir(), chrome_args)
}

const STALE_CHROME_DIR_MIN_AGE: std::time::Duration = std::time::Duration::from_secs(60);

fn is_dir_older_than(path: &Path, min_age: std::time::Duration) -> bool {
    if min_age.is_zero() {
        return true;
    }
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    let Ok(modified) = meta.modified() else {
        return false;
    };
    modified
        .elapsed()
        .map(|age| age >= min_age)
        .unwrap_or(false)
}

/// Removes stale `webview-chrome-*` directories older than `min_age` that no longer match
/// `active_dir` and are not locked by another running WebView2 instance.
pub fn prune_stale_chrome_webview_dirs_in_with_min_age(
    parent_dir: &Path,
    active_dir: &Path,
    prefix: &str,
    min_age: std::time::Duration,
) -> usize {
    let Ok(entries) = std::fs::read_dir(parent_dir) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir()
            || path == active_dir
            || is_webview2_user_data_dir_locked(&path)
            || !is_dir_older_than(&path, min_age)
        {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with(prefix) && std::fs::remove_dir_all(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Removes stale `webview-chrome-*` directories that no longer match `active_dir` on single-instance launch.
pub fn prune_stale_chrome_webview_dirs_in(
    parent_dir: &Path,
    active_dir: &Path,
    prefix: &str,
) -> usize {
    prune_stale_chrome_webview_dirs_in_with_min_age(
        parent_dir,
        active_dir,
        prefix,
        STALE_CHROME_DIR_MIN_AGE,
    )
}

pub fn prune_stale_chrome_webview_dirs_for(base_data_dir: &Path, active_dir: &Path) -> usize {
    let mut removed = 0usize;
    removed += prune_stale_chrome_webview_dirs_in(base_data_dir, active_dir, "webview-chrome-");
    removed += prune_stale_chrome_webview_dirs_in(
        &std::env::temp_dir(),
        active_dir,
        "aether-browser-webview-chrome-",
    );
    removed
}

pub fn load_window_icon() -> Option<Icon> {
    const ICON_RGBA: &[u8] = include_bytes!("../../../assets/aether-icon-64.rgba");
    Icon::from_rgba(ICON_RGBA.to_vec(), 64, 64).ok()
}

pub fn show_fatal_error(title: &str, message: &str) {
    #[cfg(target_os = "windows")]
    {
        use windows::core::HSTRING;
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let title_h = HSTRING::from(title);
        let msg_h = HSTRING::from(message);
        // SAFETY: `msg_h` and `title_h` are valid null-terminated UTF-16 strings for `MessageBoxW`.
        unsafe {
            let _ = MessageBoxW(None, &msg_h, &title_h, MB_OK | MB_ICONERROR);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        eprintln!("{title}: {message}");
    }
}

pub(crate) fn is_shield_snapshot_fresh(snapshot_path: &Path, filters_dir: &Path) -> bool {
    let Ok(snap_mod) = std::fs::metadata(snapshot_path).and_then(|m| m.modified()) else {
        return false;
    };
    let Ok(entries) = std::fs::read_dir(filters_dir) else {
        return true;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let is_filter_artifact = path.extension().and_then(|e| e.to_str()) == Some("txt")
            || file_name == "metadata.json"
            || file_name == "custom_lists.json";
        if is_filter_artifact {
            if let Ok(mod_t) = entry.metadata().and_then(|m| m.modified()) {
                if mod_t > snap_mod {
                    return false;
                }
            }
        }
    }
    true
}

pub(crate) fn are_cached_filters_stale(filters_dir: &Path) -> bool {
    let mut newest: Option<std::time::SystemTime> = None;
    if let Ok(entries) = std::fs::read_dir(filters_dir) {
        for entry in entries.flatten() {
            if entry.path().extension().and_then(|e| e.to_str()) == Some("txt") {
                if let Ok(m) = entry.metadata().and_then(|meta| meta.modified()) {
                    newest = Some(match newest {
                        Some(prev) if prev > m => prev,
                        _ => m,
                    });
                }
            }
        }
    }
    newest
        .and_then(|t| t.elapsed().ok())
        .map(|age| age > std::time::Duration::from_secs(24 * 60 * 60))
        .unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_instance_pipe_and_chrome_dir_prune_work_cleanly() {
        let pipe = single_instance_pipe_name();
        assert!(pipe.starts_with(r"\\.\pipe\AetherBrowserSingleInstance-"));
        let custom_dir = std::env::temp_dir().join(format!("aether-pipe-{}", uuid::Uuid::new_v4()));
        let scoped_pipe = single_instance_pipe_name_for_data_dir(Some(&custom_dir));
        assert!(scoped_pipe.starts_with(&format!("{pipe}-")));
        assert_ne!(scoped_pipe, pipe);

        let cmd = SingleInstanceCommand {
            urls: vec!["https://example.com".into()],
            new_window: false,
            focus: true,
        };
        let raw = serde_json::to_string(&cmd).unwrap();
        let parsed: SingleInstanceCommand = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed, cmd);

        // Versioned fingerprint differs from unversioned hash of the same args.
        let sample_args = "--enable-features=EncryptedClientHello";
        let legacy_hash = Sha256::digest(sample_args.as_bytes());
        let legacy_suffix = format!(
            "{:02x}{:02x}{:02x}{:02x}",
            legacy_hash[0], legacy_hash[1], legacy_hash[2], legacy_hash[3]
        );
        assert_ne!(chrome_args_fingerprint(sample_args), legacy_suffix);

        let dir = resolve_chrome_webview_data_dir(sample_args);
        assert!(dir.is_dir());
        let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
        assert!(
            name.starts_with("webview-chrome-")
                || name.starts_with("aether-browser-webview-chrome-")
        );
        let _ = std::fs::remove_dir_all(&dir);

        let sandbox =
            std::env::temp_dir().join(format!("aether-prune-test-{}", uuid::Uuid::new_v4()));
        let active = sandbox.join("webview-chrome-active");
        let stale = sandbox.join("webview-chrome-stale");
        std::fs::create_dir_all(&active).unwrap();
        std::fs::create_dir_all(&stale).unwrap();
        // Freshly created directory (< 60s old) must NOT be pruned mid-boot by a sibling instance
        assert_eq!(
            prune_stale_chrome_webview_dirs_in(&sandbox, &active, "webview-chrome-"),
            0
        );
        assert!(stale.is_dir());
        assert_eq!(
            prune_stale_chrome_webview_dirs_in_with_min_age(
                &sandbox,
                &active,
                "webview-chrome-",
                std::time::Duration::ZERO
            ),
            1
        );
        assert!(active.is_dir());
        assert!(!stale.exists());

        #[cfg(target_os = "windows")]
        {
            let fp = chrome_args_fingerprint(sample_args);
            let locked_dir = sandbox.join(format!("webview-chrome-{fp}"));
            let lock_parent = locked_dir.join("EBWebView");
            std::fs::create_dir_all(&lock_parent).unwrap();
            let lock_file = lock_parent.join("lockfile");
            let held = std::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(&lock_file)
                .unwrap();
            assert!(is_webview2_user_data_dir_locked(&locked_dir));
            let resolved = resolve_chrome_webview_data_dir_in(&sandbox, sample_args);
            assert_ne!(resolved, locked_dir);
            assert!(resolved
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .contains(&format!("-pid-{}", std::process::id())));
            drop(held);
        }

        let _ = std::fs::remove_dir_all(&sandbox);
    }

    #[test]
    fn sanitize_single_instance_urls_filters_unsafe_and_allows_valid_urls() {
        let sandbox =
            std::env::temp_dir().join(format!("aether-pipe-urls-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&sandbox).unwrap();
        let exe_path = sandbox.join("evil.exe");
        std::fs::write(&exe_path, b"MZ").unwrap();
        let exe_uri = url::Url::from_file_path(&exe_path).unwrap().to_string();

        let html_path = sandbox.join("page.html");
        std::fs::write(&html_path, b"<h1>hi</h1>").unwrap();
        let html_uri = url::Url::from_file_path(&html_path).unwrap().to_string();
        let expected_html_uri = crate::installer::resolve_startup_arg_to_url(&html_uri)
            .expect("existing local html file should resolve");
        assert!(
            expected_html_uri.starts_with("file:///") && expected_html_uri.ends_with("/page.html"),
            "unexpected canonical file URI: {expected_html_uri}"
        );

        let sanitized = sanitize_single_instance_urls(vec![
            "https://example.com/path?q=1".to_string(),
            "aether://settings".to_string(),
            "javascript:alert(1)".to_string(),
            "data:text/html,<script>alert(1)</script>".to_string(),
            "vbscript:msgbox(1)".to_string(),
            exe_uri,
            "file:///C:/nonexistent-aether-missing.html".to_string(),
            "https://example.com/\nnewline".to_string(),
            "https://example.com/\x00nul".to_string(),
            "https://".to_string(),
            "".to_string(),
            html_uri,
        ]);

        assert_eq!(
            sanitized,
            vec![
                "https://example.com/path?q=1".to_string(),
                "aether://settings".to_string(),
                expected_html_uri,
            ]
        );

        let _ = std::fs::remove_dir_all(&sandbox);
    }

    #[test]
    fn prune_stale_chrome_webview_dirs_never_touches_persistent_web_profiles() {
        let sandbox = std::env::temp_dir().join(format!(
            "aether-prune-profiles-guard-{}",
            uuid::Uuid::new_v4()
        ));
        let active_chrome = sandbox.join("webview-chrome-active");
        let stale_chrome = sandbox.join("webview-chrome-stale");
        std::fs::create_dir_all(&active_chrome).unwrap();
        std::fs::create_dir_all(&stale_chrome).unwrap();

        let protected_dirs = [
            sandbox.join("WebView2Profile"),
            sandbox.join("WebView2Profiles"),
            sandbox.join("Profiles").join("shared-tabs").join("direct"),
            sandbox
                .join("Profiles")
                .join("shared-tabs")
                .join("tunneled"),
            sandbox.join("Profiles").join("shared_direct"),
            sandbox.join("Profiles").join("shared_tunneled"),
            sandbox.join("Profiles").join("persist_personal"),
            sandbox.join("Profiles").join("persist_work"),
            sandbox.join("Profiles").join("persist_chrome"),
            sandbox.join("shared_direct"),
            sandbox.join("shared_tunneled"),
        ];
        for dir in &protected_dirs {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("Cookies"), b"keep-me").unwrap();
        }

        let removed = prune_stale_chrome_webview_dirs_in_with_min_age(
            &sandbox,
            &active_chrome,
            "webview-chrome-",
            std::time::Duration::ZERO,
        );
        assert_eq!(removed, 1);
        assert!(!stale_chrome.exists());
        assert!(active_chrome.is_dir());

        let _ = prune_stale_chrome_webview_dirs_for(&sandbox, &active_chrome);
        for dir in &protected_dirs {
            assert!(
                dir.join("Cookies").is_file(),
                "persistent web profile directory must never be pruned: {}",
                dir.display()
            );
        }

        let _ = std::fs::remove_dir_all(&sandbox);
    }
}
