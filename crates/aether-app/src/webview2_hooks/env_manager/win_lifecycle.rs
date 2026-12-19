//! WebView2 environment creation, exit event tracking, bounded message pumping, and process shutdown.

use super::config::{resolve_com_completion, CustomSchemeConfig, MAX_PUMP_MSGS_PER_SLICE};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2CustomSchemeRegistration,
    ICoreWebView2Environment, ICoreWebView2Environment5, ICoreWebView2EnvironmentOptions,
    COREWEBVIEW2_SCROLLBAR_STYLE_DEFAULT, COREWEBVIEW2_SCROLLBAR_STYLE_FLUENT_OVERLAY,
};
use webview2_com::{
    BrowserProcessExitedEventHandler, CoreWebView2CustomSchemeRegistration,
    CoreWebView2EnvironmentOptions, CreateCoreWebView2EnvironmentCompletedHandler,
};
use windows::core::{Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, E_POINTER, WAIT_OBJECT_0};
use windows::Win32::Globalization::{
    GetUserDefaultUILanguage, LCIDToLocaleName, LOCALE_ALLOW_NEUTRAL_NAMES, MAX_LOCALE_NAME,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MsgWaitForMultipleObjects, PeekMessageW, PostQuitMessage, TranslateMessage,
    MSG, PM_QS_POSTMESSAGE, PM_QS_SENDMESSAGE, PM_REMOVE, QS_POSTMESSAGE, QS_SENDMESSAGE, QS_TIMER,
    WM_QUIT,
};

pub(super) fn create_environment(
    user_data_dir: &Path,
    additional_args: String,
    enable_extensions: bool,
    fluent_scrollbars: bool,
    custom_schemes: &[CustomSchemeConfig],
) -> Result<ICoreWebView2Environment, String> {
    if let Err(e) = std::fs::create_dir_all(user_data_dir) {
        return Err(format!(
            "Failed to create WebView2 user data dir {}: {e}",
            user_data_dir.display()
        ));
    }

    let (tx, rx) = mpsc::channel();
    let options = CoreWebView2EnvironmentOptions::default();
    // SAFETY: Initializes STA COM on the UI thread, configures WebView2 environment options
    // with pinned UTF-16 slices, and starts async environment creation.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        options.set_additional_browser_arguments(additional_args);
        options.set_are_browser_extensions_enabled(enable_extensions);

        let lcid = GetUserDefaultUILanguage();
        let mut lang = [0u16; MAX_LOCALE_NAME as usize];
        LCIDToLocaleName(lcid as u32, Some(&mut lang), LOCALE_ALLOW_NEUTRAL_NAMES);
        let len = lang.iter().position(|&c| c == 0).unwrap_or(lang.len());
        options.set_language(String::from_utf16_lossy(&lang[..len]));

        options.set_scroll_bar_style(if fluent_scrollbars {
            COREWEBVIEW2_SCROLLBAR_STYLE_FLUENT_OVERLAY
        } else {
            COREWEBVIEW2_SCROLLBAR_STYLE_DEFAULT
        });

        if !custom_schemes.is_empty() {
            let mut regs: Vec<Option<ICoreWebView2CustomSchemeRegistration>> =
                Vec::with_capacity(custom_schemes.len());
            for cfg in custom_schemes {
                let reg: ICoreWebView2CustomSchemeRegistration =
                    CoreWebView2CustomSchemeRegistration::new(cfg.scheme_name.clone()).into();
                let _ = reg.SetTreatAsSecure(cfg.treat_as_secure);
                let _ = reg.SetHasAuthorityComponent(cfg.has_authority_component);
                if !cfg.allowed_origins.is_empty() {
                    let origin_hstrings: Vec<HSTRING> = cfg
                        .allowed_origins
                        .iter()
                        .map(|o| HSTRING::from(o.as_str()))
                        .collect();
                    let origin_pcwstrs: Vec<PCWSTR> =
                        origin_hstrings.iter().map(|h| PCWSTR(h.as_ptr())).collect();
                    let _ =
                        reg.SetAllowedOrigins(origin_pcwstrs.len() as u32, origin_pcwstrs.as_ptr());
                }
                regs.push(Some(reg));
            }
            options.set_scheme_registrations(regs);
        }

        let data_dir_h = HSTRING::from(user_data_dir);
        let env_opts: ICoreWebView2EnvironmentOptions = options.into();
        let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
            move |error_code, environment| {
                let res = resolve_com_completion(
                    error_code,
                    environment,
                    windows::core::Error::from(E_POINTER),
                );
                let _ = tx.send(res);
                Ok(())
            },
        ));

        CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &data_dir_h, &env_opts, &handler)
            .map_err(|e| format!("CreateCoreWebView2EnvironmentWithOptions failed: {e}"))?;
    }

    webview2_com::wait_with_pump(rx)
        .map_err(|e| format!("WebView2 environment wait failed: {e}"))?
        .map_err(|e| format!("WebView2 environment creation failed: {e}"))
}

pub(super) struct ManagedEnv {
    pub(super) env: ICoreWebView2Environment,
    pub(super) user_data_dir: PathBuf,
    pub(super) browser_pid: Arc<AtomicU32>,
    pub(super) exited: Arc<AtomicBool>,
    exited_token: i64,
}

impl ManagedEnv {
    pub(super) fn new(env: ICoreWebView2Environment, user_data_dir: PathBuf) -> Self {
        let exited = Arc::new(AtomicBool::new(false));
        let mut exited_token = 0i64;
        if let Ok(env5) = env.cast::<ICoreWebView2Environment5>() {
            let exited_cb = Arc::clone(&exited);
            let handler = BrowserProcessExitedEventHandler::create(Box::new(move |_, _| {
                exited_cb.store(true, Ordering::Release);
                Ok(())
            }));
            // SAFETY: Subscribes to `BrowserProcessExited` on a live `ICoreWebView2Environment5`.
            unsafe {
                let _ = env5.add_BrowserProcessExited(&handler, &mut exited_token);
            }
        }
        Self {
            env,
            user_data_dir,
            browser_pid: Arc::new(AtomicU32::new(0)),
            exited,
            exited_token,
        }
    }

    pub(super) fn note_controller_created(&self, webview: &ICoreWebView2) {
        let mut pid = 0u32;
        // SAFETY: Queries the WebView2 browser process PID from a live `ICoreWebView2`.
        if unsafe { webview.BrowserProcessId(&mut pid) }.is_ok() && pid != 0 {
            self.browser_pid.store(pid, Ordering::Release);
            self.exited.store(false, Ordering::Release);
        }
    }

    fn detach_exit_handler(&mut self) {
        if self.exited_token != 0 {
            if let Ok(env5) = self.env.cast::<ICoreWebView2Environment5>() {
                // SAFETY: Unregisters the `BrowserProcessExited` token obtained in `ManagedEnv::new`.
                unsafe {
                    let _ = env5.remove_BrowserProcessExited(self.exited_token);
                }
            }
            self.exited_token = 0;
        }
    }
}

impl Drop for ManagedEnv {
    fn drop(&mut self) {
        self.detach_exit_handler();
    }
}

pub(super) fn pump_pending_messages(deferred_quit: &mut Option<i32>) -> usize {
    // Pump only posted/sent messages (COM STA marshaling + BrowserProcessExited) with a
    // strict finite slice cap. Never include `PM_QS_PAINT` so `WM_PAINT` cannot be pulled
    // out of `tao`'s queue while `event_loop_runner.should_buffer()` is active.
    // SAFETY: Runs on the UI thread message loop and dispatches only bounded queued Win32 messages.
    unsafe {
        let mut msg = MSG::default();
        let mut pumped = 0usize;
        while pumped < MAX_PUMP_MSGS_PER_SLICE
            && PeekMessageW(
                &mut msg,
                None,
                0,
                0,
                PM_REMOVE | PM_QS_POSTMESSAGE | PM_QS_SENDMESSAGE,
            )
            .as_bool()
        {
            pumped += 1;
            if msg.message == WM_QUIT {
                *deferred_quit = Some(msg.wParam.0 as i32);
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        pumped
    }
}

fn wait_for_browser_exit_inner(
    pid: u32,
    exited_flag: Option<&AtomicBool>,
    timeout: Duration,
) -> bool {
    if exited_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
        if pid != 0 {
            // SAFETY: Opens a synchronize-only handle to `pid`, waits briefly, and closes it.
            if let Ok(handle) = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
                // SAFETY: `handle` is a valid synchronize handle opened immediately above.
                unsafe {
                    let _ = WaitForSingleObject(handle, 150);
                    let _ = CloseHandle(handle);
                }
            }
        }
        return true;
    }
    if pid == 0 {
        return true;
    }
    // SAFETY: Opens a synchronize-only handle to `pid`; closed unconditionally before returning.
    let Ok(proc_handle) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else {
        return true;
    };

    let mut deferred_quit = None;
    // SAFETY: Polls process handle termination with zero timeout.
    let mut exited = unsafe { WaitForSingleObject(proc_handle, 0) } == WAIT_OBJECT_0;
    let start = Instant::now();
    while !exited && start.elapsed() < timeout {
        pump_pending_messages(&mut deferred_quit);
        if exited_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
            // Ensure the OS process handle & EBWebView lockfile finish releasing.
            // SAFETY: `proc_handle` is a live synchronize handle owned by this function.
            unsafe {
                let _ = WaitForSingleObject(proc_handle, 150);
            }
            exited = true;
            break;
        }
        // SAFETY: Non-blocking poll on owned `proc_handle`.
        if unsafe { WaitForSingleObject(proc_handle, 0) } == WAIT_OBJECT_0 {
            exited = true;
            break;
        }
        let remaining = timeout.saturating_sub(start.elapsed());
        let slice_ms = remaining.as_millis().min(50) as u32;
        if slice_ms == 0 {
            break;
        }
        let handles = [proc_handle];
        // SAFETY: `handles` contains a single live synchronize handle for `MsgWaitForMultipleObjects`.
        let wait_res = unsafe {
            MsgWaitForMultipleObjects(
                Some(&handles),
                false,
                slice_ms,
                QS_POSTMESSAGE | QS_SENDMESSAGE | QS_TIMER,
            )
        };
        if wait_res == WAIT_OBJECT_0 {
            exited = true;
            break;
        }
    }
    pump_pending_messages(&mut deferred_quit);
    // SAFETY: Closes `proc_handle` opened by `OpenProcess` above.
    unsafe {
        let _ = CloseHandle(proc_handle);
    }
    if let Some(code) = deferred_quit {
        // SAFETY: Re-posts a `WM_QUIT` message deferred while pumping STA messages.
        unsafe { PostQuitMessage(code) };
    }
    exited
}

/// Pumps Win32 messages and waits up to `timeout` for a WebView2 browser process (`pid`)
/// to flush its SQLite stores and exit cleanly before host process termination.
pub fn wait_for_browser_pid_exit(pid: u32, timeout: Duration) -> bool {
    wait_for_browser_exit_inner(pid, None, timeout)
}

pub(super) fn shutdown_managed_env_and_wait(
    mut managed: ManagedEnv,
    live_controllers: usize,
    timeout: Duration,
) -> bool {
    if live_controllers > 0 {
        // Another window still holds an active controller on this environment; do not
        // block the UI thread waiting for an exit that cannot happen yet.
        managed.detach_exit_handler();
        drop(managed);
        return false;
    }
    let pid = managed.browser_pid.load(Ordering::Acquire);
    let exited_ref = Arc::clone(&managed.exited);
    let ok = wait_for_browser_exit_inner(pid, Some(&exited_ref), timeout);
    managed.detach_exit_handler();
    drop(managed);
    ok
}
