//! Unit tests and ignored live WebView2 integration tests for `env_manager`.
//!
//! The two `#[ignore]` live WebView2 tests stay directly in `env_manager::tests` so their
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
    assert!(!mgr.invalidate_direct_env_if_exited());
    assert!(!mgr.invalidate_tunneled_env_if_exited());
    assert!(!mgr.invalidate_chrome_env_if_exited());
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
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    };
    use std::time::{Duration, Instant};
    use webview2_com::NavigationCompletedEventHandler;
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

    fn create_hidden_host() -> HWND {
        // SAFETY: Creates a hidden test window on the current thread using valid static strings.
        unsafe {
            let cls = w!("AETHER_PERSIST_TEST_HOST");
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
                w!("persist-test"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                400,
                300,
                None,
                None,
                Some(hinst),
                None,
            )
            .expect("CreateWindowExW")
        }
    }

    fn pump_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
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
        let host = create_hidden_host();
        let mut mgr = SharedTabEnvManager::new(TabEnvConfig {
            data_root,
            enable_browser_extensions: true,
            ..TabEnvConfig::default()
        });

        match mode.as_str() {
            "login_and_shutdown" => {
                let t1 = mgr
                    .create_tab_webview(host, TabWebViewSpec::new("t1", "ws-default"))
                    .expect("create t1");
                assert!(!t1.is_private());
                assert_eq!(mgr.live_direct_controller_count(), 1);
                wait_nav(&t1, &format!("http://127.0.0.1:{port}/login"));
                pump_until(Duration::from_millis(200), || false);
                t1.close();
                drop(t1);
                assert_eq!(mgr.live_direct_controller_count(), 0);
                mgr.shutdown_all_and_wait(DEFAULT_ENV_SHUTDOWN_TIMEOUT);
            }
            "relaunch_verify_and_switch_tunnel" => {
                // 1. Default workspace tab after restart sees persisted cookie & localStorage
                let t_def = mgr
                    .create_tab_webview(host, TabWebViewSpec::new("t-def", "ws-default"))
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
                    .create_tab_webview(host, TabWebViewSpec::new("t-work", "ws-work"))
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
                    .create_tab_webview(host, priv_spec)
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
                assert!(mgr.shutdown_direct_env_and_wait(DEFAULT_ENV_SHUTDOWN_TIMEOUT));
                let mut tun_spec = TabWebViewSpec::new("t-tun", "ws-default");
                tun_spec.use_tunneled_env = true;
                tun_spec.proxy_port = port;
                let t_tun = mgr
                    .create_tab_webview(host, tun_spec)
                    .expect("create tunneled tab on shared UDF");
                assert!(t_tun.is_tunneled());
                assert!(!t_tun.is_private());
                wait_nav(
                    &t_tun,
                    &format!("http://127.0.0.1:{port}/check?stage=tunneled_shared"),
                );
                t_tun.close();
                drop(t_tun);
                mgr.shutdown_all_and_wait(DEFAULT_ENV_SHUTDOWN_TIMEOUT);
            }
            other => panic!("unknown child mode: {other}"),
        }

        // SAFETY: Destroys the hidden test host window created above.
        unsafe {
            let _ = DestroyWindow(host);
        }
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

    let root = std::env::temp_dir().join(format!("aether-persist-e2e-{}", uuid::Uuid::new_v4()));
    let data_root = root.join("Profiles").join("shared-tabs");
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

    stop.store(true, Ordering::Relaxed);
    let _ = srv.join();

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
        .join("WebView2Profile")
        .join("EBWebView")
        .join("Default")
        .is_dir());

    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(target_os = "windows")]
#[test]
#[ignore]
fn live_tunnel_switch_with_chrome_webview_does_not_deadlock() {
    use super::{
        ChromeWebViewSpec, SharedTabEnvManager, TabEnvConfig, TabWebViewSpec,
        DEFAULT_ENV_SHUTDOWN_TIMEOUT,
    };
    use std::net::TcpListener;
    use std::time::Duration;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Gdi::HBRUSH;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW, HCURSOR, HICON,
        WINDOW_EX_STYLE, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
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

    let cls = w!("AETHER_TUNNEL_SWITCH_TEST_HOST");
    // SAFETY: Registers a test window class and creates a hidden host HWND destroyed by `Cleanup::drop`.
    let host = unsafe {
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
            w!("tunnel-switch-test"),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            400,
            300,
            None,
            None,
            Some(hinst),
            None,
        )
        .expect("CreateWindowExW")
    };

    struct Cleanup {
        host: HWND,
        root: std::path::PathBuf,
    }
    impl Drop for Cleanup {
        fn drop(&mut self) {
            // SAFETY: Destroys the hidden test host HWND owned by `Cleanup`.
            unsafe {
                let _ = DestroyWindow(self.host);
            }
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    let root =
        std::env::temp_dir().join(format!("aether-tunnel-switch-e2e-{}", uuid::Uuid::new_v4()));
    let data_root = root.join("Profiles").join("shared-tabs");
    std::fs::create_dir_all(&data_root).unwrap();
    let _cleanup = Cleanup {
        host,
        root: root.clone(),
    };

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind dummy proxy port");
    let proxy_port = listener.local_addr().unwrap().port();

    let mut mgr = SharedTabEnvManager::new(TabEnvConfig {
        data_root,
        enable_browser_extensions: true,
        ..TabEnvConfig::default()
    });

    let chrome_spec = ChromeWebViewSpec {
        initial_url: String::new(),
        ..ChromeWebViewSpec::default()
    };
    let chrome_wv = mgr
        .create_chrome_webview(host, chrome_spec)
        .expect("create_chrome_webview");
    assert!(mgr.has_chrome_env());
    assert_eq!(mgr.live_chrome_controller_count(), 1);
    assert!(!mgr.has_direct_env());
    assert_eq!(mgr.live_direct_controller_count(), 0);

    let t_direct = mgr
        .create_tab_webview(host, TabWebViewSpec::new("t-direct", "ws-default"))
        .expect("create direct tab");
    assert!(mgr.has_direct_env());
    assert_eq!(mgr.live_direct_controller_count(), 1);
    assert_eq!(mgr.live_chrome_controller_count(), 1);

    // Close the direct tab while chrome_webview stays open on its isolated chrome_env
    t_direct.close();
    drop(t_direct);
    assert_eq!(mgr.live_direct_controller_count(), 0);
    assert_eq!(mgr.live_chrome_controller_count(), 1);

    // Reconciling Direct -> Tunneled cleanly releases direct_env while chrome_webview stays live
    assert!(mgr.shutdown_direct_env_and_wait(DEFAULT_ENV_SHUTDOWN_TIMEOUT));
    assert!(!mgr.has_direct_env());
    assert!(mgr.has_chrome_env());

    // Creating a tunneled tab succeeds cleanly on shared primary_user_data_dir without deadlocking
    let mut tun_spec = TabWebViewSpec::new("t-tunneled", "ws-default");
    tun_spec.use_tunneled_env = true;
    tun_spec.proxy_port = proxy_port;
    let t_tun = mgr
        .create_tab_webview(host, tun_spec)
        .expect("create tunneled tab while chrome_webview is live");
    assert!(t_tun.is_tunneled());
    assert!(mgr.has_tunneled_env());
    assert!(!mgr.has_direct_env());
    assert!(mgr.has_chrome_env());
    assert_eq!(mgr.live_tunneled_controller_count(), 1);
    assert_eq!(mgr.live_chrome_controller_count(), 1);

    // Switch back Tunneled -> Direct
    t_tun.close();
    drop(t_tun);
    assert!(mgr.shutdown_tunneled_env_and_wait(DEFAULT_ENV_SHUTDOWN_TIMEOUT));
    assert!(!mgr.has_tunneled_env());
    assert!(mgr.has_chrome_env());

    let t_direct_2 = mgr
        .create_tab_webview(host, TabWebViewSpec::new("t-direct-2", "ws-default"))
        .expect("recreate direct tab while chrome_webview stays isolated");
    assert!(!t_direct_2.is_tunneled());
    assert!(mgr.has_direct_env());
    t_direct_2.close();
    drop(t_direct_2);

    chrome_wv.close();
    drop(chrome_wv);
    assert_eq!(mgr.live_direct_controller_count(), 0);
    assert_eq!(mgr.live_chrome_controller_count(), 0);
    mgr.shutdown_all_and_wait(Duration::from_millis(2500));
    drop(listener);
}
