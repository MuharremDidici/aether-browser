use super::{
    accelerators, context_menu, downloads, ipc_bridge, navigation_gate, permissions,
    resource_filter, security_cert, theme_eco, AsWebViewRef, DownloadSettings, ShortcutMap,
};
use crate::app_runtime::{LocaleStrings, SharedShield};
use crate::events::UserEvent;
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tao::event_loop::EventLoopProxy;
use tao::window::WindowId;

/// Maps a `COREWEBVIEW2_PROCESS_FAILED_KIND` raw integer for fatal main-frame crashes/hangs,
/// ignoring recoverable subframe, GPU, or utility process exits.
pub(crate) fn map_process_failed_kind_raw(kind_raw: i32) -> Option<&'static str> {
    match kind_raw {
        0 => Some("ERR_BROWSER_PROCESS_EXITED"),
        1 => Some("STATUS_BREAKPOINT"),
        2 => Some("ERR_TAB_UNRESPONSIVE"),
        _ => None,
    }
}

/// Builds the per-workspace `Proxy-Authorization` Basic username (`ws-<id>`) supplied by
/// WebView2's `BasicAuthenticationRequested` handler so the local switchboard proxy routes
/// each workspace through its bound lane without credential collisions across profiles.
pub(crate) fn proxy_auth_username_for_workspace(workspace_id: &str) -> String {
    let clean = workspace_id.trim().to_ascii_lowercase();
    if !clean.is_empty()
        && clean.len() <= 64
        && clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        format!("ws-{clean}")
    } else {
        "aether".to_string()
    }
}

/// Validates that a WebView2 `BasicAuthenticationRequested` challenge exactly matches
/// `Basic realm="{realm}"` for the local per-session proxy, rejecting all other realms/sites.
pub(crate) fn challenge_matches_proxy_realm(challenge: &str, realm: &str) -> bool {
    if realm.is_empty() {
        return false;
    }
    let trimmed = challenge.trim();
    let Some((scheme, rest)) = trimmed.split_once(char::is_whitespace) else {
        return false;
    };
    scheme.eq_ignore_ascii_case("basic") && rest.trim() == format!("realm=\"{realm}\"")
}

/// Validates that a WebView2 `BasicAuthenticationRequested` URI targets strictly the local
/// Aether HTTP proxy (`http://127.0.0.1:<proxy_port>` or authority-only `127.0.0.1:<proxy_port>`),
/// rejecting `proxy_port == 0`, userinfo `@`, `localhost`, non-HTTP schemes, and IP spoofs.
pub fn uri_matches_local_proxy(uri: &str, proxy_port: u16) -> bool {
    if proxy_port == 0 {
        return false;
    }
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return false;
    }
    let without_scheme = if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("http://") {
        &trimmed[7..]
    } else if trimmed.contains("://") {
        return false;
    } else {
        trimmed
    };
    let authority = without_scheme.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') || authority != format!("127.0.0.1:{proxy_port}") {
        return false;
    }
    let canonical = format!("http://{without_scheme}");
    url::Url::parse(&canonical).is_ok_and(|parsed| {
        parsed.scheme() == "http"
            && parsed.username().is_empty()
            && parsed.password().is_none()
            && parsed.host_str() == Some("127.0.0.1")
            && parsed.port() == Some(proxy_port)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LinkClickMessage {
    pub button: u16,
    pub ctrl: bool,
    pub shift: bool,
}

/// Parses an already-authenticated `__aether_link_click` JSON value for middle-click or Ctrl/Cmd+click.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn parse_authenticated_link_click_value(
    val: &serde_json::Value,
) -> Option<LinkClickMessage> {
    if val.get("type").and_then(|v| v.as_str()) != Some("__aether_link_click") {
        return None;
    }
    let button = u16::try_from(val.get("button").and_then(|v| v.as_u64())?).ok()?;
    let ctrl = val.get("ctrl").and_then(|v| v.as_bool()).unwrap_or(false);
    let shift = val.get("shift").and_then(|v| v.as_bool()).unwrap_or(false);
    if button == 1 || (ctrl && button == 0) {
        Some(LinkClickMessage {
            button,
            ctrl,
            shift,
        })
    } else {
        None
    }
}

/// Parses an `__aether_link_click` WebMessage payload strictly after verifying the per-tab
/// `inbound_auth` bridge token in constant time and matching `source_url` to `top_frame_url`.
#[cfg(test)]
pub(crate) fn parse_link_click_web_message(
    raw: &str,
    expected_token: &str,
    source_url: &str,
    top_frame_url: &str,
) -> Option<LinkClickMessage> {
    let val: serde_json::Value = serde_json::from_str(raw).ok()?;
    let provided = val.get("__aetherToken").and_then(|v| v.as_str())?;
    if !ipc_bridge::verify_webmessage_token(provided, expected_token) {
        return None;
    }
    ipc_bridge::verify_webmessage_origin(source_url, top_frame_url)?;
    parse_authenticated_link_click_value(&val)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn link_click_tracker_js(token: &str) -> String {
    let token_literal =
        serde_json::to_string(&format!("\"{token}\"")).unwrap_or_else(|_| "\"\\\"\\\"\"".into());
    format!(
        r#"(() => {{
  try {{
    if (window !== window.top) return;
    const TOKEN_JSON = {token_literal};
    const wv = window.chrome && window.chrome.webview;
    const postMsg = wv && typeof wv.postMessage === 'function' ? wv.postMessage.bind(wv) : null;
    if (!postMsg || !TOKEN_JSON) return;
    const findLink = (e) => {{
      if (typeof e.composedPath === 'function') {{
        const path = e.composedPath();
        for (let i = 0; i < path.length; i++) {{
          const node = path[i];
          if (node && node.nodeType === 1 && typeof node.matches === 'function' && node.matches('a[href], area[href]')) {{
            return node;
          }}
        }}
      }}
      let el = e.target;
      if (el && el.nodeType !== 1) el = el.parentElement;
      return el && typeof el.closest === 'function' ? el.closest('a[href], area[href]') : null;
    }};
    const emit = (e) => {{
      if (!e || e.isTrusted === false || !findLink(e)) return;
      postMsg('{{"__aetherToken":' + TOKEN_JSON + ',"type":"__aether_link_click","button":' + (e.button | 0) + ',"ctrl":' + ((e.ctrlKey || e.metaKey) ? 'true' : 'false') + ',"shift":' + (e.shiftKey ? 'true' : 'false') + '}}');
    }};
    window.addEventListener('mousedown', (e) => {{
      if (e.button === 1 || ((e.ctrlKey || e.metaKey) && e.button === 0)) emit(e);
    }}, {{ capture: true, passive: true }});
    window.addEventListener('auxclick', (e) => {{
      if (e.button === 1) emit(e);
    }}, {{ capture: true, passive: true }});
  }} catch (_) {{}}
}})();"#
    )
}

/// Validates and combines WebView2 `ICoreWebView2Controller3::RasterizationScale` and
/// `ICoreWebView2Controller::ZoomFactor` into a safe Chrome CSS-to-physical scale ratio (`0.5..=4.0`).
pub(crate) fn sanitize_chrome_com_scale(rasterization_scale: f64, zoom_factor: f64) -> Option<f64> {
    if !rasterization_scale.is_finite() || rasterization_scale <= 0.0 {
        return None;
    }
    let zf = if zoom_factor.is_finite() && zoom_factor > 0.0 {
        zoom_factor
    } else {
        1.0
    };
    let combined = rasterization_scale * zf;
    if combined.is_finite() && (0.5..=4.0).contains(&combined) {
        Some(combined)
    } else {
        None
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2Controller, ICoreWebView2Controller3, ICoreWebView2Settings4,
        ICoreWebView2_10, ICoreWebView2_12, ICoreWebView2_15, ICoreWebView2_8,
        COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
    };
    use webview2_com::{
        take_pwstr, BasicAuthenticationRequestedEventHandler,
        ContainsFullScreenElementChangedEventHandler, FaviconChangedEventHandler,
        FocusChangedEventHandler, GetFaviconCompletedHandler, HistoryChangedEventHandler,
        IsDocumentPlayingAudioChangedEventHandler, ProcessFailedEventHandler,
        RasterizationScaleChangedEventHandler, StatusBarTextChangedEventHandler,
        WindowCloseRequestedEventHandler, ZoomFactorChangedEventHandler,
    };
    use windows::core::{Interface, HSTRING, PWSTR};
    use windows::Win32::System::Com::StructuredStorage::GetHGlobalFromStream;
    use windows::Win32::System::Com::{IStream, STATFLAG_NONAME, STATSTG};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    fn read_favicon_stream_bytes(stream: &IStream) -> Vec<u8> {
        // SAFETY: `stream` is a live COM `IStream` returned by WebView2 `GetFavicon` on the UI STA thread.
        unsafe {
            let mut stat = STATSTG::default();
            let exact_len = if stream.Stat(&mut stat, STATFLAG_NONAME).is_ok() {
                (stat.cbSize as usize).min(256 * 1024)
            } else {
                0
            };
            let mut bytes = Vec::new();
            if let Ok(hglobal) = GetHGlobalFromStream(stream) {
                let alloc_size = GlobalSize(hglobal).min(256 * 1024);
                let copy_len = if exact_len > 0 {
                    exact_len.min(alloc_size)
                } else {
                    alloc_size
                };
                if copy_len > 0 {
                    let ptr = GlobalLock(hglobal) as *const u8;
                    if !ptr.is_null() {
                        bytes.extend_from_slice(std::slice::from_raw_parts(ptr, copy_len));
                        let _ = GlobalUnlock(hglobal);
                    }
                }
            } else {
                let mut buf = [0u8; 4096];
                while bytes.len() < 256 * 1024 {
                    let mut read_n = 0u32;
                    let hr =
                        stream.Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut read_n));
                    if hr.is_err() || read_n == 0 {
                        break;
                    }
                    let take = (read_n as usize).min((256usize * 1024).saturating_sub(bytes.len()));
                    bytes.extend_from_slice(&buf[..take]);
                }
            }
            bytes
        }
    }

    pub fn cleanup_tab_hooks(tab_id: &str) {
        accelerators::unregister_tab_window_id(tab_id);
        navigation_gate::unregister_tab_workspace_id(tab_id);
        navigation_gate::clear_allowed_local_file_for_tab(tab_id);
        navigation_gate::clear_recent_background_link_click(tab_id);
        navigation_gate::cancel_pending_oauth_popups_for_tab(tab_id);
        downloads::cancel_pending_save_as_for_tab(tab_id);
        resource_filter::cleanup_tab_generic_script(tab_id);
        theme_eco::cleanup_tab_eco_script(tab_id);
        permissions::unregister_tab_context(tab_id);
        permissions::cancel_pending_permissions_for_tab(tab_id);
        crate::webview2_hooks::cdp::cleanup_find_store_key(tab_id);
        ipc_bridge::cleanup_tab_bridge_token(tab_id);
    }

    /// Queries the live Chrome UI WebView2's effective CSS-to-physical pixel scale factor
    /// (`ICoreWebView2Controller3::RasterizationScale` × `ICoreWebView2Controller::ZoomFactor`),
    /// capturing monitor DPI, Windows Accessibility TextScaleFactor, and any transient zoom.
    pub fn chrome_css_to_phys_scale<W: AsWebViewRef + ?Sized>(webview: &W) -> Option<f64> {
        let controller = webview.wv_controller()?;
        // SAFETY: Queries `RasterizationScale` and `ZoomFactor` from a live
        // `ICoreWebView2Controller` / `ICoreWebView2Controller3` on the UI STA thread.
        unsafe {
            let c3 = controller.cast::<ICoreWebView2Controller3>().ok()?;
            let mut raster_scale = 0.0f64;
            c3.RasterizationScale(&mut raster_scale).ok()?;
            let mut zoom_factor = 1.0f64;
            let _ = controller.ZoomFactor(&mut zoom_factor);
            sanitize_chrome_com_scale(raster_scale, zoom_factor)
        }
    }

    /// Hooks focus, scale/zoom monitoring, accelerator keys, and ProcessFailed crash recovery on the Chrome UI WebView2.
    pub fn attach_chrome_webview_hooks<W: AsWebViewRef + ?Sized>(
        webview: &W,
        window_id: WindowId,
        shortcut_map: Arc<Mutex<ShortcutMap>>,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        accelerators::attach_accelerator_keys(
            webview,
            window_id,
            None,
            true,
            shortcut_map,
            proxy.clone(),
        );
        let Some(controller) = webview.wv_controller() else {
            return;
        };
        // SAFETY: Registers focus, scale/zoom, and crash-recovery COM callbacks on the UI STA
        // thread owning `controller`. Chrome WebView2 settings and the `NavigationStarting` URI
        // guard are configured in `env_manager::finalize_chrome_webview` before initial `load_url`.
        unsafe {
            let focus_proxy = proxy.clone();
            let focus_handler = FocusChangedEventHandler::create(Box::new(move |_, _| {
                let _ = focus_proxy.send_event(UserEvent::ChromeWebViewFocused(window_id));
                Ok(())
            }));
            let mut tok = 0i64;
            if let Err(err) = controller.add_GotFocus(&focus_handler, &mut tok) {
                eprintln!("[aether-webview2] chrome add_GotFocus failed: {err}");
            }

            if let Ok(c3) = controller.cast::<ICoreWebView2Controller3>() {
                let scale_proxy = proxy.clone();
                let scale_handler =
                    RasterizationScaleChangedEventHandler::create(Box::new(move |_, _| {
                        let _ = scale_proxy.send_event(UserEvent::ChromeScaleChanged(window_id));
                        Ok(())
                    }));
                let mut scale_tok = 0i64;
                if let Err(err) = c3.add_RasterizationScaleChanged(&scale_handler, &mut scale_tok) {
                    eprintln!(
                        "[aether-webview2] chrome add_RasterizationScaleChanged failed: {err}"
                    );
                }
            }

            let zoom_proxy = proxy.clone();
            let zoom_handler = ZoomFactorChangedEventHandler::create(Box::new(move |ctrl, _| {
                if let Some(c) = ctrl {
                    let mut factor = 1.0f64;
                    if c.ZoomFactor(&mut factor).is_ok()
                        && factor.is_finite()
                        && (factor - 1.0).abs() > 1e-4
                    {
                        let _ = c.SetZoomFactor(1.0);
                        let _ = zoom_proxy.send_event(UserEvent::ChromeScaleChanged(window_id));
                    }
                }
                Ok(())
            }));
            let mut zoom_tok = 0i64;
            if let Err(err) = controller.add_ZoomFactorChanged(&zoom_handler, &mut zoom_tok) {
                eprintln!("[aether-webview2] chrome add_ZoomFactorChanged failed: {err}");
            }

            if let Ok(core) = controller.CoreWebView2() {
                let pf_proxy = proxy;
                let pf_handler =
                    ProcessFailedEventHandler::create(Box::new(move |_sender, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED;
                        let _ = args.ProcessFailedKind(&mut kind);
                        if let Some(code) = map_process_failed_kind_raw(kind.0) {
                            if code != "ERR_TAB_UNRESPONSIVE" {
                                let _ = pf_proxy.send_event(UserEvent::ChromeProcessFailed {
                                    window_id,
                                    code: code.to_string(),
                                });
                            }
                        }
                        Ok(())
                    }));
                let mut pf_tok = 0i64;
                if let Err(err) = core.add_ProcessFailed(&pf_handler, &mut pf_tok) {
                    eprintln!("[aether-webview2] chrome add_ProcessFailed failed: {err}");
                }
            }
        }
    }

    /// Attaches focus and zoom-factor change handlers on the tab controller.
    ///
    /// # Safety
    /// Must be called on the UI STA thread owning `controller`.
    unsafe fn attach_tab_focus_and_zoom_handlers(
        controller: &ICoreWebView2Controller,
        tab_id: &str,
        proxy: &EventLoopProxy<UserEvent>,
    ) {
        let focus_tab_id = tab_id.to_string();
        let focus_proxy = proxy.clone();
        let focus_handler = FocusChangedEventHandler::create(Box::new(move |_, _| {
            let _ = focus_proxy.send_event(UserEvent::TabWebViewFocused(focus_tab_id.clone()));
            Ok(())
        }));
        let mut focus_token = 0i64;
        if let Err(err) = controller.add_GotFocus(&focus_handler, &mut focus_token) {
            eprintln!("[aether-webview2] tab add_GotFocus failed: {err}");
        }

        let zoom_tab_id = tab_id.to_string();
        let zoom_proxy = proxy.clone();
        let zoom_handler = ZoomFactorChangedEventHandler::create(Box::new(move |ctrl, _| {
            if let Some(c) = ctrl {
                let mut factor = 1.0f64;
                if c.ZoomFactor(&mut factor).is_ok() && factor.is_finite() {
                    let _ = zoom_proxy.send_event(UserEvent::TabZoomChanged {
                        tab_id: zoom_tab_id.clone(),
                        zoom_factor: factor.clamp(0.25, 3.0),
                    });
                }
            }
            Ok(())
        }));
        let mut zoom_token = 0i64;
        if let Err(err) = controller.add_ZoomFactorChanged(&zoom_handler, &mut zoom_token) {
            eprintln!("[aether-webview2] add_ZoomFactorChanged failed: {err}");
        }
    }

    /// Configures hardened WebView2 settings and applies initial Shield tracking/cosmetic state.
    ///
    /// # Safety
    /// Must be called on the UI STA thread owning `core`.
    unsafe fn configure_tab_settings_and_shield<W: AsWebViewRef + ?Sized>(
        core: &ICoreWebView2,
        webview: &W,
        tab_id: &str,
        shield: &SharedShield,
    ) {
        if let Ok(settings) = core.Settings() {
            let _ = settings.SetAreDefaultScriptDialogsEnabled(true);
            let _ = settings.SetIsWebMessageEnabled(true);
            let _ = settings.SetAreHostObjectsAllowed(false);
            let _ = settings.SetIsBuiltInErrorPageEnabled(false);
            let _ = settings.SetIsStatusBarEnabled(false);
            if let Ok(settings4) = settings.cast::<ICoreWebView2Settings4>() {
                let _ = settings4.SetIsGeneralAutofillEnabled(false);
                let _ = settings4.SetIsPasswordAutosaveEnabled(false);
            }
        }

        let init_shield = shield.read().ok().map(|guard| {
            let cfg = guard.config();
            let block_3p = cfg.enabled && cfg.block_third_party_cookies;
            let strict_tp = cfg.enabled && cfg.strict_tracking_prevention;
            let cosmetic_js = guard.cosmetic_script("*");
            (block_3p, strict_tp, cosmetic_js)
        });
        if let Some((block_3p, strict_tp, cosmetic_js)) = init_shield {
            theme_eco::update_tracking_prevention_with_strict(webview, block_3p, strict_tp);
            resource_filter::refresh_tab_shield_script_with_js(webview, tab_id, &cosmetic_js);
        }
    }

    /// Attaches audio, fullscreen, history, and status-bar-text event handlers.
    ///
    /// # Safety
    /// Must be called on the UI STA thread owning `core`.
    unsafe fn attach_tab_ui_state_handlers(
        core: &ICoreWebView2,
        tab_id: &str,
        proxy: &EventLoopProxy<UserEvent>,
    ) {
        if let Ok(core8) = core.cast::<ICoreWebView2_8>() {
            let tab_id_aud = tab_id.to_string();
            let proxy_aud = proxy.clone();
            let aud_handler = IsDocumentPlayingAudioChangedEventHandler::create(Box::new(
                move |sender, _args| {
                    if let Some(sender) = sender {
                        if let Ok(c8) = sender.cast::<ICoreWebView2_8>() {
                            let mut playing = windows::core::BOOL(0);
                            if c8.IsDocumentPlayingAudio(&mut playing).is_ok() {
                                let _ = proxy_aud.send_event(UserEvent::TabAudibleChanged {
                                    tab_id: tab_id_aud.clone(),
                                    is_audible: playing.as_bool(),
                                });
                            }
                        }
                    }
                    Ok(())
                },
            ));
            let mut token = 0i64;
            if let Err(err) = core8.add_IsDocumentPlayingAudioChanged(&aud_handler, &mut token) {
                eprintln!("[aether-webview2] add_IsDocumentPlayingAudioChanged failed: {err}");
            }
        }

        {
            let tab_id_fs = tab_id.to_string();
            let proxy_fs = proxy.clone();
            let fs_handler = ContainsFullScreenElementChangedEventHandler::create(Box::new(
                move |sender, _args| {
                    if let Some(sender) = sender {
                        let mut is_fs = windows::core::BOOL(0);
                        if sender.ContainsFullScreenElement(&mut is_fs).is_ok() {
                            let _ = proxy_fs.send_event(UserEvent::HtmlFullScreenChanged {
                                tab_id: tab_id_fs.clone(),
                                is_fullscreen: is_fs.as_bool(),
                            });
                        }
                    }
                    Ok(())
                },
            ));
            let mut token = 0i64;
            if let Err(err) = core.add_ContainsFullScreenElementChanged(&fs_handler, &mut token) {
                eprintln!("[aether-webview2] add_ContainsFullScreenElementChanged failed: {err}");
            }
        }

        {
            let tab_id_hist = tab_id.to_string();
            let proxy_hist = proxy.clone();
            let hist_handler =
                HistoryChangedEventHandler::create(Box::new(move |sender, _args| {
                    if let Some(sender) = sender {
                        let mut back = windows::core::BOOL(0);
                        let mut fwd = windows::core::BOOL(0);
                        let _ = sender.CanGoBack(&mut back);
                        let _ = sender.CanGoForward(&mut fwd);
                        let _ = proxy_hist.send_event(UserEvent::TabHistoryChanged {
                            tab_id: tab_id_hist.clone(),
                            can_go_back: back.as_bool(),
                            can_go_forward: fwd.as_bool(),
                        });
                    }
                    Ok(())
                }));
            let mut token = 0i64;
            if let Err(err) = core.add_HistoryChanged(&hist_handler, &mut token) {
                eprintln!("[aether-webview2] add_HistoryChanged failed: {err}");
            }
        }

        if let Ok(core12) = core.cast::<ICoreWebView2_12>() {
            let tab_id_status = tab_id.to_string();
            let proxy_status = proxy.clone();
            let status_handler =
                StatusBarTextChangedEventHandler::create(Box::new(move |sender, _args| {
                    if let Some(sender) = sender {
                        if let Ok(c12) = sender.cast::<ICoreWebView2_12>() {
                            let mut text_raw = PWSTR::null();
                            if c12.StatusBarText(&mut text_raw).is_ok() {
                                let text = take_pwstr(text_raw);
                                let _ = proxy_status.send_event(UserEvent::StatusBarTextChanged {
                                    tab_id: tab_id_status.clone(),
                                    text,
                                });
                            }
                        }
                    }
                    Ok(())
                }));
            let mut token = 0i64;
            if let Err(err) = core12.add_StatusBarTextChanged(&status_handler, &mut token) {
                eprintln!("[aether-webview2] add_StatusBarTextChanged failed: {err}");
            }
        }
    }

    /// Fetches favicons via `ICoreWebView2_15::GetFavicon` for non-private tabs only.
    ///
    /// # Safety
    /// Must be called on the UI STA thread owning `core`.
    unsafe fn attach_tab_favicon_handler(
        core: &ICoreWebView2,
        tab_id: &str,
        is_private: bool,
        proxy: &EventLoopProxy<UserEvent>,
    ) {
        if is_private {
            return;
        }
        let Ok(core15) = core.cast::<ICoreWebView2_15>() else {
            return;
        };
        let tab_id_fav = tab_id.to_string();
        let proxy_fav = proxy.clone();
        let fav_handler = FaviconChangedEventHandler::create(Box::new(move |sender, _args| {
            let Some(sender) = sender else {
                return Ok(());
            };
            let Ok(c15) = sender.cast::<ICoreWebView2_15>() else {
                return Ok(());
            };
            let tid = tab_id_fav.clone();
            let prx = proxy_fav.clone();
            let done = GetFaviconCompletedHandler::create(Box::new(move |hr, stream| {
                if hr.is_ok() {
                    if let Some(s) = stream {
                        let bytes = read_favicon_stream_bytes(&s);
                        if let Some(favicon) = crate::assets::register_favicon_bytes_if_not_private(
                            "image/png",
                            bytes,
                            is_private,
                        ) {
                            let _ = prx.send_event(UserEvent::TabFaviconChanged {
                                tab_id: tid.clone(),
                                favicon,
                            });
                        }
                    }
                }
                Ok(())
            }));
            let _ = c15.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &done);
            Ok(())
        }));
        let mut token = 0i64;
        if let Err(err) = core15.add_FaviconChanged(&fav_handler, &mut token) {
            eprintln!("[aether-webview2] add_FaviconChanged failed: {err}");
        }
    }

    /// Attaches `WindowCloseRequested` and `ProcessFailed` handlers.
    ///
    /// # Safety
    /// Must be called on the UI STA thread owning `core`.
    unsafe fn attach_tab_close_and_crash_handlers(
        core: &ICoreWebView2,
        tab_id: &str,
        proxy: &EventLoopProxy<UserEvent>,
    ) {
        let tab_id_close = tab_id.to_string();
        let proxy_close = proxy.clone();
        let close_handler =
            WindowCloseRequestedEventHandler::create(Box::new(move |_sender, _args| {
                let _ = proxy_close
                    .send_event(UserEvent::TabWindowCloseRequested(tab_id_close.clone()));
                Ok(())
            }));
        let mut close_tok = 0i64;
        if let Err(err) = core.add_WindowCloseRequested(&close_handler, &mut close_tok) {
            eprintln!("[aether-webview2] add_WindowCloseRequested failed: {err}");
        }

        let tab_id_pf = tab_id.to_string();
        let proxy_pf = proxy.clone();
        let pf_handler = ProcessFailedEventHandler::create(Box::new(move |_sender, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED;
            let _ = args.ProcessFailedKind(&mut kind);
            if let Some(code) = map_process_failed_kind_raw(kind.0) {
                let _ = proxy_pf.send_event(UserEvent::TabProcessFailed {
                    tab_id: tab_id_pf.clone(),
                    code: code.to_string(),
                });
            }
            Ok(())
        }));
        let mut pf_tok = 0i64;
        if let Err(err) = core.add_ProcessFailed(&pf_handler, &mut pf_tok) {
            eprintln!("[aether-webview2] tab add_ProcessFailed failed: {err}");
        }
    }

    /// Attaches the local switchboard `BasicAuthenticationRequested` handler scoped strictly
    /// to `127.0.0.1:<proxy_port>` and the current session realm.
    ///
    /// # Safety
    /// Must be called on the UI STA thread owning `core`.
    unsafe fn attach_tab_proxy_auth_handler(
        core: &ICoreWebView2,
        workspace_id: &str,
        proxy_auth: Option<(String, String)>,
        proxy_port: u16,
        local_proxy_auth_retry: Arc<Mutex<navigation_gate::LocalProxyAuthRetryState>>,
    ) {
        let Some((auth_realm, auth_password)) = proxy_auth else {
            return;
        };
        let Ok(core10) = core.cast::<ICoreWebView2_10>() else {
            return;
        };
        let proxy_auth_user = proxy_auth_username_for_workspace(workspace_id);
        let auth_handler =
            BasicAuthenticationRequestedEventHandler::create(Box::new(move |_sender, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let mut uri_raw = PWSTR::null();
                if args.Uri(&mut uri_raw).is_err() {
                    return Ok(());
                }
                let uri = take_pwstr(uri_raw);
                if !uri_matches_local_proxy(&uri, proxy_port) {
                    return Ok(());
                }
                let mut challenge_raw = PWSTR::null();
                if args.Challenge(&mut challenge_raw).is_err() {
                    return Ok(());
                }
                let challenge = take_pwstr(challenge_raw);
                if challenge_matches_proxy_realm(&challenge, &auth_realm) {
                    if let Ok(resp) = args.Response() {
                        let user_ok = resp
                            .SetUserName(&HSTRING::from(proxy_auth_user.as_str()))
                            .is_ok();
                        let pass_ok = resp
                            .SetPassword(&HSTRING::from(auth_password.as_str()))
                            .is_ok();
                        if user_ok && pass_ok {
                            if let Ok(mut st) = local_proxy_auth_retry.lock() {
                                let _ = st.record_answered_for_active_nav();
                            }
                        }
                    }
                }
                Ok(())
            }));
        let mut token = 0i64;
        if let Err(err) = core10.add_BasicAuthenticationRequested(&auth_handler, &mut token) {
            eprintln!("[aether-webview2] add_BasicAuthenticationRequested failed: {err}");
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn attach_tab_hooks<W: AsWebViewRef + ?Sized>(
        webview: &W,
        tab_id: String,
        window_id: WindowId,
        workspace_id: String,
        is_private: bool,
        initial_scroll_y: Option<u32>,
        allowed_user_local_file: Option<String>,
        shield: Arc<SharedShield>,
        boost_css_map: Arc<Mutex<HashMap<String, String>>>,
        download_settings: Arc<Mutex<DownloadSettings>>,
        block_heavy_media: Arc<AtomicBool>,
        shortcut_map: Arc<Mutex<ShortcutMap>>,
        locale_strings: Arc<Mutex<LocaleStrings>>,
        proxy_auth: Option<(String, String)>,
        proxy_port: u16,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        accelerators::attach_accelerator_keys(
            webview,
            window_id,
            Some(tab_id.clone()),
            false,
            shortcut_map,
            proxy.clone(),
        );

        let Some(controller) = webview.wv_controller() else {
            return;
        };
        // SAFETY: Runs on the UI STA thread owning `controller` and wires all per-tab COM event
        // handlers against the live `ICoreWebView2` instance.
        unsafe {
            let Ok(core) = controller.CoreWebView2() else {
                return;
            };

            let current_top_url: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
            permissions::register_tab_context(
                core.as_raw() as usize,
                tab_id.clone(),
                proxy.clone(),
                current_top_url.clone(),
            );

            attach_tab_focus_and_zoom_handlers(&controller, &tab_id, &proxy);
            configure_tab_settings_and_shield(&core, webview, &tab_id, &shield);

            let locale_snap = locale_strings
                .lock()
                .map(|l| l.clone())
                .unwrap_or_else(|_| LocaleStrings::for_language("en"));
            ipc_bridge::attach_page_webmessage_bridge(
                &core,
                &tab_id,
                window_id,
                current_top_url.clone(),
                &locale_snap,
                proxy.clone(),
            );
            if proxy_port > 0 {
                let webrtc_guard = HSTRING::from(ipc_bridge::build_webrtc_guard_js());
                if let Err(err) = core.AddScriptToExecuteOnDocumentCreated(&webrtc_guard, None) {
                    eprintln!("[aether-webview2] WebRTC guard script registration failed: {err}");
                }
            }

            let pending_main_nav =
                Arc::new(Mutex::new(resource_filter::PendingMainFrameNav::default()));
            let main_nav_active = Arc::new(AtomicBool::new(false));
            let https_loop_guard =
                Arc::new(Mutex::new(resource_filter::HttpsUpgradeLoopGuard::default()));
            let local_proxy_auth_retry = Arc::new(Mutex::new(
                navigation_gate::LocalProxyAuthRetryState::default(),
            ));

            navigation_gate::attach_navigation_handlers(
                &core,
                navigation_gate::NavigationHandlersCfg {
                    tab_id: tab_id.clone(),
                    window_id,
                    workspace_id: workspace_id.clone(),
                    is_private,
                    initial_scroll_y,
                    allowed_user_local_file,
                    shield: shield.clone(),
                    boost_css_map,
                    current_top_url: current_top_url.clone(),
                    pending_main_nav: pending_main_nav.clone(),
                    main_nav_active: main_nav_active.clone(),
                    https_loop_guard: https_loop_guard.clone(),
                    local_proxy_auth_retry: local_proxy_auth_retry.clone(),
                    proxy: proxy.clone(),
                },
            );
            security_cert::attach_certificate_handlers(
                &core,
                &tab_id,
                current_top_url.clone(),
                proxy.clone(),
            );
            resource_filter::attach_resource_filter(
                &core,
                resource_filter::ResourceFilterCtx {
                    tab_id: tab_id.clone(),
                    is_private,
                    shield,
                    current_top_url,
                    pending_main_nav,
                    main_nav_active,
                    https_loop_guard,
                    block_heavy_media,
                    proxy: proxy.clone(),
                },
            );
            attach_tab_ui_state_handlers(&core, &tab_id, &proxy);
            context_menu::attach_context_menu_handler(
                &core,
                &tab_id,
                locale_strings,
                proxy.clone(),
            );
            attach_tab_favicon_handler(&core, &tab_id, is_private, &proxy);
            attach_tab_close_and_crash_handlers(&core, &tab_id, &proxy);
            attach_tab_proxy_auth_handler(
                &core,
                &workspace_id,
                proxy_auth,
                proxy_port,
                local_proxy_auth_retry,
            );
            downloads::attach_download_handler(
                &core,
                controller,
                tab_id,
                is_private,
                download_settings,
                proxy,
            );
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;

    pub fn cleanup_tab_hooks(tab_id: &str) {
        navigation_gate::clear_recent_background_link_click(tab_id);
        permissions::cancel_pending_permissions_for_tab(tab_id);
        crate::webview2_hooks::cdp::cleanup_find_store_key(tab_id);
        ipc_bridge::cleanup_tab_bridge_token(tab_id);
    }

    pub fn chrome_css_to_phys_scale<W: AsWebViewRef + ?Sized>(_webview: &W) -> Option<f64> {
        None
    }

    pub fn attach_chrome_webview_hooks<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _window_id: WindowId,
        _shortcut_map: Arc<Mutex<ShortcutMap>>,
        _proxy: EventLoopProxy<UserEvent>,
    ) {
    }

    #[allow(clippy::too_many_arguments)]
    pub fn attach_tab_hooks<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _tab_id: String,
        _window_id: WindowId,
        _workspace_id: String,
        _is_private: bool,
        _initial_scroll_y: Option<u32>,
        _allowed_user_local_file: Option<String>,
        _shield: Arc<SharedShield>,
        _boost_css_map: Arc<Mutex<HashMap<String, String>>>,
        _download_settings: Arc<Mutex<DownloadSettings>>,
        _block_heavy_media: Arc<AtomicBool>,
        _shortcut_map: Arc<Mutex<ShortcutMap>>,
        _locale_strings: Arc<Mutex<LocaleStrings>>,
        _proxy_auth: Option<(String, String)>,
        _proxy_port: u16,
        _proxy: EventLoopProxy<UserEvent>,
    ) {
    }
}

pub use imp::{
    attach_chrome_webview_hooks, attach_tab_hooks, chrome_css_to_phys_scale, cleanup_tab_hooks,
};

#[cfg(test)]
mod tests {
    use super::{
        challenge_matches_proxy_realm, map_process_failed_kind_raw, uri_matches_local_proxy,
    };

    #[test]
    fn map_process_failed_kind_raw_handles_fatal_and_recoverable_codes() {
        assert_eq!(
            map_process_failed_kind_raw(0),
            Some("ERR_BROWSER_PROCESS_EXITED")
        );
        assert_eq!(map_process_failed_kind_raw(1), Some("STATUS_BREAKPOINT"));
        assert_eq!(map_process_failed_kind_raw(2), Some("ERR_TAB_UNRESPONSIVE"));
        assert_eq!(map_process_failed_kind_raw(3), None);
        assert_eq!(map_process_failed_kind_raw(-1), None);
    }

    #[test]
    fn challenge_matches_proxy_realm_requires_exact_secret_session_realm() {
        let realm = "aether-550e8400-e29b-41d4-a716-446655440000";
        assert!(challenge_matches_proxy_realm(
            &format!("Basic realm=\"{realm}\""),
            realm
        ));
        assert!(challenge_matches_proxy_realm(
            &format!("  basic   realm=\"{realm}\"  "),
            realm
        ));
        // Reject wrong realm, empty realm, non-Basic schemes, and extra parameters
        assert!(!challenge_matches_proxy_realm(
            "Basic realm=\"other-site\"",
            realm
        ));
        assert!(!challenge_matches_proxy_realm(
            &format!("Digest realm=\"{realm}\""),
            realm
        ));
        assert!(!challenge_matches_proxy_realm(
            &format!("Basic realm=\"{realm}\", charset=\"UTF-8\""),
            realm
        ));
        assert!(!challenge_matches_proxy_realm("Basic realm=\"\"", ""));
    }

    #[test]
    fn uri_matches_local_proxy_enforces_strict_loopback_ip_and_port() {
        assert!(uri_matches_local_proxy("http://127.0.0.1:49152", 49152));
        assert!(uri_matches_local_proxy("http://127.0.0.1:49152/", 49152));
        assert!(uri_matches_local_proxy(
            "HTTP://127.0.0.1:49152/path",
            49152
        ));
        assert!(uri_matches_local_proxy("127.0.0.1:49152", 49152));

        // Reject disabled proxy port, wrong port, missing port, and non-HTTP schemes
        assert!(!uri_matches_local_proxy("http://127.0.0.1:49152", 0));
        assert!(!uri_matches_local_proxy("127.0.0.1:49152", 0));
        assert!(!uri_matches_local_proxy("http://127.0.0.1:8080", 49152));
        assert!(!uri_matches_local_proxy("http://127.0.0.1", 49152));
        assert!(!uri_matches_local_proxy("https://127.0.0.1:49152", 49152));
        assert!(!uri_matches_local_proxy("socks5://127.0.0.1:49152", 49152));

        // Reject userinfo, localhost, IPv6, integer/octal IP spoofs, and external domains
        assert!(!uri_matches_local_proxy(
            "http://user@127.0.0.1:49152",
            49152
        ));
        assert!(!uri_matches_local_proxy(
            "http://127.0.0.1:49152@evil.com",
            49152
        ));
        assert!(!uri_matches_local_proxy("http://localhost:49152", 49152));
        assert!(!uri_matches_local_proxy("http://[::1]:49152", 49152));
        assert!(!uri_matches_local_proxy("http://0177.0.0.1:49152", 49152));
        assert!(!uri_matches_local_proxy("http://0x7f.0.0.1:49152", 49152));
        assert!(!uri_matches_local_proxy("http://127.0.0.2:49152", 49152));
        assert!(!uri_matches_local_proxy("https://evil.example/401", 49152));
        assert!(!uri_matches_local_proxy("", 49152));
    }

    #[test]
    fn parse_link_click_web_message_requires_auth_token_and_top_frame_origin() {
        let tok = "aether-link-token-secret";
        let top = "https://example.com/page";
        assert_eq!(
            super::parse_link_click_web_message(
                r#"{"__aetherToken":"aether-link-token-secret","type":"__aether_link_click","button":1,"ctrl":false,"shift":false}"#,
                tok,
                "https://example.com/page?tab=1",
                top,
            ),
            Some(super::LinkClickMessage {
                button: 1,
                ctrl: false,
                shift: false,
            })
        );
        assert_eq!(
            super::parse_link_click_web_message(
                r#"{"__aetherToken":"aether-link-token-secret","type":"__aether_link_click","button":0,"ctrl":true,"shift":true}"#,
                tok,
                top,
                top,
            ),
            Some(super::LinkClickMessage {
                button: 0,
                ctrl: true,
                shift: true,
            })
        );
        // Missing token, wrong token, or cross-origin source MUST be rejected.
        assert_eq!(
            super::parse_link_click_web_message(
                r#"{"type":"__aether_link_click","button":1,"ctrl":false,"shift":false}"#,
                tok,
                top,
                top,
            ),
            None
        );
        assert_eq!(
            super::parse_link_click_web_message(
                r#"{"__aetherToken":"wrong-token","type":"__aether_link_click","button":1,"ctrl":false,"shift":false}"#,
                tok,
                top,
                top,
            ),
            None
        );
        assert_eq!(
            super::parse_link_click_web_message(
                r#"{"__aetherToken":"aether-link-token-secret","type":"__aether_link_click","button":1,"ctrl":false,"shift":false}"#,
                tok,
                "https://evil-iframe.example/frame",
                top,
            ),
            None
        );
        // Normal left click without ctrl or unrelated message types are ignored.
        assert_eq!(
            super::parse_link_click_web_message(
                r#"{"__aetherToken":"aether-link-token-secret","type":"__aether_link_click","button":0,"ctrl":false,"shift":false}"#,
                tok,
                top,
                top,
            ),
            None
        );
        assert_eq!(
            super::parse_link_click_web_message(
                r#"{"__aetherToken":"aether-link-token-secret","type":"other","button":1}"#,
                tok,
                top,
                top,
            ),
            None
        );
        assert_eq!(
            super::parse_link_click_web_message("not json", tok, top, top),
            None
        );

        let js = super::link_click_tracker_js(tok);
        assert!(js.contains("if (window !== window.top) return;"));
        assert!(js.contains("__aetherToken"));
        assert!(js.contains(tok));
        assert!(js.contains("__aether_link_click"));
        assert!(js.contains("composedPath"));
        assert!(js.contains("a[href], area[href]"));
        assert!(js.contains("mousedown"));
        assert!(js.contains("auxclick"));
    }

    #[test]
    fn proxy_auth_username_for_workspace_encodes_ws_prefix_and_roundtrips() {
        assert_eq!(
            super::proxy_auth_username_for_workspace("ws-work"),
            "ws-ws-work"
        );
        assert_eq!(
            aether_tunnel::lanes::parse_workspace_isolation_key(
                &super::proxy_auth_username_for_workspace("ws-work")
            )
            .as_deref(),
            Some("ws-work")
        );
        assert_eq!(
            super::proxy_auth_username_for_workspace("Research"),
            "ws-research"
        );
        assert_eq!(
            aether_tunnel::lanes::parse_workspace_isolation_key(
                &super::proxy_auth_username_for_workspace("Research")
            )
            .as_deref(),
            Some("research")
        );
        // Empty or unsafe workspace IDs fall back to default "aether".
        assert_eq!(super::proxy_auth_username_for_workspace(""), "aether");
        assert_eq!(
            super::proxy_auth_username_for_workspace("bad:user"),
            "aether"
        );
    }

    #[test]
    fn sanitize_chrome_com_scale_combines_rasterization_and_zoom_within_bounds() {
        assert_eq!(super::sanitize_chrome_com_scale(1.0, 1.0), Some(1.0));
        assert_eq!(super::sanitize_chrome_com_scale(1.2, 1.0), Some(1.2));
        assert_eq!(super::sanitize_chrome_com_scale(1.25, 1.2), Some(1.5));
        assert_eq!(super::sanitize_chrome_com_scale(2.0, 2.0), Some(4.0));
        assert_eq!(super::sanitize_chrome_com_scale(1.5, f64::NAN), Some(1.5));
        assert_eq!(super::sanitize_chrome_com_scale(1.5, 0.0), Some(1.5));
        assert_eq!(super::sanitize_chrome_com_scale(0.0, 1.0), None);
        assert_eq!(super::sanitize_chrome_com_scale(f64::NAN, 1.0), None);
        assert_eq!(super::sanitize_chrome_com_scale(0.25, 1.0), None);
        assert_eq!(super::sanitize_chrome_com_scale(4.5, 1.0), None);
    }
}
