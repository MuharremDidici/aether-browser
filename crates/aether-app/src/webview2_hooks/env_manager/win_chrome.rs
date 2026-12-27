//! Privileged Chrome UI WebView2 controller creation, settings, guards, protocol, and IPC setup.

use super::config::{resolve_com_completion, ChromeProtocolHandler, ChromeWebViewSpec};
use super::win_tab::build_web_resource_response;
use super::win_webview::{set_controller_transparent_background, AetherWebView};
use std::sync::{mpsc, Arc};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2Controller, ICoreWebView2Controller3, ICoreWebView2Controller4,
    ICoreWebView2Environment, ICoreWebView2Environment10, ICoreWebView2Settings5,
    ICoreWebView2Settings8, ICoreWebView2Settings9, ICoreWebView2_22,
    COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
};
use webview2_com::{
    take_pwstr, CreateCoreWebView2ControllerCompletedHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, WebMessageReceivedEventHandler,
    WebResourceRequestedEventHandler,
};
use windows::core::{w, Interface, HSTRING, PWSTR};
use windows::Win32::Foundation::{E_POINTER, HWND};

pub(super) fn create_controller_for_profile_strict(
    hwnd: HWND,
    env: &ICoreWebView2Environment,
    profile_name: &str,
    is_private: bool,
) -> Result<ICoreWebView2Controller, String> {
    let trimmed = profile_name.trim();
    if trimmed.is_empty() {
        return Err("Strict profile isolation requires a non-empty profile name".to_string());
    }
    let (tx, rx) = mpsc::channel();
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |error_code, controller| {
            let res = resolve_com_completion(
                error_code,
                controller,
                windows::core::Error::from(E_POINTER),
            );
            let _ = tx.send(res);
            Ok(())
        },
    ));

    // SAFETY: Creates a strictly isolated profile controller via `ICoreWebView2Environment10` on the UI STA thread.
    unsafe {
        let env10 = env.cast::<ICoreWebView2Environment10>().map_err(|e| {
            format!("ICoreWebView2Environment10 required for strict profile isolation: {e}")
        })?;
        let opts = env10
            .CreateCoreWebView2ControllerOptions()
            .map_err(|e| format!("CreateCoreWebView2ControllerOptions failed: {e}"))?;
        opts.SetProfileName(&HSTRING::from(trimmed))
            .map_err(|e| format!("SetProfileName({trimmed}) failed: {e}"))?;
        opts.SetIsInPrivateModeEnabled(is_private)
            .map_err(|e| format!("SetIsInPrivateModeEnabled({is_private}) failed: {e}"))?;
        env10
            .CreateCoreWebView2ControllerWithOptions(hwnd, &opts, &handler)
            .map_err(|e| format!("CreateCoreWebView2ControllerWithOptions failed: {e}"))?;
    }

    webview2_com::wait_with_pump(rx)
        .map_err(|e| format!("WebView2 strict controller wait failed: {e}"))?
        .map_err(|e| format!("WebView2 strict controller creation failed: {e}"))
}

fn apply_chrome_spec_settings(
    webview: &ICoreWebView2,
    controller: &ICoreWebView2Controller,
    spec: &ChromeWebViewSpec,
) -> Result<(), String> {
    // SAFETY: Configures WebView2 Chrome UI settings on the live `ICoreWebView2` on the UI STA thread.
    unsafe {
        let settings = webview
            .Settings()
            .map_err(|e| format!("CoreWebView2::Settings failed: {e}"))?;
        let _ = settings.SetAreDefaultScriptDialogsEnabled(true);
        let _ = settings.SetIsWebMessageEnabled(true);
        let _ = settings.SetAreHostObjectsAllowed(false);
        let _ = settings.SetIsBuiltInErrorPageEnabled(false);
        let _ = settings.SetIsStatusBarEnabled(false);
        let _ = settings.SetAreDefaultContextMenusEnabled(false);
        let _ = settings.SetIsZoomControlEnabled(false);
        let _ = settings.SetAreDevToolsEnabled(spec.devtools_enabled);

        if let Ok(s5) = settings.cast::<ICoreWebView2Settings5>() {
            let _ = s5.SetIsPinchZoomEnabled(false);
        }
        if spec.disable_reputation_checking {
            if let Ok(s8) = settings.cast::<ICoreWebView2Settings8>() {
                let _ = s8.SetIsReputationCheckingRequired(false);
            }
        }
        if let Ok(s9) = settings.cast::<ICoreWebView2Settings9>() {
            let _ = s9.SetIsNonClientRegionSupportEnabled(true);
        }

        // Reset any persisted zoom in the `chrome-ui` profile so Chrome chrome geometry
        // never diverges from expected CSS layout, and keep raw physical pixel bounds with
        // automatic monitor + Windows Accessibility TextScaleFactor detection enabled.
        let _ = controller.SetZoomFactor(1.0);
        if let Ok(c3) = controller.cast::<ICoreWebView2Controller3>() {
            let _ = c3.SetBoundsMode(COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS);
            let _ = c3.SetShouldDetectMonitorScaleChanges(true);
        }
    }

    if spec.transparent_background {
        let _ = set_controller_transparent_background(controller, true);
    }
    let _ = controller
        .cast::<ICoreWebView2Controller4>()
        .and_then(|c4| {
            // SAFETY: Disables external drag-and-drop onto a live Chrome `ICoreWebView2Controller4`.
            unsafe { c4.SetAllowExternalDrop(false) }
        });

    Ok(())
}

fn attach_chrome_protocol_handler(
    webview: &ICoreWebView2,
    env: &ICoreWebView2Environment,
    protocol_handler: &Option<ChromeProtocolHandler>,
) -> Result<(), String> {
    let Some(ref cb) = protocol_handler else {
        return Ok(());
    };
    // SAFETY: Registers the `aether-chrome://*` custom protocol interceptor on the UI STA thread.
    unsafe {
        let filter = w!("aether-chrome://*");
        if let Ok(wv22) = webview.cast::<ICoreWebView2_22>() {
            wv22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                filter,
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )
            .map_err(|e| format!("AddWebResourceRequestedFilter failed: {e}"))?;
        } else {
            webview
                .AddWebResourceRequestedFilter(filter, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
                .map_err(|e| format!("AddWebResourceRequestedFilter failed: {e}"))?;
        }

        let env_clone = env.clone();
        let cb_owned = Arc::clone(cb);
        let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let req = args.Request()?;
            let mut uri_raw = PWSTR::null();
            req.Uri(&mut uri_raw)?;
            let uri = take_pwstr(uri_raw);

            if crate::assets::is_allowed_chrome_uri(&uri) {
                let resp = cb_owned(&uri);
                if let Ok(wv_resp) = build_web_resource_response(&env_clone, &resp) {
                    let _ = args.SetResponse(&wv_resp);
                }
            } else if let Ok(wv_resp) = env_clone.CreateWebResourceResponse(
                None,
                403,
                w!("Forbidden"),
                w!("Content-Type: text/plain\r\nCache-Control: no-store"),
            ) {
                let _ = args.SetResponse(&wv_resp);
            }
            Ok(())
        }));
        let mut token = 0i64;
        webview
            .add_WebResourceRequested(&handler, &mut token)
            .map_err(|e| format!("add_WebResourceRequested failed: {e}"))?;
    }
    Ok(())
}

fn attach_chrome_navigation_guard(webview: &ICoreWebView2) -> Result<(), String> {
    // SAFETY: Attaches the Chrome UI top-level `NavigationStarting` and subframe
    // `FrameNavigationStarting` allow-list guards on the UI STA thread owning `webview`
    // BEFORE the initial `load_url` executes.
    unsafe {
        let handler = NavigationStartingEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut uri_raw = PWSTR::null();
            if args.Uri(&mut uri_raw).is_ok() {
                let uri = take_pwstr(uri_raw);
                if !crate::assets::is_allowed_chrome_uri(&uri) {
                    let _ = args.SetCancel(true);
                }
            } else {
                let _ = args.SetCancel(true);
            }
            Ok(())
        }));
        let mut token = 0i64;
        webview
            .add_NavigationStarting(&handler, &mut token)
            .map_err(|e| format!("add_NavigationStarting failed: {e}"))?;

        let frame_handler = NavigationStartingEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut uri_raw = PWSTR::null();
            if args.Uri(&mut uri_raw).is_ok() {
                let uri = take_pwstr(uri_raw);
                if !crate::assets::is_allowed_chrome_uri(&uri) {
                    let _ = args.SetCancel(true);
                }
            } else {
                let _ = args.SetCancel(true);
            }
            Ok(())
        }));
        let mut frame_token = 0i64;
        webview
            .add_FrameNavigationStarting(&frame_handler, &mut frame_token)
            .map_err(|e| format!("add_FrameNavigationStarting failed: {e}"))?;
    }
    Ok(())
}

fn attach_chrome_new_window_guard(webview: &ICoreWebView2) -> Result<(), String> {
    // SAFETY: Registers a `NewWindowRequested` blocker on the live Chrome `ICoreWebView2`.
    unsafe {
        let handler = NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                let _ = args.SetHandled(true);
            }
            Ok(())
        }));
        let mut token = 0i64;
        webview
            .add_NewWindowRequested(&handler, &mut token)
            .map_err(|e| format!("add_NewWindowRequested failed: {e}"))?;
    }
    Ok(())
}

fn attach_chrome_ipc_and_boot_script(
    webview: &ICoreWebView2,
    spec: &ChromeWebViewSpec,
) -> Result<(), String> {
    // SAFETY: Registers boot scripts and `WebMessageReceived` IPC handler on the live Chrome `ICoreWebView2`.
    unsafe {
        if spec.expose_window_ipc {
            let ipc_shim = w!(
                "Object.defineProperty(window, 'ipc', { value: Object.freeze({ postMessage: s => window.chrome.webview.postMessage(s) }) });"
            );
            let _ = webview.AddScriptToExecuteOnDocumentCreated(ipc_shim, None);
        }

        if let Some(ref boot_js) = spec.boot_script {
            if !boot_js.trim().is_empty() {
                let js_h = HSTRING::from(boot_js.as_str());
                let _ = webview.AddScriptToExecuteOnDocumentCreated(&js_h, None);
            }
        }

        if let Some(ref handler_cb) = spec.ipc_handler {
            let cb = Arc::clone(handler_cb);
            let verifier = spec.ipc_origin_verifier.clone();
            let msg_handler = WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let mut source_raw = PWSTR::null();
                if args.Source(&mut source_raw).is_err() {
                    return Ok(());
                }
                let source = take_pwstr(source_raw);
                if let Some(ref verify) = verifier {
                    if !verify(&source) {
                        return Ok(());
                    }
                }
                let mut msg_raw = PWSTR::null();
                if args.TryGetWebMessageAsString(&mut msg_raw).is_ok() {
                    let msg = take_pwstr(msg_raw);
                    cb(&source, &msg);
                }
                Ok(())
            }));
            let mut token = 0i64;
            webview
                .add_WebMessageReceived(&msg_handler, &mut token)
                .map_err(|e| format!("add_WebMessageReceived failed: {e}"))?;
        }
    }
    Ok(())
}

pub(super) fn finalize_chrome_webview(
    awv: &AetherWebView,
    spec: &ChromeWebViewSpec,
) -> Result<(), String> {
    apply_chrome_spec_settings(&awv.webview, &awv.controller, spec)?;
    attach_chrome_protocol_handler(&awv.webview, &awv.env, &spec.protocol_handler)?;
    attach_chrome_navigation_guard(&awv.webview)?;
    attach_chrome_new_window_guard(&awv.webview)?;
    attach_chrome_ipc_and_boot_script(&awv.webview, spec)?;

    let (x, y, w, h) = spec.bounds;
    awv.set_bounds(x, y, w, h)?;
    awv.set_visible(spec.visible)?;
    if spec.z_order_bottom {
        super::super::send_webview_to_bottom(awv);
    }

    let nav_url = spec.initial_url.trim();
    if !nav_url.is_empty() {
        awv.load_url(nav_url)?;
    }
    Ok(())
}
