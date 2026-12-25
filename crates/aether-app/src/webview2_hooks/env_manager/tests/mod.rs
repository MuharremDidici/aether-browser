//! Unit tests and ignored live WebView2 integration tests for `env_manager`.
//!
//! The three `#[ignore]` live WebView2 tests stay directly in `env_manager::tests` so their
//! exact Cargo test paths (including the self-exec filter in persistence testing) stay unchanged.

mod unit;

#[test]
fn managed_env_exit_classification_handles_zero_pid_and_retry_predicate() {
    use super::{classify_managed_env_exit_without_pid_probe, should_retry_stale_cached_env};

    // Exited flag always resolves as exited regardless of PID or live controller count.
    assert_eq!(
        classify_managed_env_exit_without_pid_probe(true, 0, 0),
        Some(true)
    );
    assert_eq!(
        classify_managed_env_exit_without_pid_probe(true, 4242, 2),
        Some(true)
    );

    // browser_pid == 0 with zero live controllers is treated as exited/unverified (no zombie reuse).
    assert_eq!(
        classify_managed_env_exit_without_pid_probe(false, 0, 0),
        Some(true)
    );
    // browser_pid == 0 with active controllers is NOT evicted while controllers are live.
    assert_eq!(
        classify_managed_env_exit_without_pid_probe(false, 0, 1),
        Some(false)
    );
    // Non-zero PID defers to live OS process handle probe.
    assert_eq!(
        classify_managed_env_exit_without_pid_probe(false, 1234, 0),
        None
    );

    // Reused cached env with zero live controllers retries once on failure; fresh or active envs do not.
    assert!(should_retry_stale_cached_env(true, 0));
    assert!(!should_retry_stale_cached_env(true, 1));
    assert!(!should_retry_stale_cached_env(false, 0));
}

#[cfg(target_os = "windows")]
#[test]
fn take_for_shutdown_helpers_return_empty_when_idle_and_never_mix_env_invalidations() {
    use super::{SharedTabEnvManager, TabEnvConfig};

    let mut mgr = SharedTabEnvManager::new(TabEnvConfig::default());
    assert!(mgr.take_chrome_env_for_shutdown().is_none());
    assert!(mgr.take_direct_env_for_shutdown().is_none());
    assert!(mgr.take_tunneled_env_for_shutdown().is_none());
    assert!(mgr.take_all_for_shutdown().is_empty());
    let (direct_exited, direct_spare) = mgr.invalidate_direct_env_if_exited();
    let (tunneled_exited, tunneled_spare) = mgr.invalidate_tunneled_env_if_exited();
    assert!(!direct_exited && direct_spare.is_none());
    assert!(!tunneled_exited && tunneled_spare.is_none());
    assert!(!mgr.invalidate_chrome_env_if_exited());
}

/// Shared Win32 host window, temp-dir, thread-join, tunnel, and env-manager RAII guards
/// for the `#[ignore]` live WebView2 integration tests.
#[cfg(target_os = "windows")]
mod live_harness {
    use super::super::{SharedTabEnvManager, DEFAULT_ENV_SHUTDOWN_TIMEOUT};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Gdi::HBRUSH;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW,
        RegisterClassExW, TranslateMessage, HCURSOR, HICON, MSG, PM_REMOVE, WINDOW_EX_STYLE,
        WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
    };

    /// Default test host window procedure.
    ///
    /// # Safety
    /// Invoked by Win32 window dispatch for the hidden test host window.
    unsafe extern "system" fn host_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    pub(super) struct TestHostWindow {
        hwnd: HWND,
    }

    impl TestHostWindow {
        pub(super) fn create(title: PCWSTR) -> Self {
            let cls = w!("AETHER_LIVE_TEST_HOST");
            // SAFETY: Registers a test window class and creates a hidden host HWND destroyed by `Drop`.
            let hwnd = unsafe {
                let hinst = HINSTANCE(GetModuleHandleW(PCWSTR::null()).unwrap_or_default().0);
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(host_wnd_proc),
                    hInstance: hinst,
                    hIcon: HICON::default(),
                    hCursor: HCURSOR::default(),
                    hbrBackground: HBRUSH::default(),
                    lpszClassName: cls,
                    ..Default::default()
                };
                let _ = RegisterClassExW(&wc);
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    cls,
                    title,
                    WS_OVERLAPPEDWINDOW,
                    0,
                    0,
                    800,
                    600,
                    None,
                    None,
                    Some(hinst),
                    None,
                )
                .expect("CreateWindowExW")
            };
            Self { hwnd }
        }

        pub(super) fn hwnd(&self) -> HWND {
            self.hwnd
        }
    }

    impl Drop for TestHostWindow {
        fn drop(&mut self) {
            // SAFETY: Destroys the hidden test host HWND owned by this guard.
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }

    pub(super) struct TempDirGuard(pub(super) PathBuf);

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub(super) struct ServerJoinGuard {
        pub(super) stop: Arc<AtomicBool>,
        pub(super) handle: Option<JoinHandle<()>>,
    }

    impl ServerJoinGuard {
        pub(super) fn stop_and_join(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }

    impl Drop for ServerJoinGuard {
        fn drop(&mut self) {
            self.stop_and_join();
        }
    }

    pub(super) struct TunnelShutdownGuard(pub(super) Option<aether_tunnel::TunnelManager>);

    impl TunnelShutdownGuard {
        pub(super) fn get(&self) -> &aether_tunnel::TunnelManager {
            self.0.as_ref().expect("tunnel guard still active")
        }

        pub(super) fn shutdown(&mut self) {
            if let Some(t) = self.0.take() {
                t.shutdown();
            }
        }
    }

    impl Drop for TunnelShutdownGuard {
        fn drop(&mut self) {
            self.shutdown();
        }
    }

    pub(super) struct EnvShutdownGuard(pub(super) Option<SharedTabEnvManager>);

    impl EnvShutdownGuard {
        pub(super) fn get_mut(&mut self) -> &mut SharedTabEnvManager {
            self.0.as_mut().expect("env manager guard still active")
        }

        pub(super) fn shutdown(&mut self, timeout: Duration) {
            if let Some(mut mgr) = self.0.take() {
                mgr.shutdown_all_and_wait(timeout);
            }
        }
    }

    impl Drop for EnvShutdownGuard {
        fn drop(&mut self) {
            self.shutdown(DEFAULT_ENV_SHUTDOWN_TIMEOUT);
        }
    }

    pub(super) fn pump_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < timeout {
            // SAFETY: Drains Win32 messages on the test thread until `pred()` becomes true.
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            if pred() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        pred()
    }
}

/// Real Edge WebView2 end-to-end persistence gate (isolated in `%TEMP%`, never touches
/// `%APPDATA%\AetherBrowser`). Run explicitly with:
/// `cargo test -p aether-app live_shared_tab_env_persists_cookies -- --ignored --nocapture`
#[cfg(target_os = "windows")]
#[test]
#[ignore]
fn live_shared_tab_env_persists_cookies_across_restart_and_tunnel_switch() {
    use super::{
        AetherWebView, SharedTabEnvManager, TabEnvConfig, TabWebViewSpec,
        DEFAULT_ENV_SHUTDOWN_TIMEOUT,
    };
    use live_harness::{
        pump_until, EnvShutdownGuard, ServerJoinGuard, TempDirGuard, TestHostWindow,
    };
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    };
    use std::time::Duration;
    use webview2_com::NavigationCompletedEventHandler;
    use windows::core::w;

    fn wait_nav(awv: &AetherWebView, url: &str) {
        let done = Arc::new(AtomicBool::new(false));
        let done_cb = Arc::clone(&done);
        let handler = NavigationCompletedEventHandler::create(Box::new(move |_, _| {
            done_cb.store(true, Ordering::SeqCst);
            Ok(())
        }));
        let mut tok = 0i64;
        // SAFETY: Registers a temporary `NavigationCompleted` listener on a live test WebView2.
        unsafe {
            let _ = awv
                .core_webview2()
                .add_NavigationCompleted(&handler, &mut tok);
        }
        awv.load_url(url).expect("load_url");
        assert!(
            pump_until(Duration::from_secs(15), || done.load(Ordering::SeqCst)),
            "navigation timeout for {url}"
        );
        // SAFETY: Removes the `NavigationCompleted` token registered above.
        unsafe {
            let _ = awv.core_webview2().remove_NavigationCompleted(tok);
        }
    }

    fn eval_sync(awv: &AetherWebView, js: &str) -> String {
        let res = Arc::new(Mutex::new(None::<String>));
        let res_cb = Arc::clone(&res);
        awv.evaluate_script_with_callback(js, move |s| {
            *res_cb.lock().unwrap() = Some(s);
        })
        .expect("eval");
        pump_until(Duration::from_secs(5), || res.lock().unwrap().is_some());
        let out = res.lock().unwrap().clone();
        out.unwrap_or_default()
    }

    if let Ok(mode) = std::env::var("AETHER_PERSIST_CHILD") {
        let data_root = PathBuf::from(std::env::var("AETHER_PERSIST_DATA_ROOT").unwrap());
        let port: u16 = std::env::var("AETHER_PERSIST_PORT")
            .unwrap()
            .parse()
            .unwrap();
        let host = TestHostWindow::create(w!("persist-test"));
        let mut mgr = EnvShutdownGuard(Some(SharedTabEnvManager::new(TabEnvConfig {
            data_root,
            enable_browser_extensions: true,
            ..TabEnvConfig::default()
        })));

        match mode.as_str() {
            "login_and_shutdown" => {
                let t1 = mgr
                    .get_mut()
                    .create_tab_webview(host.hwnd(), TabWebViewSpec::new("t1", "ws-default"))
                    .expect("create t1");
                assert!(!t1.is_private());
                assert_eq!(mgr.get_mut().live_direct_controller_count(), 1);
                wait_nav(&t1, &format!("http://127.0.0.1:{port}/login"));
                pump_until(Duration::from_millis(200), || false);
                t1.close();
                drop(t1);
                assert_eq!(mgr.get_mut().live_direct_controller_count(), 0);
                mgr.shutdown(DEFAULT_ENV_SHUTDOWN_TIMEOUT);
            }
            "relaunch_verify_and_switch_tunnel" => {
                // 1. Default workspace tab after restart sees persisted cookie & localStorage
                let t_def = mgr
                    .get_mut()
                    .create_tab_webview(host.hwnd(), TabWebViewSpec::new("t-def", "ws-default"))
                    .expect("create t-def");
                assert!(!t_def.is_private());
                wait_nav(
                    &t_def,
                    &format!("http://127.0.0.1:{port}/check?stage=relaunch_default"),
                );
                let ls = eval_sync(&t_def, "localStorage.getItem('ls_auth')");
                assert!(
                    ls.contains("ls789"),
                    "expected localStorage ls789, got {ls}"
                );
                t_def.close();
                drop(t_def);

                // 2. Non-default workspace (ws-work) is isolated from ws-default
                let t_work = mgr
                    .get_mut()
                    .create_tab_webview(host.hwnd(), TabWebViewSpec::new("t-work", "ws-work"))
                    .expect("create t-work");
                assert!(!t_work.is_private());
                wait_nav(
                    &t_work,
                    &format!("http://127.0.0.1:{port}/check?stage=ws_work"),
                );
                t_work.close();
                drop(t_work);

                // 3. Private tab is isolated from ws-default
                let mut priv_spec = TabWebViewSpec::new("t-priv", "ws-default");
                priv_spec.is_private = true;
                let t_priv = mgr
                    .get_mut()
                    .create_tab_webview(host.hwnd(), priv_spec)
                    .expect("create t-priv");
                assert!(t_priv.is_private());
                wait_nav(
                    &t_priv,
                    &format!("http://127.0.0.1:{port}/check?stage=private"),
                );
                t_priv.close();
                drop(t_priv);

                // 4. Switch Direct -> Tunneled (reusing primary UDF after clean exit).
                // Point proxy_port at our local test server so Chromium's HTTP proxy request
                // (`GET http://127.0.0.1:<port>/check?stage=tunneled_shared`) proves the
                // Tunneled env routes through --proxy-server AND shares the exact cookie jar!
                assert!(mgr
                    .get_mut()
                    .shutdown_direct_env_and_wait(DEFAULT_ENV_SHUTDOWN_TIMEOUT));
                let mut tun_spec = TabWebViewSpec::new("t-tun", "ws-default");
                tun_spec.use_tunneled_env = true;
                tun_spec.proxy_port = port;
                let t_tun = mgr
                    .get_mut()
                    .create_tab_webview(host.hwnd(), tun_spec)
                    .expect("create tunneled tab on shared UDF");
                assert!(t_tun.is_tunneled());
                assert!(!t_tun.is_private());
                wait_nav(
                    &t_tun,
                    &format!("http://127.0.0.1:{port}/check?stage=tunneled_shared"),
                );
                t_tun.close();
                drop(t_tun);
                mgr.shutdown(DEFAULT_ENV_SHUTDOWN_TIMEOUT);
            }
            other => panic!("unknown child mode: {other}"),
        }

        drop(host);
        std::process::exit(0);
    }

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let received: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let rec_srv = Arc::clone(&received);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);
    listener.set_nonblocking(true).unwrap();

    let srv = std::thread::spawn(move || {
        while !stop_flag.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let raw_target = req
                        .lines()
                        .next()
                        .unwrap_or("")
                        .split_whitespace()
                        .nth(1)
                        .unwrap_or("/");
                    // Normalize proxy-form (`http://127.0.0.1:<port>/path`) and origin-form (`/path`)
                    let path = if let Some(rest) = raw_target.strip_prefix("http://") {
                        rest.find('/').map(|i| &rest[i..]).unwrap_or("/")
                    } else {
                        raw_target
                    };
                    let cookie_hdr = req
                        .lines()
                        .find(|l| l.to_ascii_lowercase().starts_with("cookie:"))
                        .map(|l| l[7..].trim().to_string())
                        .unwrap_or_default();
                    if path.starts_with("/login") {
                        let body = "<html><body><script>localStorage.setItem('ls_auth','ls789');</script>OK</body></html>";
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nSet-Cookie: persistent_auth=secret123; Path=/; Max-Age=86400; SameSite=Lax\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    } else {
                        rec_srv
                            .lock()
                            .unwrap()
                            .push((path.to_string(), cookie_hdr.clone()));
                        let body = format!("<html><body>{cookie_hdr}</body></html>");
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });
    let mut srv_guard = ServerJoinGuard {
        stop,
        handle: Some(srv),
    };

    let root = TempDirGuard(
        std::env::temp_dir().join(format!("aether-persist-e2e-{}", uuid::Uuid::new_v4())),
    );
    let data_root = root.0.join("Profiles").join("shared-tabs");
    std::fs::create_dir_all(&data_root).unwrap();

    let exe = std::env::current_exe().unwrap();
    for mode in ["login_and_shutdown", "relaunch_verify_and_switch_tunnel"] {
        let out = std::process::Command::new(&exe)
            .arg("webview2_hooks::env_manager::tests::live_shared_tab_env_persists_cookies_across_restart_and_tunnel_switch")
            .arg("--ignored")
            .arg("--nocapture")
            .env("AETHER_PERSIST_CHILD", mode)
            .env("AETHER_PERSIST_DATA_ROOT", &data_root)
            .env("AETHER_PERSIST_PORT", port.to_string())
            .output()
            .expect("spawn child");
        assert!(
            out.status.success(),
            "child {mode} failed: stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    srv_guard.stop_and_join();

    let captured = received.lock().unwrap();
    let cookie_for = |stage: &str| {
        captured
            .iter()
            .find(|(p, _)| p == &format!("/check?stage={stage}"))
            .map(|(_, c)| c.as_str())
            .unwrap_or("<MISSING>")
    };
    assert_eq!(cookie_for("relaunch_default"), "persistent_auth=secret123");
    assert_eq!(cookie_for("ws_work"), "");
    assert_eq!(cookie_for("private"), "");
    assert_eq!(cookie_for("tunneled_shared"), "persistent_auth=secret123");
    assert!(root
        .0
        .join("WebView2Profile")
        .join("EBWebView")
        .join("Default")
        .is_dir());
}

#[cfg(target_os = "windows")]
#[test]
#[ignore]
fn live_tunnel_switch_with_chrome_webview_does_not_deadlock() {
    use super::{
        ChromeWebViewSpec, SharedTabEnvManager, TabEnvConfig, TabWebViewSpec,
        DEFAULT_ENV_SHUTDOWN_TIMEOUT,
    };
    use live_harness::{EnvShutdownGuard, TempDirGuard, TestHostWindow};
    use std::net::TcpListener;
    use std::time::Duration;
    use windows::core::w;

    let host = TestHostWindow::create(w!("tunnel-switch-test"));
    let root = TempDirGuard(
        std::env::temp_dir().join(format!("aether-tunnel-switch-e2e-{}", uuid::Uuid::new_v4())),
    );
    let data_root = root.0.join("Profiles").join("shared-tabs");
    std::fs::create_dir_all(&data_root).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind dummy proxy port");
    let proxy_port = listener.local_addr().unwrap().port();

    let mut mgr = EnvShutdownGuard(Some(SharedTabEnvManager::new(TabEnvConfig {
        data_root,
        enable_browser_extensions: true,
        ..TabEnvConfig::default()
    })));

    let chrome_spec = ChromeWebViewSpec {
        initial_url: String::new(),
        ..ChromeWebViewSpec::default()
    };
    let chrome_wv = mgr
        .get_mut()
        .create_chrome_webview(host.hwnd(), chrome_spec)
        .expect("create_chrome_webview");
    assert!(mgr.get_mut().has_chrome_env());
    assert_eq!(mgr.get_mut().live_chrome_controller_count(), 1);
    assert!(!mgr.get_mut().has_direct_env());
    assert_eq!(mgr.get_mut().live_direct_controller_count(), 0);

    let t_direct = mgr
        .get_mut()
        .create_tab_webview(host.hwnd(), TabWebViewSpec::new("t-direct", "ws-default"))
        .expect("create direct tab");
    assert!(mgr.get_mut().has_direct_env());
    assert_eq!(mgr.get_mut().live_direct_controller_count(), 1);
    assert_eq!(mgr.get_mut().live_chrome_controller_count(), 1);

    // Close the direct tab while chrome_webview stays open on its isolated chrome_env
    t_direct.close();
    drop(t_direct);
    assert_eq!(mgr.get_mut().live_direct_controller_count(), 0);
    assert_eq!(mgr.get_mut().live_chrome_controller_count(), 1);

    // Reconciling Direct -> Tunneled cleanly releases direct_env while chrome_webview stays live
    assert!(mgr
        .get_mut()
        .shutdown_direct_env_and_wait(DEFAULT_ENV_SHUTDOWN_TIMEOUT));
    assert!(!mgr.get_mut().has_direct_env());
    assert!(mgr.get_mut().has_chrome_env());

    // Creating a tunneled tab succeeds cleanly on shared primary_user_data_dir without deadlocking
    let mut tun_spec = TabWebViewSpec::new("t-tunneled", "ws-default");
    tun_spec.use_tunneled_env = true;
    tun_spec.proxy_port = proxy_port;
    let t_tun = mgr
        .get_mut()
        .create_tab_webview(host.hwnd(), tun_spec)
        .expect("create tunneled tab while chrome_webview is live");
    assert!(t_tun.is_tunneled());
    assert!(mgr.get_mut().has_tunneled_env());
    assert!(!mgr.get_mut().has_direct_env());
    assert!(mgr.get_mut().has_chrome_env());
    assert_eq!(mgr.get_mut().live_tunneled_controller_count(), 1);
    assert_eq!(mgr.get_mut().live_chrome_controller_count(), 1);

    // Switch back Tunneled -> Direct
    t_tun.close();
    drop(t_tun);
    assert!(mgr
        .get_mut()
        .shutdown_tunneled_env_and_wait(DEFAULT_ENV_SHUTDOWN_TIMEOUT));
    assert!(!mgr.get_mut().has_tunneled_env());
    assert!(mgr.get_mut().has_chrome_env());

    let t_direct_2 = mgr
        .get_mut()
        .create_tab_webview(host.hwnd(), TabWebViewSpec::new("t-direct-2", "ws-default"))
        .expect("recreate direct tab while chrome_webview stays isolated");
    assert!(!t_direct_2.is_tunneled());
    assert!(mgr.get_mut().has_direct_env());
    t_direct_2.close();
    drop(t_direct_2);

    chrome_wv.close();
    drop(chrome_wv);
    assert_eq!(mgr.get_mut().live_direct_controller_count(), 0);
    assert_eq!(mgr.get_mut().live_chrome_controller_count(), 0);
    mgr.shutdown(Duration::from_millis(2500));
    drop(listener);
}

#[cfg(target_os = "windows")]
#[test]
#[ignore]
fn live_private_tab_tunneled_proxy_auth_connects_cleanly() {
    use super::{
        AetherWebView, ChromeWebViewSpec, SharedTabEnvManager, TabEnvConfig, TabWebViewSpec,
        DEFAULT_ENV_SHUTDOWN_TIMEOUT,
    };
    use crate::webview2_hooks::tab_hooks::{
        challenge_matches_proxy_realm, proxy_auth_username_for_workspace, uri_matches_local_proxy,
    };
    use aether_tunnel::{TunnelManager, TunnelMode, TunnelRuntimeConfig};
    use live_harness::{
        pump_until, EnvShutdownGuard, ServerJoinGuard, TempDirGuard, TestHostWindow,
        TunnelShutdownGuard,
    };
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    };
    use std::time::Duration;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2NavigationCompletedEventArgs2, ICoreWebView2_10,
        COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN,
    };
    use webview2_com::{
        take_pwstr, BasicAuthenticationRequestedEventHandler, NavigationCompletedEventHandler,
        NavigationStartingEventHandler,
    };
    use windows::core::{w, Interface, HSTRING, PWSTR};

    let host = TestHostWindow::create(w!("priv-tun-test"));

    type NavOutcome = (bool, i32, i32, String);

    fn attach_proxy_auth_and_wait_nav(
        awv: &AetherWebView,
        workspace_id: &str,
        proxy_port: u16,
        auth_realm: &str,
        auth_password: &str,
        url: &str,
    ) -> NavOutcome {
        use crate::webview2_hooks::navigation_gate::{
            should_ignore_superseded_nav_failure, LocalProxyAuthRetryState,
        };

        let core = awv.core_webview2();
        let retry_state = Arc::new(Mutex::new(LocalProxyAuthRetryState::default()));
        let latest_nav_id = Arc::new(Mutex::new(0u64));

        let ws_start = workspace_id.to_string();
        let latest_nav_start = Arc::clone(&latest_nav_id);
        let retry_start = Arc::clone(&retry_state);
        let start_handler =
            NavigationStartingEventHandler::create(Box::new(move |_sender, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                // SAFETY: Reads navigation ID, user-initiated flag, and URI from live `NavigationStarting` args on the UI STA thread.
                let (nav_id, is_user_initiated, uri) = unsafe {
                    let mut nav_id = 0u64;
                    let _ = args.NavigationId(&mut nav_id);
                    let mut user_init = windows::core::BOOL(0);
                    let _ = args.IsUserInitiated(&mut user_init);
                    let mut uri_raw = PWSTR::null();
                    let uri = if args.Uri(&mut uri_raw).is_ok() {
                        take_pwstr(uri_raw)
                    } else {
                        String::new()
                    };
                    (nav_id, user_init.as_bool(), uri)
                };
                eprintln!("[nav-start] ws={ws_start} nav_id={nav_id} uri={uri}");
                if let Ok(mut g) = latest_nav_start.lock() {
                    *g = nav_id;
                }
                if let Ok(mut st) = retry_start.lock() {
                    st.note_main_frame_nav_starting(nav_id, is_user_initiated);
                }
                Ok(())
            }));
        let mut start_tok = 0i64;
        // SAFETY: Registers a temporary `NavigationStarting` listener on a live test WebView2.
        unsafe {
            let _ = core.add_NavigationStarting(&start_handler, &mut start_tok);
        }

        let ws_auth = workspace_id.to_string();
        let realm_owned = auth_realm.to_string();
        let pass_owned = auth_password.to_string();
        let user_owned = proxy_auth_username_for_workspace(workspace_id);
        let retry_auth = Arc::clone(&retry_state);
        let mut auth_tok = 0i64;
        let core10_opt = core.cast::<ICoreWebView2_10>().ok();
        if let Some(ref core10) = core10_opt {
            let auth_handler = BasicAuthenticationRequestedEventHandler::create(Box::new(
                move |_sender, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    // SAFETY: Reads challenge URI/realm and writes response credentials on live WebView2 event args on the UI STA thread.
                    let (uri, challenge) = unsafe {
                        let mut uri_raw = PWSTR::null();
                        let uri = if args.Uri(&mut uri_raw).is_ok() {
                            take_pwstr(uri_raw)
                        } else {
                            String::new()
                        };
                        let mut challenge_raw = PWSTR::null();
                        let challenge = if args.Challenge(&mut challenge_raw).is_ok() {
                            take_pwstr(challenge_raw)
                        } else {
                            String::new()
                        };
                        (uri, challenge)
                    };
                    let uri_ok = uri_matches_local_proxy(&uri, proxy_port);
                    let realm_ok = challenge_matches_proxy_realm(&challenge, &realm_owned);
                    eprintln!(
                        "[auth] ws={ws_auth} uri={uri:?} uri_ok={uri_ok} challenge={challenge:?} realm_ok={realm_ok} user={user_owned}"
                    );
                    if uri_ok && realm_ok {
                        // SAFETY: Sets Basic auth response credentials on live event args on the UI STA thread.
                        unsafe {
                            if let Ok(resp) = args.Response() {
                                let user_ok = resp
                                    .SetUserName(&HSTRING::from(user_owned.as_str()))
                                    .is_ok();
                                let pass_ok = resp
                                    .SetPassword(&HSTRING::from(pass_owned.as_str()))
                                    .is_ok();
                                if user_ok && pass_ok {
                                    if let Ok(mut st) = retry_auth.lock() {
                                        let _ = st.record_answered_for_active_nav();
                                    }
                                }
                            }
                        }
                    }
                    Ok(())
                },
            ));
            // SAFETY: Subscribes to `BasicAuthenticationRequested` on a live test `ICoreWebView2_10`.
            unsafe {
                let _ = core10.add_BasicAuthenticationRequested(&auth_handler, &mut auth_tok);
            }
        } else {
            eprintln!("[auth] ws={workspace_id} ICoreWebView2_10 cast failed!");
        }

        let result: Arc<Mutex<Option<NavOutcome>>> = Arc::new(Mutex::new(None));
        let res_cb = Arc::clone(&result);
        let ws_nav = workspace_id.to_string();
        let url_nav = url.to_string();
        let retry_nav = Arc::clone(&retry_state);
        let latest_nav_done = Arc::clone(&latest_nav_id);
        let nav_handler = NavigationCompletedEventHandler::create(Box::new(move |sender, args| {
            let (Some(sender), Some(args)) = (sender, args) else {
                return Ok(());
            };
            // SAFETY: Reads navigation outcome fields from live WebView2 event args on the UI STA thread.
            let (nav_id, ok, web_err, http_status, src) = unsafe {
                let mut nav_id = 0u64;
                let _ = args.NavigationId(&mut nav_id);
                let mut is_ok = windows::core::BOOL(0);
                let _ = args.IsSuccess(&mut is_ok);
                let mut status = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
                let _ = args.WebErrorStatus(&mut status);
                let mut http_status: i32 = 0;
                if let Ok(args2) = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
                    let _ = args2.HttpStatusCode(&mut http_status);
                }
                let mut src_raw = PWSTR::null();
                let src = if sender.Source(&mut src_raw).is_ok() {
                    take_pwstr(src_raw)
                } else {
                    String::new()
                };
                (nav_id, is_ok.as_bool(), status.0, http_status, src)
            };
            eprintln!(
                "[nav] ws={ws_nav} nav_id={nav_id} url={url_nav} ok={ok} web_err={web_err} http={http_status} src={src}"
            );
            let latest = latest_nav_done.lock().map(|g| *g).unwrap_or(0);
            if !ok && should_ignore_superseded_nav_failure(nav_id, latest) {
                eprintln!("[nav] ignored superseded nav_id={nav_id} (latest={latest})");
                return Ok(());
            }
            if !ok
                && retry_nav
                    .lock()
                    .ok()
                    .is_some_and(|mut st| st.should_suppress_nav_failure_for_nav(web_err, nav_id))
            {
                eprintln!("[nav] suppressed transient web_err=18 (awaiting retry)");
                return Ok(());
            }
            if let Ok(mut st) = retry_nav.lock() {
                st.note_navigation_finished();
            }
            let mut guard = res_cb.lock().unwrap();
            if guard.is_none() {
                *guard = Some((ok, web_err, http_status, src));
            }
            Ok(())
        }));
        let mut nav_tok = 0i64;
        // SAFETY: Registers a temporary `NavigationCompleted` listener on a live test WebView2.
        unsafe {
            let _ = core.add_NavigationCompleted(&nav_handler, &mut nav_tok);
        }

        awv.load_url(url).expect("load_url");
        let completed = pump_until(Duration::from_secs(15), || result.lock().unwrap().is_some());

        // SAFETY: Removes temporary event handlers registered above.
        unsafe {
            let _ = core.remove_NavigationStarting(start_tok);
            let _ = core.remove_NavigationCompleted(nav_tok);
            if let Some(ref core10) = core10_opt {
                if auth_tok != 0 {
                    let _ = core10.remove_BasicAuthenticationRequested(auth_tok);
                }
            }
        }

        if !completed {
            eprintln!("[nav] ws={workspace_id} url={url} TIMEOUT (15s)");
            (false, -1, 0, String::new())
        } else {
            result.lock().unwrap().clone().unwrap()
        }
    }

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local http server");
    let http_port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let received_paths: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let rec_srv = Arc::clone(&received_paths);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);

    let srv = std::thread::spawn(move || {
        while !stop_flag.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let raw_target = req
                        .lines()
                        .next()
                        .unwrap_or("")
                        .split_whitespace()
                        .nth(1)
                        .unwrap_or("/");
                    let path = if let Some(rest) = raw_target.strip_prefix("http://") {
                        rest.find('/').map(|i| &rest[i..]).unwrap_or("/")
                    } else {
                        raw_target
                    };
                    rec_srv.lock().unwrap().push(path.to_string());
                    let body = format!("<html><body>ok:{path}</body></html>");
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });

    let mut srv_guard = ServerJoinGuard {
        stop,
        handle: Some(srv),
    };

    let root = TempDirGuard(
        std::env::temp_dir().join(format!("aether-priv-tun-e2e-{}", uuid::Uuid::new_v4())),
    );
    let data_root = root.0.join("Profiles").join("shared-tabs");
    std::fs::create_dir_all(&data_root).unwrap();
    std::fs::create_dir_all(
        root.0
            .join("WebView2Profile")
            .join("EBWebView")
            .join("Default"),
    )
    .unwrap();

    let tunnel_cfg = TunnelRuntimeConfig {
        mode: "fast-dpi".into(),
        auto_connect_on_start: true,
        dpi_split_sni: true,
        dpi_chunk_size: 1,
        block_lan_in_tor: false,
        tor_exit_country: String::new(),
        tor_bridges: Vec::new(),
        custom_proxy_url: String::new(),
    };
    let tunnel = TunnelShutdownGuard(Some(
        TunnelManager::start_with_preferred_port(
            &root.0,
            TunnelMode::FastDpi,
            tunnel_cfg,
            "cloudflare",
            "",
            Arc::new(|_| {}),
            None,
        )
        .expect("start FastDpi TunnelManager"),
    ));
    tunnel.get().set_doh_enabled(true);
    let auth_realm = format!("aether-{}", uuid::Uuid::new_v4());
    let auth_password = uuid::Uuid::new_v4().to_string();
    tunnel.get().set_proxy_auth_credentials(
        Some(format!("aether:{auth_password}")),
        Some(auth_realm.clone()),
    );
    let proxy_port = tunnel.get().proxy_port();
    assert!(proxy_port > 0, "expected non-zero loopback proxy port");
    eprintln!("[setup] http_port={http_port} proxy_port={proxy_port}");

    let mut mgr = EnvShutdownGuard(Some(SharedTabEnvManager::new(TabEnvConfig {
        data_root,
        enable_browser_extensions: true,
        ..TabEnvConfig::default()
    })));

    let chrome_wv = mgr
        .get_mut()
        .create_chrome_webview(
            host.hwnd(),
            ChromeWebViewSpec {
                initial_url: String::new(),
                ..ChromeWebViewSpec::default()
            },
        )
        .expect("create_chrome_webview");

    let mut outcomes: Vec<(&'static str, String, NavOutcome)> = Vec::new();

    // Scenario A: Cold-start Private Tab first
    eprintln!("=== Scenario A: Cold-start Private Tab first ===");
    let mut spec_a = TabWebViewSpec::new("t-priv-cold", "ws-private");
    spec_a.is_private = true;
    spec_a.use_tunneled_env = true;
    spec_a.proxy_port = proxy_port;
    let t_a = mgr
        .get_mut()
        .create_tab_webview(host.hwnd(), spec_a)
        .expect("create t-priv-cold");
    let url_a1 = format!("http://127.0.0.1:{http_port}/priv-cold");
    outcomes.push((
        "A-local-http",
        url_a1.clone(),
        attach_proxy_auth_and_wait_nav(
            &t_a,
            "ws-private",
            proxy_port,
            &auth_realm,
            &auth_password,
            &url_a1,
        ),
    ));
    let url_a2 = format!("http://127.0.0.1:{http_port}/fixture/priv-cold-2");
    outcomes.push((
        "A-loopback-fixture",
        url_a2.clone(),
        attach_proxy_auth_and_wait_nav(
            &t_a,
            "ws-private",
            proxy_port,
            &auth_realm,
            &auth_password,
            &url_a2,
        ),
    ));
    t_a.close();
    drop(t_a);

    // Scenario B: Normal Tab (keep open while Scenario C runs)
    eprintln!("=== Scenario B: Normal Tab ===");
    let mut spec_b = TabWebViewSpec::new("t-norm", "ws-default");
    spec_b.is_private = false;
    spec_b.use_tunneled_env = true;
    spec_b.proxy_port = proxy_port;
    let t_b = mgr
        .get_mut()
        .create_tab_webview(host.hwnd(), spec_b)
        .expect("create t-norm");
    let url_b1 = format!("http://127.0.0.1:{http_port}/normal");
    outcomes.push((
        "B-local-http",
        url_b1.clone(),
        attach_proxy_auth_and_wait_nav(
            &t_b,
            "ws-default",
            proxy_port,
            &auth_realm,
            &auth_password,
            &url_b1,
        ),
    ));
    let url_b2 = format!("http://127.0.0.1:{http_port}/fixture/normal-2");
    outcomes.push((
        "B-loopback-fixture",
        url_b2.clone(),
        attach_proxy_auth_and_wait_nav(
            &t_b,
            "ws-default",
            proxy_port,
            &auth_realm,
            &auth_password,
            &url_b2,
        ),
    ));

    // Scenario C: Private Tab while Normal Tab is live on same tunneled_env
    eprintln!("=== Scenario C: Private Tab while Normal Tab is live ===");
    let mut spec_c = TabWebViewSpec::new("t-priv-live", "ws-private");
    spec_c.is_private = true;
    spec_c.use_tunneled_env = true;
    spec_c.proxy_port = proxy_port;
    let t_c = mgr
        .get_mut()
        .create_tab_webview(host.hwnd(), spec_c)
        .expect("create t-priv-live");
    let url_c1 = format!("http://127.0.0.1:{http_port}/priv-live");
    outcomes.push((
        "C-local-http",
        url_c1.clone(),
        attach_proxy_auth_and_wait_nav(
            &t_c,
            "ws-private",
            proxy_port,
            &auth_realm,
            &auth_password,
            &url_c1,
        ),
    ));
    let url_c2 = format!("http://127.0.0.1:{http_port}/fixture/priv-live-2");
    outcomes.push((
        "C-loopback-fixture",
        url_c2.clone(),
        attach_proxy_auth_and_wait_nav(
            &t_c,
            "ws-private",
            proxy_port,
            &auth_realm,
            &auth_password,
            &url_c2,
        ),
    ));
    t_c.close();
    drop(t_c);

    // Scenario D: Private Window style tab (ws-default + is_private = true)
    eprintln!("=== Scenario D: Private Window style tab (ws-default + is_private=true) ===");
    let mut spec_d = TabWebViewSpec::new("t-priv-win", "ws-default");
    spec_d.is_private = true;
    spec_d.use_tunneled_env = true;
    spec_d.proxy_port = proxy_port;
    let t_d = mgr
        .get_mut()
        .create_tab_webview(host.hwnd(), spec_d)
        .expect("create t-priv-win");
    let url_d1 = format!("http://127.0.0.1:{http_port}/fixture/priv-win");
    outcomes.push((
        "D-loopback-fixture",
        url_d1.clone(),
        attach_proxy_auth_and_wait_nav(
            &t_d,
            "ws-default",
            proxy_port,
            &auth_realm,
            &auth_password,
            &url_d1,
        ),
    ));
    t_d.close();
    drop(t_d);

    // Scenario E: Fail-closed wrong password on private tab
    eprintln!("=== Scenario E: Fail-closed wrong password ===");
    let mut spec_e = TabWebViewSpec::new("t-priv-wrong-pw", "ws-private");
    spec_e.is_private = true;
    spec_e.use_tunneled_env = true;
    spec_e.proxy_port = proxy_port;
    let t_e = mgr
        .get_mut()
        .create_tab_webview(host.hwnd(), spec_e)
        .expect("create t-priv-wrong-pw");
    let wrong_pw_outcome = attach_proxy_auth_and_wait_nav(
        &t_e,
        "ws-private",
        proxy_port,
        &auth_realm,
        "wrong-password",
        &format!("http://127.0.0.1:{http_port}/wrong-pw"),
    );
    t_e.close();
    drop(t_e);

    eprintln!("[tunnel] status={:?}", tunnel.get().status());
    eprintln!(
        "[http] received_paths={:?}",
        *received_paths.lock().unwrap()
    );
    eprintln!("[scenario-e] wrong_pw_outcome={wrong_pw_outcome:?}");

    t_b.close();
    drop(t_b);
    chrome_wv.close();
    drop(chrome_wv);
    mgr.shutdown(DEFAULT_ENV_SHUTDOWN_TIMEOUT);
    drop(tunnel);
    srv_guard.stop_and_join();

    let failures: Vec<_> = outcomes
        .iter()
        .filter(|(_, expected_url, (ok, _, http, src))| {
            !*ok || *http != 200 || src.trim_end_matches('/') != expected_url.trim_end_matches('/')
        })
        .collect();
    assert!(
        failures.is_empty(),
        "one or more navigations failed: {failures:?}; all={outcomes:?}"
    );
    assert!(
        !wrong_pw_outcome.0 && wrong_pw_outcome.1 == 18,
        "expected Scenario E (wrong password) to fail closed with ok=false, web_err=18; got {wrong_pw_outcome:?}"
    );
}
