//! Unit tests for `env_manager` profile naming, storage layout, args, protocol guards, and message pumping.

use super::super::profile::{is_custom_protocol_request_uri, rewrite_custom_protocol_url};
use super::super::{
    build_direct_env_args, build_tunneled_env_args, controller_profile_name_for_options,
    env_custom_schemes, profile_name_for_tab, resolve_com_completion,
    resolve_shared_tab_storage_layout, sanitize_profile_name, should_release_managed_env,
    ChromeWebViewSpec, CustomSchemeConfig, ManagedEnvKind, SharedTabEnvManager, TabEnvConfig,
    TabWebViewSpec, CHROME_PROFILE_NAME, MAX_PUMP_MSGS_PER_SLICE,
};
use aether_core::models::ShieldConfig;
use std::collections::HashSet;

#[test]
fn profile_name_sanitization_enforces_webview2_rules_and_avoids_collisions() {
    assert_eq!(sanitize_profile_name("ws-default"), "ws-default");
    assert_eq!(sanitize_profile_name("personal"), "ws-personal");
    assert_eq!(sanitize_profile_name(""), "ws-default");

    let a = sanitize_profile_name("Work / Dev 🌟");
    let b = sanitize_profile_name("Work : Dev 🚀");
    assert_ne!(a, b);
    for name in [&a, &b] {
        assert!(name.starts_with("ws-"));
        assert!(name.len() <= 64);
        assert!(name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'));
    }

    let long_a = format!("ws-{}", "a".repeat(80));
    let long_b = format!("ws-{}b", "a".repeat(79));
    let sa = sanitize_profile_name(&long_a);
    let sb = sanitize_profile_name(&long_b);
    assert!(sa.len() <= 64);
    assert!(sb.len() <= 64);
    assert_ne!(sa, sb);

    assert_eq!(profile_name_for_tab("personal", true), "ws-private");
    assert_eq!(profile_name_for_tab("personal", false), "ws-personal");
}

#[test]
fn workspace_profile_names_are_deterministic_and_isolate_default_and_private() {
    // Repeated resolutions across simulated restarts produce byte-identical profile names.
    for _ in 0..5 {
        assert_eq!(profile_name_for_tab("ws-default", false), "ws-default");
        assert_eq!(profile_name_for_tab("ws-work", false), "ws-work");
        assert_eq!(profile_name_for_tab("ws-research", false), "ws-research");
        assert_eq!(profile_name_for_tab("sidebar", false), "ws-sidebar");
        assert_eq!(
            profile_name_for_tab("Custom Türkçe / Ü", false),
            profile_name_for_tab("Custom Türkçe / Ü", false)
        );
        assert_eq!(profile_name_for_tab("ws-default", true), "ws-private");
        assert_eq!(profile_name_for_tab("ws-work", true), "ws-private");
    }

    // Default Personal workspace uses WebView2's native Default profile (None) when enabled,
    // while non-default workspaces and private tabs NEVER collide with Default.
    assert_eq!(
        controller_profile_name_for_options("ws-default", false, true),
        None
    );
    assert_eq!(
        controller_profile_name_for_options("ws-default", false, false),
        Some("ws-default")
    );
    assert_eq!(
        controller_profile_name_for_options("ws-work", false, true),
        Some("ws-work")
    );
    assert_eq!(
        controller_profile_name_for_options("ws-personal", false, true),
        Some("ws-personal")
    );
    assert_eq!(
        controller_profile_name_for_options("ws-default", true, true),
        Some("ws-private")
    );
    assert_eq!(
        controller_profile_name_for_options("ws-private", true, true),
        Some("ws-private")
    );

    // Normal TabWebViewSpec never defaults to InPrivate mode.
    let normal_spec = TabWebViewSpec::new("tab-1", "ws-default");
    assert!(!normal_spec.is_private);
    assert!(!normal_spec.use_tunneled_env);
    assert_eq!(normal_spec.proxy_port, 0);
}

#[test]
fn shared_tab_storage_layout_preserves_v268_and_v300_profiles_non_destructively() {
    let sandbox = std::env::temp_dir().join(format!("aether-udf-layout-{}", uuid::Uuid::new_v4()));

    // Case 1: Upgrading directly from v2.6.8 (WebView2Profile\EBWebView\Default exists)
    let app_v2 = sandbox.join("v2-upgrade");
    let v2_default = app_v2
        .join("WebView2Profile")
        .join("EBWebView")
        .join("Default");
    std::fs::create_dir_all(&v2_default).unwrap();
    std::fs::write(v2_default.join("Cookies"), b"v268-cookie-sentinel").unwrap();
    let data_root_v2 = app_v2.join("Profiles").join("shared-tabs");
    let layout_v2 = resolve_shared_tab_storage_layout(&data_root_v2);
    assert_eq!(
        layout_v2.primary_user_data_dir,
        app_v2.join("WebView2Profile")
    );
    assert_eq!(layout_v2.chrome_ui_dir, data_root_v2.join("chrome-ui"));
    assert_ne!(layout_v2.chrome_ui_dir, layout_v2.primary_user_data_dir);
    assert_ne!(layout_v2.chrome_ui_dir, layout_v2.direct_fallback_dir);
    assert_ne!(layout_v2.chrome_ui_dir, layout_v2.tunneled_fallback_dir);
    assert!(layout_v2.default_ws_uses_default_profile);
    assert_eq!(
        layout_v2.tunneled_fallback_dir,
        data_root_v2.join("tunneled")
    );
    assert!(!layout_v2
        .tunneled_fallback_dir
        .to_string_lossy()
        .contains("tunneled-"));
    assert!(v2_default.join("Cookies").is_file());

    // Case 2: Upgraded from v2.6.8 -> broken v3.0.0 -> fixed v3.0.1 (BOTH dirs exist)
    let app_both = sandbox.join("v2-then-v3");
    let both_v2 = app_both
        .join("WebView2Profile")
        .join("EBWebView")
        .join("Default");
    let data_root_both = app_both.join("Profiles").join("shared-tabs");
    let both_v3 = data_root_both
        .join("direct")
        .join("EBWebView")
        .join("WV2Profile_ws-default");
    std::fs::create_dir_all(&both_v2).unwrap();
    std::fs::create_dir_all(&both_v3).unwrap();
    std::fs::write(both_v2.join("Cookies"), b"v268-cookies").unwrap();
    std::fs::write(both_v3.join("Cookies"), b"v300-cookies").unwrap();
    let layout_both = resolve_shared_tab_storage_layout(&data_root_both);
    assert_eq!(
        layout_both.primary_user_data_dir,
        app_both.join("WebView2Profile")
    );
    assert!(layout_both.default_ws_uses_default_profile);
    // Strictly non-destructive: neither legacy v2.6.8 nor v3.0.0 folders are deleted.
    assert!(both_v2.join("Cookies").is_file());
    assert!(both_v3.join("Cookies").is_file());

    // Case 3: Fresh v3.0.0 user (NO WebView2Profile, only Profiles\shared-tabs\direct\...\WV2Profile_ws-default)
    let app_v3 = sandbox.join("fresh-v3");
    let data_root_v3 = app_v3.join("Profiles").join("shared-tabs");
    let only_v3 = data_root_v3
        .join("direct")
        .join("EBWebView")
        .join("WV2Profile_ws-default");
    std::fs::create_dir_all(&only_v3).unwrap();
    let layout_v3 = resolve_shared_tab_storage_layout(&data_root_v3);
    assert_eq!(layout_v3.primary_user_data_dir, data_root_v3.join("direct"));
    assert!(!layout_v3.default_ws_uses_default_profile);

    // Case 4: Brand-new install (neither exists yet)
    let app_new = sandbox.join("brand-new");
    let data_root_new = app_new.join("Profiles").join("shared-tabs");
    let layout_new = resolve_shared_tab_storage_layout(&data_root_new);
    assert_eq!(
        layout_new.primary_user_data_dir,
        app_new.join("WebView2Profile")
    );
    assert!(layout_new.default_ws_uses_default_profile);

    // Memoized on SharedTabEnvManager across restarts
    let mgr1 = SharedTabEnvManager::new(TabEnvConfig {
        data_root: data_root_v2.clone(),
        ..TabEnvConfig::default()
    });
    let mgr2 = SharedTabEnvManager::new(TabEnvConfig {
        data_root: data_root_v2,
        ..TabEnvConfig::default()
    });
    assert_eq!(mgr1.storage_layout(), mgr2.storage_layout());
    assert_eq!(mgr1.live_chrome_controller_count(), 0);
    assert_eq!(mgr1.live_direct_controller_count(), 0);
    assert_eq!(mgr1.live_tunneled_controller_count(), 0);

    let _ = std::fs::remove_dir_all(&sandbox);
}

#[test]
fn direct_and_tunneled_env_args_separate_quic_and_proxy_routing() {
    let cfg = ShieldConfig::default();
    let direct = build_direct_env_args(&cfg, true, Some("--lang=en-US --enable-logging"));
    assert!(direct.contains("--enable-quic"));
    assert!(!direct.contains("--proxy-server="));
    assert!(!direct.contains("--disable-quic"));
    assert!(direct.contains("--lang=en-US"));
    assert!(!direct.contains("--enable-logging"));

    // Fail-closed when proxy_port == 0 for tunneled env
    assert!(build_tunneled_env_args(&cfg, true, 0, None).is_err());

    let tunneled = build_tunneled_env_args(&cfg, true, 49152, None).unwrap();
    assert!(tunneled.contains("--proxy-server=http://127.0.0.1:49152"));
    assert!(tunneled.contains("--disable-quic"));
    assert!(!tunneled.contains("--enable-quic"));
}

#[test]
fn custom_protocol_uri_matching_blocks_host_spoofing() {
    assert!(is_custom_protocol_request_uri(
        "https://aether-chrome.localhost/index.html",
        "https",
        "aether-chrome"
    ));
    assert!(!is_custom_protocol_request_uri(
        "https://aether-chrome.evil.com/index.html",
        "https",
        "aether-chrome"
    ));
    let mut protos = HashSet::new();
    protos.insert("aether-chrome".to_string());
    assert_eq!(
        rewrite_custom_protocol_url("aether-chrome://localhost/index.html", "https", &protos),
        "https://aether-chrome.localhost/index.html"
    );
    assert_eq!(
        rewrite_custom_protocol_url("https://example.com/", "https", &protos),
        "https://example.com/"
    );
}

#[test]
fn chrome_scheme_isolation_registers_only_on_chrome_env_and_isolates_chrome_profile() {
    let schemes = vec![CustomSchemeConfig {
        scheme_name: "aether-chrome".to_string(),
        treat_as_secure: true,
        has_authority_component: true,
        allowed_origins: Vec::new(),
    }];

    // Only the isolated chrome_env gets aether-chrome; Direct & Tunneled tab envs NEVER register it.
    assert_eq!(
        env_custom_schemes(ManagedEnvKind::Chrome, &schemes),
        schemes.as_slice()
    );
    assert!(env_custom_schemes(ManagedEnvKind::Direct, &schemes).is_empty());
    assert!(env_custom_schemes(ManagedEnvKind::Tunneled, &schemes).is_empty());

    // Chrome UI profile name is strictly "aether-chrome", never prefixed with "ws-",
    // and never collides with workspace or default tab profiles.
    assert_eq!(CHROME_PROFILE_NAME, "aether-chrome");
    assert!(!CHROME_PROFILE_NAME.starts_with("ws-"));
    let spoofed_ws = profile_name_for_tab("aether-chrome", false);
    assert_eq!(spoofed_ws, "ws-aether-chrome");
    assert_ne!(spoofed_ws, CHROME_PROFILE_NAME);
    assert_ne!(
        controller_profile_name_for_options(&spoofed_ws, false, true),
        Some(CHROME_PROFILE_NAME)
    );
    assert_ne!(
        controller_profile_name_for_options("ws-default", false, true),
        Some(CHROME_PROFILE_NAME)
    );
    assert_ne!(
        controller_profile_name_for_options("ws-default", true, true),
        Some(CHROME_PROFILE_NAME)
    );

    let chrome_spec = ChromeWebViewSpec::default();
    assert!(chrome_spec.z_order_bottom);
    assert!(chrome_spec.disable_reputation_checking);
    assert!(chrome_spec.expose_window_ipc);
    assert_eq!(
        chrome_spec.initial_url,
        "aether-chrome://localhost/index.html"
    );
}

#[test]
fn teardown_message_pump_slice_is_bounded_and_skips_paint() {
    assert_eq!(MAX_PUMP_MSGS_PER_SLICE, 64);

    #[cfg(target_os = "windows")]
    {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;
        use windows::core::{w, PCWSTR};
        use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
        use windows::Win32::Graphics::Gdi::{
            RedrawWindow, ValidateRect, HBRUSH, RDW_INTERNALPAINT,
        };
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, PostMessageW, PostQuitMessage,
            RegisterClassExW, HCURSOR, HICON, WINDOW_EX_STYLE, WM_APP, WM_PAINT, WNDCLASSEXW,
            WS_OVERLAPPEDWINDOW,
        };

        static PAINT_COUNT: AtomicUsize = AtomicUsize::new(0);
        static APP_MSG_COUNT: AtomicUsize = AtomicUsize::new(0);
        const TEST_APP_MSG: u32 = WM_APP + 17;

        /// Test window procedure counting `WM_PAINT` and `TEST_APP_MSG`.
        ///
        /// # Safety
        /// Invoked by Win32 message dispatch for the test window created below.
        unsafe extern "system" fn test_wnd_proc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            if msg == WM_PAINT {
                PAINT_COUNT.fetch_add(1, Ordering::SeqCst);
                let _ = ValidateRect(Some(hwnd), None);
                return LRESULT(0);
            }
            if msg == TEST_APP_MSG {
                APP_MSG_COUNT.fetch_add(1, Ordering::SeqCst);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }

        assert!(super::super::wait_for_browser_pid_exit(
            0,
            Duration::from_millis(10)
        ));
        assert!(super::super::wait_for_browser_pid_exit(
            u32::MAX,
            Duration::from_millis(10)
        ));

        // SAFETY: Runs an isolated Win32 test window on a dedicated test thread and destroys it before exit.
        std::thread::spawn(|| unsafe {
            PAINT_COUNT.store(0, Ordering::SeqCst);
            APP_MSG_COUNT.store(0, Ordering::SeqCst);

            let cls = w!("AETHER_PUMP_BOUND_TEST");
            let hinst = HINSTANCE(GetModuleHandleW(PCWSTR::null()).unwrap_or_default().0);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(test_wnd_proc),
                hInstance: hinst,
                hIcon: HICON::default(),
                hCursor: HCURSOR::default(),
                hbrBackground: HBRUSH::default(),
                lpszClassName: cls,
                ..Default::default()
            };
            let _ = RegisterClassExW(&wc);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                cls,
                w!("pump-test"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                100,
                100,
                None,
                None,
                Some(hinst),
                None,
            )
            .expect("CreateWindowExW");

            // Drain any initial window-creation posted messages before arming our test queue.
            let mut init_quit = None;
            let _ = super::super::win_lifecycle::pump_pending_messages(&mut init_quit);
            PAINT_COUNT.store(0, Ordering::SeqCst);
            APP_MSG_COUNT.store(0, Ordering::SeqCst);

            // Arm a pending internal WM_PAINT and post more than MAX_PUMP_MSGS_PER_SLICE
            // application messages; one pump slice must drain at most 64 posted messages
            // and must NEVER dispatch WM_PAINT.
            let _ = RedrawWindow(Some(hwnd), None, None, RDW_INTERNALPAINT);
            let extra = 10usize;
            for _ in 0..(MAX_PUMP_MSGS_PER_SLICE + extra) {
                PostMessageW(Some(hwnd), TEST_APP_MSG, WPARAM(0), LPARAM(0)).expect("PostMessageW");
            }

            let mut deferred_quit = None;
            let pumped1 = super::super::win_lifecycle::pump_pending_messages(&mut deferred_quit);
            assert!(deferred_quit.is_none());
            assert_eq!(pumped1, MAX_PUMP_MSGS_PER_SLICE);
            assert_eq!(
                APP_MSG_COUNT.load(Ordering::SeqCst),
                MAX_PUMP_MSGS_PER_SLICE
            );
            assert_eq!(PAINT_COUNT.load(Ordering::SeqCst), 0);

            let pumped2 = super::super::win_lifecycle::pump_pending_messages(&mut deferred_quit);
            assert_eq!(pumped2, extra);
            assert_eq!(
                APP_MSG_COUNT.load(Ordering::SeqCst),
                MAX_PUMP_MSGS_PER_SLICE + extra
            );
            assert_eq!(PAINT_COUNT.load(Ordering::SeqCst), 0);

            PostQuitMessage(42);
            super::super::win_lifecycle::pump_pending_messages(&mut deferred_quit);
            assert_eq!(deferred_quit, Some(42));

            let _ = DestroyWindow(hwnd);
        })
        .join()
        .expect("pump test thread panicked");
    }
}

#[test]
fn com_completion_errors_propagate_without_deadlock() {
    assert_eq!(resolve_com_completion(Ok(()), Some(42), "null"), Ok(42));
    assert_eq!(
        resolve_com_completion::<i32, &str>(Ok(()), None, "null"),
        Err("null")
    );
    assert_eq!(
        resolve_com_completion(Err("com-err"), Some(42), "null"),
        Err("com-err")
    );

    #[cfg(target_os = "windows")]
    {
        use std::sync::mpsc;
        use webview2_com::{
            CreateCoreWebView2ControllerCompletedHandler,
            CreateCoreWebView2EnvironmentCompletedHandler,
        };
        use windows::core::{Error as WinError, HRESULT};
        use windows::Win32::Foundation::E_POINTER;

        let err_hr = HRESULT(0x8007139Fu32 as i32);

        let (env_tx, env_rx) = mpsc::channel();
        let env_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
            move |error_code, environment| {
                let res =
                    resolve_com_completion(error_code, environment, WinError::from(E_POINTER));
                let _ = env_tx.send(res);
                Ok(())
            },
        ));
        // SAFETY: Directly invokes our test COM completion callback with a simulated failure HRESULT.
        let invoke_res = unsafe { env_handler.Invoke(err_hr, None) };
        assert!(invoke_res.is_ok(), "handler Invoke must return Ok(())");
        let received = env_rx
            .try_recv()
            .expect("environment handler must send error instead of leaving rx pending");
        assert_eq!(received.unwrap_err().code(), err_hr);

        let (ctrl_tx, ctrl_rx) = mpsc::channel();
        let ctrl_handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |error_code, controller| {
                let res = resolve_com_completion(error_code, controller, WinError::from(E_POINTER));
                let _ = ctrl_tx.send(res);
                Ok(())
            },
        ));
        // SAFETY: Directly invokes our test COM completion callback with a simulated failure HRESULT.
        let invoke_res = unsafe { ctrl_handler.Invoke(err_hr, None) };
        assert!(
            invoke_res.is_ok(),
            "controller handler Invoke must return Ok(())"
        );
        let received = ctrl_rx
            .try_recv()
            .expect("controller handler must send error instead of leaving rx pending");
        assert_eq!(received.unwrap_err().code(), err_hr);
    }
}

#[test]
fn shutdown_env_retains_handle_while_controllers_are_live() {
    assert!(!should_release_managed_env(true, 1));
    assert!(!should_release_managed_env(true, 3));
    assert!(should_release_managed_env(true, 0));
    assert!(!should_release_managed_env(false, 0));
    assert!(!should_release_managed_env(false, 1));
}
