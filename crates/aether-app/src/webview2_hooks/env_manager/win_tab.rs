//! Tab WebView2 controller creation, settings, custom protocol bridge, and IPC/script setup.

use super::config::{resolve_com_completion, CustomProtocolHandler, TabWebViewSpec};
use super::profile::{is_custom_protocol_request_uri, rewrite_custom_protocol_url};
use super::win_webview::{set_controller_transparent_background, AetherWebView};
use std::collections::HashSet;
use std::sync::{mpsc, Arc};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2Controller, ICoreWebView2Controller4, ICoreWebView2Environment,
    ICoreWebView2Environment10, ICoreWebView2Settings2, ICoreWebView2Settings3,
    ICoreWebView2Settings5, ICoreWebView2Settings6, ICoreWebView2Settings9,
    ICoreWebView2WebResourceRequest, ICoreWebView2WebResourceResponse, ICoreWebView2_22,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
};
use webview2_com::{
    take_pwstr, CreateCoreWebView2ControllerCompletedHandler, WebMessageReceivedEventHandler,
    WebResourceRequestedEventHandler,
};
use windows::core::{w, Interface, BOOL, HSTRING, PWSTR};
use windows::Win32::Foundation::{E_POINTER, HWND};
use windows::Win32::System::Com::StructuredStorage::GetHGlobalFromStream;
use windows::Win32::System::Com::{IStream, STATFLAG_NONAME, STATSTG};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::Shell::SHCreateMemStream;

pub(super) fn create_controller_for_profile(
    hwnd: HWND,
    env: &ICoreWebView2Environment,
    profile_name: Option<&str>,
    is_private: bool,
) -> Result<ICoreWebView2Controller, String> {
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

    // SAFETY: Creates a tab WebView2 controller in `hwnd` on the UI STA thread.
    unsafe {
        if let Ok(env10) = env.cast::<ICoreWebView2Environment10>() {
            let opts = env10
                .CreateCoreWebView2ControllerOptions()
                .map_err(|e| format!("CreateCoreWebView2ControllerOptions failed: {e}"))?;
            if let Some(name) = profile_name.filter(|s| !s.is_empty()) {
                opts.SetProfileName(&HSTRING::from(name))
                    .map_err(|e| format!("SetProfileName({name}) failed: {e}"))?;
            }
            opts.SetIsInPrivateModeEnabled(is_private)
                .map_err(|e| format!("SetIsInPrivateModeEnabled({is_private}) failed: {e}"))?;
            env10
                .CreateCoreWebView2ControllerWithOptions(hwnd, &opts, &handler)
                .map_err(|e| format!("CreateCoreWebView2ControllerWithOptions failed: {e}"))?;
        } else {
            // Fail closed for private or named isolated profiles: never fall back to persistent Default.
            if is_private || profile_name.is_some_and(|s| !s.is_empty()) {
                return Err(
                    "ICoreWebView2Environment10 unavailable; refusing to fall back to persistent Default profile"
                        .to_string(),
                );
            }
            env.CreateCoreWebView2Controller(hwnd, &handler)
                .map_err(|e| format!("CreateCoreWebView2Controller failed: {e}"))?;
        }
    }

    webview2_com::wait_with_pump(rx)
        .map_err(|e| format!("WebView2 controller wait failed: {e}"))?
        .map_err(|e| format!("WebView2 controller creation failed: {e}"))
}

fn apply_spec_settings(
    webview: &ICoreWebView2,
    controller: &ICoreWebView2Controller,
    spec: &TabWebViewSpec,
) -> Result<(), String> {
    // SAFETY: Configures per-tab WebView2 settings on the live `ICoreWebView2` on the UI STA thread.
    unsafe {
        let settings = webview
            .Settings()
            .map_err(|e| format!("CoreWebView2::Settings failed: {e}"))?;
        let _ = settings.SetAreDefaultScriptDialogsEnabled(true);
        let _ = settings.SetIsWebMessageEnabled(true);
        let _ = settings.SetAreHostObjectsAllowed(false);
        let _ = settings.SetIsBuiltInErrorPageEnabled(false);
        let _ = settings.SetIsStatusBarEnabled(false);
        let _ = settings.SetAreDefaultContextMenusEnabled(spec.default_context_menus);
        let _ = settings.SetIsZoomControlEnabled(spec.zoom_hotkeys_enabled);
        let _ = settings.SetAreDevToolsEnabled(spec.devtools_enabled);

        if let Some(ref ua) = spec.user_agent {
            if let Ok(s2) = settings.cast::<ICoreWebView2Settings2>() {
                let _ = s2.SetUserAgent(&HSTRING::from(ua.as_str()));
            }
        }
        if let Ok(s3) = settings.cast::<ICoreWebView2Settings3>() {
            let _ = s3.SetAreBrowserAcceleratorKeysEnabled(spec.browser_accelerator_keys);
        }
        if let Ok(s5) = settings.cast::<ICoreWebView2Settings5>() {
            let _ = s5.SetIsPinchZoomEnabled(spec.zoom_hotkeys_enabled);
        }
        if let Ok(s6) = settings.cast::<ICoreWebView2Settings6>() {
            let _ = s6.SetIsSwipeNavigationEnabled(spec.swipe_navigation);
        }
        if let Ok(s9) = settings.cast::<ICoreWebView2Settings9>() {
            let _ = s9.SetIsNonClientRegionSupportEnabled(true);
        }
    }

    if spec.transparent_background {
        let _ = set_controller_transparent_background(controller, true);
    }
    let _ = controller
        .cast::<ICoreWebView2Controller4>()
        .and_then(|c4| {
            // SAFETY: Disables external drag-and-drop onto a live tab `ICoreWebView2Controller4`.
            unsafe { c4.SetAllowExternalDrop(false) }
        });

    Ok(())
}

fn attach_spec_ipc_and_scripts(
    webview: &ICoreWebView2,
    spec: &TabWebViewSpec,
) -> Result<(), String> {
    // SAFETY: Registers init scripts and `WebMessageReceived` handler on a live tab `ICoreWebView2`.
    unsafe {
        if spec.expose_window_ipc {
            let ipc_shim = w!(
                "Object.defineProperty(window, 'ipc', { value: Object.freeze({ postMessage: s => window.chrome.webview.postMessage(s) }) });"
            );
            let _ = webview.AddScriptToExecuteOnDocumentCreated(ipc_shim, None);
        }

        for js in &spec.init_scripts {
            if !js.trim().is_empty() {
                let js_h = HSTRING::from(js.as_str());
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

/// Extracts method, headers, and bounded body from a WebView2 custom protocol request.
///
/// # Safety
/// Must be invoked on the UI STA thread with a valid `ICoreWebView2WebResourceRequest`.
unsafe fn prepare_custom_request(
    scheme: &str,
    protocol: &str,
    wv_req: &ICoreWebView2WebResourceRequest,
    uri: &str,
) -> Result<http::Request<Vec<u8>>, String> {
    let mut method_raw = PWSTR::null();
    wv_req
        .Method(&mut method_raw)
        .map_err(|e| format!("Method failed: {e}"))?;
    let method = take_pwstr(method_raw);

    let mut builder = http::Request::builder().method(method.as_str());
    if let Ok(headers) = wv_req.Headers() {
        if let Ok(iter) = headers.GetIterator() {
            let mut has = BOOL::default();
            let _ = iter.HasCurrentHeader(&mut has);
            while has.as_bool() {
                let mut k = PWSTR::null();
                let mut v = PWSTR::null();
                if iter.GetCurrentHeader(&mut k, &mut v).is_ok() {
                    builder = builder.header(&take_pwstr(k), &take_pwstr(v));
                }
                if iter.MoveNext(&mut has).is_err() {
                    break;
                }
            }
        }
    }

    let mut body = Vec::new();
    if let Ok(content) = wv_req.Content() {
        let stream: IStream = content.cast().map_err(|e| format!("Stream cast: {e}"))?;
        let mut stat = STATSTG::default();
        let exact_stat_len = stream
            .Stat(&mut stat, STATFLAG_NONAME)
            .ok()
            .map(|()| (stat.cbSize as usize).min(16 * 1024 * 1024));
        let cap = exact_stat_len.unwrap_or(16 * 1024 * 1024);
        if let Ok(hg) = GetHGlobalFromStream(&stream) {
            let alloc_len = GlobalSize(hg);
            let len = exact_stat_len
                .map_or(alloc_len, |n| n.min(alloc_len))
                .min(cap);
            let ptr = GlobalLock(hg) as *const u8;
            if !ptr.is_null() {
                if len > 0 {
                    body.extend_from_slice(std::slice::from_raw_parts(ptr, len));
                }
                let _ = GlobalUnlock(hg);
            }
        } else {
            let mut buf = [0u8; 4096];
            while body.len() < cap {
                let mut read_n = 0u32;
                if stream
                    .Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut read_n))
                    .is_err()
                    || read_n == 0
                {
                    break;
                }
                let take = (read_n as usize).min(cap.saturating_sub(body.len()));
                body.extend_from_slice(&buf[..take]);
            }
        }
    }

    let rewritten = uri.replacen(
        &format!("{scheme}://{protocol}."),
        &format!("{protocol}://"),
        1,
    );
    builder
        .uri(&rewritten)
        .body(body)
        .map_err(|e| format!("HTTP request build failed: {e}"))
}

/// Builds a WebView2 `ICoreWebView2WebResourceResponse` from an HTTP response payload.
///
/// # Safety
/// Must be invoked on the UI STA thread with a valid `ICoreWebView2Environment`.
pub(super) unsafe fn build_web_resource_response(
    env: &ICoreWebView2Environment,
    resp: &http::Response<std::borrow::Cow<'static, [u8]>>,
) -> windows::core::Result<ICoreWebView2WebResourceResponse> {
    let status = resp.status();
    let status_code = status.as_u16() as i32;
    let reason = HSTRING::from(status.canonical_reason().unwrap_or("OK"));
    let mut headers_lines: Vec<String> = Vec::with_capacity(resp.headers().len());
    for (k, v) in resp.headers().iter() {
        if let Ok(val) = v.to_str() {
            headers_lines.push(format!("{}: {}", k.as_str(), val));
        }
    }
    let headers_h = HSTRING::from(headers_lines.join("\r\n"));
    let content = resp.body();
    let stream = if content.is_empty() {
        None
    } else {
        SHCreateMemStream(Some(content.as_ref()))
    };
    env.CreateWebResourceResponse(stream.as_ref(), status_code, &reason, &headers_h)
}

fn attach_custom_protocols(
    webview: &ICoreWebView2,
    env: &ICoreWebView2Environment,
    tab_id: &str,
    scheme: &'static str,
    protocols: &[(String, CustomProtocolHandler)],
) -> Result<(), String> {
    if protocols.is_empty() {
        return Ok(());
    }
    // SAFETY: Registers custom protocol filters and request handler on a live `ICoreWebView2` on the UI STA thread.
    unsafe {
        for (name, _) in protocols {
            let filter = HSTRING::from(format!("{scheme}://{name}.*"));
            if let Ok(wv22) = webview.cast::<ICoreWebView2_22>() {
                wv22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                    &filter,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                )
                .map_err(|e| format!("AddWebResourceRequestedFilter failed: {e}"))?;
            } else {
                webview
                    .AddWebResourceRequestedFilter(&filter, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
                    .map_err(|e| format!("AddWebResourceRequestedFilter failed: {e}"))?;
            }
        }

        let env_clone = env.clone();
        let tab_id_owned = tab_id.to_string();
        let protocols_owned = protocols.to_vec();
        let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let req = args.Request()?;
            let mut uri_raw = PWSTR::null();
            req.Uri(&mut uri_raw)?;
            let uri = take_pwstr(uri_raw);

            if let Some((proto, cb)) = protocols_owned
                .iter()
                .find(|(p, _)| is_custom_protocol_request_uri(&uri, scheme, p))
            {
                match prepare_custom_request(scheme, proto, &req, &uri) {
                    Ok(http_req) => {
                        let resp = cb(&tab_id_owned, http_req);
                        if let Ok(wv_resp) = build_web_resource_response(&env_clone, &resp) {
                            let _ = args.SetResponse(&wv_resp);
                        }
                    }
                    Err(err) => {
                        let stream = SHCreateMemStream(Some(err.as_bytes()));
                        if let Ok(wv_resp) = env_clone.CreateWebResourceResponse(
                            stream.as_ref(),
                            400,
                            w!("Bad Request"),
                            w!("Content-Type: text/plain; charset=utf-8\r\nCache-Control: no-store"),
                        ) {
                            let _ = args.SetResponse(&wv_resp);
                        }
                    }
                }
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

pub(super) fn finalize_tab_webview(
    awv: &AetherWebView,
    spec: &TabWebViewSpec,
) -> Result<(), String> {
    apply_spec_settings(&awv.webview, &awv.controller, spec)?;
    let scheme = if spec.use_https_custom_scheme {
        "https"
    } else {
        "http"
    };
    attach_custom_protocols(
        &awv.webview,
        &awv.env,
        &spec.tab_id,
        scheme,
        &spec.custom_protocols,
    )?;
    attach_spec_ipc_and_scripts(&awv.webview, spec)?;

    let (x, y, w, h) = spec.bounds;
    awv.set_bounds(x, y, w, h)?;
    awv.set_visible(spec.visible)?;

    if let Some(ref raw_url) = spec.initial_url {
        let trimmed = raw_url.trim();
        if !trimmed.is_empty() && trimmed != "about:blank" {
            let registered: HashSet<String> = spec
                .custom_protocols
                .iter()
                .map(|(n, _)| n.clone())
                .collect();
            let nav_url = rewrite_custom_protocol_url(trimmed, scheme, &registered);
            awv.load_url(&nav_url)?;
        }
    }
    Ok(())
}
