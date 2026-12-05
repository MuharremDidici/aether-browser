//! Native Windows WebView2 COM hooks for Aether Browser v2:
//! - Hardened WebView2 privacy defaults (Edge autofill/password autosave OFF, Tracking Prevention ON)
//! - Zero-parse `PostWebMessageAsJson` Chrome IPC & CSPRNG-authenticated page WebMessage bridge
//! - Real network-level Ad/Tracker/Cryptominer/Malware/Annoyance blocking (`add_WebResourceRequested`)
//!   with accurate main-frame vs iframe (`subdocument`) detection, `$redirect` surrogates,
//!   `Sec-GPC: 1` header injection, per-site HTTPS-Only upgrades, and zero fingerprinting header oracles
//! - Navigation security gate (`add_NavigationStarting` & `add_NewWindowRequested`):
//!   protocol allowlist, Safe Browsing / IDN homograph warning interstitial, tracking param stripping,
//!   and user-initiated popup blocking
//! - Real per-site Permissions Manager (`add_PermissionRequested`) with interactive deferral prompt registry
//! - Hardened Downloads & Win32 native folder picker (`IFileOpenDialog` `FOS_PICKFOLDERS`)
//! - Submodules: `cdp`, `theme_eco`, `process_info`, `context_menu`, `cutouts`, `downloads`,
//!   `ipc_bridge`, and `permissions`.

pub mod cdp;
pub mod context_menu;
pub mod cutouts;
pub mod downloads;
pub mod ipc_bridge;
pub mod permissions;
pub mod process_info;
pub mod theme_eco;

use crate::events::UserEvent;
use aether_core::models::{CertificateSummary, INTERNAL_ERROR_URL};
use aether_shield::ShieldEngine;
use base64::Engine as _;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tao::event_loop::EventLoopProxy;
use wry::WebView;

#[allow(unused_imports)]
pub use cdp::{
    apply_network_throttle_cdp, apply_translated_nodes, build_clear_origin_storage_cdp_params,
    capture_fullpage_screenshot_cdp, capture_region_screenshot_cdp, capture_screenshot_async,
    clear_origin_storage_cdp, extract_reader_content_async, extract_translatable_nodes_async,
    find_in_page, parse_png_dimensions, print_to_pdf_async, restore_translated_nodes, stop_find,
};
pub use cutouts::{
    apply_webview_cutouts, notify_parent_position_changed, sync_webview_to_client_rect,
    OverlayCutoutRect,
};
#[allow(unused_imports)]
pub use downloads::{
    cancel_download, compute_file_sha256, inspect_download_safety, pause_download,
    pick_folder_dialog, resume_download, DownloadSettings,
};
#[allow(unused_imports)]
pub use ipc_bridge::{
    fill_credentials_in_tab, fill_credentials_in_tab_if_empty, format_ipc_event_json,
    format_ipc_response_json, post_chrome_event, post_chrome_json, show_selection_translation,
    write_text_to_clipboard,
};
#[allow(unused_imports)]
pub use permissions::{
    attach_permission_handler, cancel_pending_permissions_for_tab, resolve_pending_permission,
    PermissionsStore,
};
#[allow(unused_imports)]
pub use process_info::{
    evict_extended_cache_for_env, get_webview_env_key, get_webview_process_extended_infos,
    get_webview_process_pids, prune_extended_cache, ProcessExtendedInfo,
};
#[allow(unused_imports)]
pub use theme_eco::{
    apply_background_eco_throttle, apply_user_agent_preset, build_background_eco_throttle_script,
    build_chromium_hardening_args, clear_webview2_browsing_data,
    clear_webview2_browsing_data_granular, control_tab_media, map_theme_to_color_scheme_name,
    resume_webview, set_memory_usage_target_low, set_preferred_color_scheme, set_webview_muted,
    set_zoom_factor, suspend_webview, update_tracking_prevention,
};

/// Returns `true` when a subresource request is heavy media/video eligible for Eco `block_heavy_media`.
pub(crate) fn is_heavy_media_request(res_type: &str, uri: &str) -> bool {
    if res_type == "media" {
        return true;
    }
    if !matches!(res_type, "fetch" | "xhr" | "other") {
        return false;
    }
    let path_end = uri.find(['?', '#']).unwrap_or(uri.len());
    let lower = uri[..path_end].to_ascii_lowercase();
    matches!(
        lower.rsplit('.').next(),
        Some("mp4" | "webm" | "m3u8" | "mpd" | "m4s" | "m4v" | "mov" | "mkv" | "avi" | "flv")
    )
}

/// Returns `true` when `raw_url` is an `https://` interactive OAuth / SSO sign-in popup URL
/// whose `window.opener` and cookie flow must stay intact.
pub(crate) fn is_trusted_oauth_popup_url(raw_url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw_url) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    let host = parsed
        .host_str()
        .unwrap_or("")
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let path = parsed.path().to_ascii_lowercase();

    match host.as_str() {
        "accounts.google.com"
        | "appleid.apple.com"
        | "login.microsoftonline.com"
        | "login.live.com" => true,
        "github.com" => path.starts_with("/login/oauth") || path.starts_with("/sessions/"),
        "x.com" | "api.x.com" | "twitter.com" | "api.twitter.com" => {
            path.starts_with("/i/oauth") || path.starts_with("/oauth/") || path.starts_with("/i/flow/")
        }
        _ => false,
    }
}

pub(crate) fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// Maps a `COREWEBVIEW2_WEB_ERROR_STATUS` raw integer to `(kind, code)` for `aether://error`,
/// returning `None` for benign cancellations/aborts during rapid redirects.
pub(crate) fn map_web_error_status_code(status_raw: i32) -> Option<(&'static str, &'static str)> {
    match status_raw {
        9 | 14 => None, // CONNECTION_ABORTED | OPERATION_CANCELED
        1 => Some(("cert", "ERR_CERT_COMMON_NAME_INVALID")),
        2 => Some(("cert", "ERR_CERT_DATE_INVALID")),
        3 => Some(("cert", "ERR_BAD_SSL_CLIENT_AUTH_CERT")),
        4 => Some(("cert", "ERR_CERT_REVOKED")),
        5 => Some(("cert", "ERR_CERT_INVALID")),
        6 => Some(("offline", "ERR_ADDRESS_UNREACHABLE")),
        7 => Some(("offline", "ERR_TIMED_OUT")),
        8 => Some(("generic", "ERR_INVALID_HTTP_RESPONSE")),
        10 => Some(("offline", "ERR_CONNECTION_RESET")),
        11 => Some(("offline", "ERR_INTERNET_DISCONNECTED")),
        12 => Some(("offline", "ERR_CONNECTION_FAILED")),
        13 => Some(("dns", "ERR_NAME_NOT_RESOLVED")),
        15 => Some(("generic", "ERR_TOO_MANY_REDIRECTS")),
        16 => Some(("generic", "ERR_UNEXPECTED")),
        17 => Some(("blocked", "ERR_AUTH_REQUIRED")),
        18 => Some(("blocked", "ERR_PROXY_AUTH_REQUIRED")),
        _ => Some(("generic", "ERR_FAILED")),
    }
}

/// Builds a canonical `aether://error?url=...&kind=...&code=...` display URL.
pub(crate) fn build_aether_error_url(failed_url: &str, kind: &str, code: &str) -> String {
    let enc_url: String = url::form_urlencoded::byte_serialize(failed_url.as_bytes()).collect();
    let enc_kind: String = url::form_urlencoded::byte_serialize(kind.as_bytes()).collect();
    let enc_code: String = url::form_urlencoded::byte_serialize(code.as_bytes()).collect();
    format!("{INTERNAL_ERROR_URL}?url={enc_url}&kind={enc_kind}&code={enc_code}")
}

/// Computes an uppercase colon-separated SHA-256 fingerprint from DER bytes.
pub(crate) fn sha256_colon_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 3);
    for (idx, b) in digest.iter().enumerate() {
        if idx > 0 {
            out.push(':');
        }
        let _ = write!(&mut out, "{b:02X}");
    }
    out
}

/// Extracts DER certificate bytes from a PEM-encoded certificate block.
pub(crate) fn decode_pem_der_bytes(pem: &str) -> Option<Vec<u8>> {
    let mut body = String::new();
    let mut inside = false;
    for line in pem.lines() {
        let t = line.trim();
        if t.starts_with("-----BEGIN CERTIFICATE-----") {
            inside = true;
            continue;
        }
        if t.starts_with("-----END CERTIFICATE-----") {
            break;
        }
        if inside {
            body.push_str(t);
        }
    }
    if body.is_empty() {
        return None;
    }
    base64::engine::general_purpose::STANDARD.decode(body).ok()
}

/// Parses a CDP `Security.visibleSecurityStateChanged` event payload into `CertificateSummary`.
pub(crate) fn parse_cdp_visible_security_state(json_raw: &str) -> Option<CertificateSummary> {
    let root: Value = serde_json::from_str(json_raw).ok()?;
    let vis = root.get("visibleSecurityState")?;
    let sec_state = vis
        .get("securityState")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let cert_state = vis.get("certificateSecurityState")?;
    let subject_name = cert_state
        .get("subjectName")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let issuer_name = cert_state
        .get("issuer")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if subject_name.is_empty() && issuer_name.is_empty() {
        return None;
    }
    let valid_start = cert_state
        .get("validFrom")
        .and_then(|v| v.as_f64())
        .map(|s| s.max(0.0) as u64)
        .unwrap_or(0);
    let valid_expiry = cert_state
        .get("validTo")
        .and_then(|v| v.as_f64())
        .map(|s| s.max(0.0) as u64)
        .unwrap_or(0);
    let protocol = cert_state
        .get("protocol")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(String::from);
    let fingerprint = cert_state
        .get("certificate")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|v| v.as_str())
        .and_then(|b64| base64::engine::general_purpose::STANDARD.decode(b64).ok())
        .map(|der| sha256_colon_hex(&der))
        .unwrap_or_default();

    let is_verified = sec_state == "secure";
    let cert_error = if !is_verified && (sec_state == "insecure" || sec_state == "insecure-broken") {
        Some("TLS certificate verification warning".to_string())
    } else {
        None
    };

    Some(CertificateSummary {
        subject_name,
        issuer_name,
        valid_start,
        valid_expiry,
        fingerprint,
        protocol,
        is_verified,
        cert_error,
    })
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn build_site_boost_script(css: &str) -> String {
    let trimmed = css.trim();
    if trimmed.is_empty() {
        "(() => { if (window !== window.top) return; const el = document.getElementById('aether-site-boost'); if (el) el.remove(); })()".to_string()
    } else {
        let css_json = serde_json::to_string(trimmed).unwrap_or_else(|_| "\"\"".into());
        format!(
            "(() => {{ if (window !== window.top) return; try {{ let el = document.getElementById('aether-site-boost'); if (!el) {{ el = document.createElement('style'); el.id = 'aether-site-boost'; (document.head || document.documentElement).appendChild(el); }} el.textContent = {css_json}; }} catch (_) {{}} }})()"
        )
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::cell::RefCell;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Settings4, ICoreWebView2_12, ICoreWebView2_14, ICoreWebView2_15,
        ICoreWebView2_2, ICoreWebView2_8, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
        COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN, COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC,
        COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN, COREWEBVIEW2_WEB_RESOURCE_CONTEXT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST,
    };
    use webview2_com::{
        take_pwstr, AcceleratorKeyPressedEventHandler,
        AddScriptToExecuteOnDocumentCreatedCompletedHandler,
        ContainsFullScreenElementChangedEventHandler, DOMContentLoadedEventHandler,
        DevToolsProtocolEventReceivedEventHandler, FaviconChangedEventHandler,
        FocusChangedEventHandler, HistoryChangedEventHandler,
        IsDocumentPlayingAudioChangedEventHandler, NavigationCompletedEventHandler,
        NavigationStartingEventHandler, NewWindowRequestedEventHandler,
        ServerCertificateErrorDetectedEventHandler, SourceChangedEventHandler,
        StatusBarTextChangedEventHandler, WebResourceRequestedEventHandler,
    };
    use windows::core::{w, Interface, HSTRING, PWSTR};
    use windows::Win32::Foundation::{GlobalFree, HGLOBAL, HWND};
    use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
    use windows::Win32::System::Com::IStream;
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, VK_CONTROL, VK_MBUTTON, VK_MENU, VK_SHIFT,
    };
    use wry::WebViewExtWindows;

    thread_local! {
        static TAB_GENERIC_SCRIPTS: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
    }

    pub fn cleanup_tab_hooks(tab_id: &str) {
        TAB_GENERIC_SCRIPTS.with(|m| {
            m.borrow_mut().remove(tab_id);
        });
        permissions::unregister_tab_context(tab_id);
        permissions::cancel_pending_permissions_for_tab(tab_id);
    }

    /// Creates a COM `IStream` owning a copy of `bytes` for serving `$redirect` surrogate responses.
    fn bytes_to_istream(bytes: &[u8]) -> Option<IStream> {
        unsafe {
            if bytes.is_empty() {
                return CreateStreamOnHGlobal(HGLOBAL::default(), true).ok();
            }
            let hglobal = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
            let ptr = GlobalLock(hglobal) as *mut u8;
            if ptr.is_null() {
                let _ = GlobalFree(Some(hglobal));
                return None;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
            let _ = GlobalUnlock(hglobal);
            match CreateStreamOnHGlobal(hglobal, true) {
                Ok(stream) => {
                    let _ = stream.SetSize(bytes.len() as u64);
                    Some(stream)
                }
                Err(_) => {
                    let _ = GlobalFree(Some(hglobal));
                    None
                }
            }
        }
    }

    fn resource_context_to_str(ctx: COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> &'static str {
        if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT {
            "document"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT {
            "script"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE {
            "image"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET {
            "stylesheet"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST {
            "xhr"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH {
            "fetch"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA {
            "media"
        } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT {
            "font"
        } else {
            "other"
        }
    }

    pub(super) fn map_accelerator_to_shortcut(
        vk: u32,
        ctrl: bool,
        shift: bool,
        alt: bool,
    ) -> Option<(&'static str, bool)> {
        match (ctrl, shift, alt, vk) {
            (true, false, false, 0x54) => Some(("tab.new", true)),
            (true, false, false, 0x57) => Some(("tab.close", true)),
            (true, false, false, 0x73) => Some(("tab.close", true)),
            (true, true, false, 0x54) => Some(("tab.reopen", true)),
            (true, true, false, 0x41) => Some(("tab.search", true)),
            (true, true, false, 0x45) => Some(("tab.hibernateAll", true)),
            (true, true, false, 0x43) => Some(("nav.copy-clean-url", true)),
            (false, false, true, 0x5A) => Some(("ui.toggle-zen-mode", true)),
            (true, true, false, 0x2E) => Some(("privacy.clear-data", true)),
            (true, true, false, 0x4E) => Some(("privacy.privateTab", true)),
            (true, false, false, 0x4E) => Some(("window.new", true)),
            (false, false, false, 0x72) => Some(("tools.findNext", true)),
            (false, true, false, 0x72) => Some(("tools.findPrev", true)),
            (true, false, false, 0x09) => Some(("tab.next", true)),
            (true, false, false, 0x22) => Some(("tab.next", true)),
            (true, true, false, 0x09) => Some(("tab.prev", true)),
            (true, false, false, 0x21) => Some(("tab.prev", true)),
            (true, false, false, 0x31) => Some(("tab.index.1", true)),
            (true, false, false, 0x32) => Some(("tab.index.2", true)),
            (true, false, false, 0x33) => Some(("tab.index.3", true)),
            (true, false, false, 0x34) => Some(("tab.index.4", true)),
            (true, false, false, 0x35) => Some(("tab.index.5", true)),
            (true, false, false, 0x36) => Some(("tab.index.6", true)),
            (true, false, false, 0x37) => Some(("tab.index.7", true)),
            (true, false, false, 0x38) => Some(("tab.index.8", true)),
            (true, false, false, 0x39) => Some(("tab.index.9", true)),

            (true, false, false, 0x4C) => Some(("nav.focusOmnibox", true)),
            (false, false, true, 0x44) => Some(("nav.focusOmnibox", true)),
            (false, false, false, 0x75) => Some(("nav.focusOmnibox", true)),
            (true, false, false, 0x4B) => Some(("view.commandPalette", true)),
            (true, true, false, 0x50) => Some(("view.commandPalette", true)),
            (true, false, false, 0x52) => Some(("nav.reload", true)),
            (false, false, false, 0x74) => Some(("nav.reload", true)),
            (true, true, false, 0x52) => Some(("nav.hardReload", true)),
            (true, false, false, 0x74) => Some(("nav.hardReload", true)),
            (false, false, true, 0x25) => Some(("nav.back", true)),
            (false, false, true, 0x27) => Some(("nav.forward", true)),
            (false, false, true, 0x24) => Some(("nav.home", true)),
            (false, false, false, 0x1B) => Some(("nav.escape", false)),

            (true, false, false, 0x46) => Some(("tools.findInPage", true)),
            (true, false, false, 0x48) => Some(("tools.history", true)),
            (true, false, false, 0x4A) => Some(("tools.downloads", true)),
            (true, false, false, 0x44) => Some(("tools.bookmark", true)),
            (true, false, false, 0x42) => Some(("view.sidebar", true)),
            (true, true, false, 0x42) => Some(("view.bookmarksBar", true)),
            (true, true, false, 0x56) => Some(("view.verticalTabs", true)),
            (true, false, true, 0x52) => Some(("tools.readerMode", true)),
            (true, true, false, 0x53) => Some(("tools.screenshot", true)),
            (true, true, false, 0x59) => Some(("tab.visual-switcher", true)),
            (true, true, false, 0x55) => Some(("security.shieldPopover", true)),
            (true, false, false, 0xBC) => Some(("app.settings", true)),
            (true, false, false, 0x50) => Some(("tools.print", true)),
            (true, false, false, 0x55) => Some(("tools.viewSource", true)),
            (true, false, false, 0xDC) => Some(("view.splitView", true)),
            (false, false, false, 0x7A) => Some(("window.fullscreen", true)),
            (false, false, false, 0x7B) => Some(("tools.devTools", true)),
            (true, true, false, 0x49) => Some(("tools.devTools", true)),

            (true, _, false, 0xBB | 0x6B) => Some(("view.zoomIn", true)),
            (true, _, false, 0xBD | 0x6D) => Some(("view.zoomOut", true)),
            (true, false, false, 0x30 | 0x60) => Some(("view.zoomReset", true)),

            _ => None,
        }
    }

    pub fn attach_accelerator_keys(webview: &WebView, proxy: EventLoopProxy<UserEvent>) {
        unsafe {
            let controller = webview.controller();
            let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_ctrl, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN;
                let _ = args.KeyEventKind(&mut kind);
                if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                    && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
                {
                    return Ok(());
                }

                let mut vk = 0u32;
                let _ = args.VirtualKey(&mut vk);

                let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
                let alt = (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;

                if let Some((shortcut_id, swallow)) =
                    map_accelerator_to_shortcut(vk, ctrl, shift, alt)
                {
                    if swallow {
                        let _ = args.SetHandled(true);
                    }
                    let _ = proxy.send_event(UserEvent::ShortcutTriggered(shortcut_id.to_string()));
                }
                Ok(())
            }));
            let mut token = 0i64;
            let _ = controller.add_AcceleratorKeyPressed(&handler, &mut token);
        }
    }

    pub fn refresh_tab_shield_script_with_js(
        webview: &WebView,
        tab_id: &str,
        cosmetic_js: &str,
    ) {
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                return;
            };
            let prev_id = TAB_GENERIC_SCRIPTS.with(|m| m.borrow_mut().remove(tab_id));
            if let Some(old_id) = prev_id {
                let _ = core.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(old_id));
            }
            if !cosmetic_js.is_empty() {
                let tid = tab_id.to_string();
                let done =
                    AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
                        move |_hr, id_str| {
                            if !id_str.is_empty() {
                                TAB_GENERIC_SCRIPTS.with(|m| {
                                    m.borrow_mut().insert(tid.clone(), id_str);
                                });
                            }
                            Ok(())
                        },
                    ));
                let _ =
                    core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(cosmetic_js), &done);
            }
        }
    }

    pub fn focus_webview(webview: &WebView) {
        unsafe {
            let _ = webview
                .controller()
                .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }

    pub fn open_devtools(webview: &WebView) {
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                let _ = core.OpenDevToolsWindow();
            }
        }
    }

    pub fn go_back(webview: &WebView) {
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                let _ = core.GoBack();
            }
        }
    }

    pub fn go_forward(webview: &WebView) {
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                let _ = core.GoForward();
            }
        }
    }

    pub fn reload(webview: &WebView, ignore_cache: bool) {
        if ignore_cache {
            let _ = webview.evaluate_script("location.reload(true)");
        } else {
            unsafe {
                if let Ok(core) = webview.controller().CoreWebView2() {
                    let _ = core.Reload();
                }
            }
        }
    }

    pub fn stop(webview: &WebView) {
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                let _ = core.Stop();
            }
        }
    }

    pub fn apply_site_boost_css(webview: &WebView, css: &str) {
        let script = build_site_boost_script(css);
        let _ = webview.evaluate_script(&script);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn attach_tab_hooks(
        webview: &WebView,
        tab_id: String,
        is_private: bool,
        initial_scroll_y: Option<u32>,
        shield: Arc<Mutex<ShieldEngine>>,
        boost_css_map: Arc<Mutex<HashMap<String, String>>>,
        download_settings: Arc<Mutex<DownloadSettings>>,
        block_heavy_media: Arc<AtomicBool>,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        attach_accelerator_keys(webview, proxy.clone());

        unsafe {
            let controller = webview.controller();
            let Ok(core) = controller.CoreWebView2() else {
                return;
            };
            let mut owner_hwnd = HWND::default();
            let _ = controller.ParentWindow(&mut owner_hwnd);

            permissions::register_tab_context(core.as_raw() as usize, tab_id.clone(), proxy.clone());

            {
                let focus_tab_id = tab_id.clone();
                let focus_proxy = proxy.clone();
                let focus_handler = FocusChangedEventHandler::create(Box::new(move |_, _| {
                    let _ = focus_proxy
                        .send_event(UserEvent::TabWebViewFocused(focus_tab_id.clone()));
                    Ok(())
                }));
                let mut token = 0i64;
                let _ = controller.add_GotFocus(&focus_handler, &mut token);
            }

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

            let init_shield = shield.lock().ok().map(|guard| {
                let cfg = guard.config();
                let block_3p = cfg.enabled && cfg.block_third_party_cookies;
                let cosmetic_js = guard.cosmetic_script("*");
                (block_3p, cosmetic_js)
            });
            if let Some((block_3p, cosmetic_js)) = init_shield {
                theme_eco::update_tracking_prevention(webview, block_3p);
                refresh_tab_shield_script_with_js(webview, &tab_id, &cosmetic_js);
            }

            ipc_bridge::attach_page_webmessage_bridge(&core, &tab_id, proxy.clone());

            let current_top_url: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));

            {
                enum NavOutcome {
                    Disallow,
                    Threat {
                        kind: String,
                        rule: Option<String>,
                    },
                    Redirect(String),
                    Allow {
                        is_http: bool,
                        site_js: String,
                    },
                }

                let shield_nav = shield.clone();
                let proxy_nav = proxy.clone();
                let tab_id_nav = tab_id.clone();
                let top_url_nav = current_top_url.clone();
                let prev_script_id: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
                let nav_handler = NavigationStartingEventHandler::create(Box::new(
                    move |sender, args| {
                        let (Some(sender), Some(args)) = (sender, args) else {
                            return Ok(());
                        };
                        let mut uri_raw = PWSTR::null();
                        if args.Uri(&mut uri_raw).is_err() {
                            return Ok(());
                        }
                        let uri = take_pwstr(uri_raw);
                        if uri.is_empty() || uri.eq_ignore_ascii_case("about:blank") {
                            return Ok(());
                        }

                        let is_http = uri.starts_with("http://") || uri.starts_with("https://");
                        let is_oauth = is_http && super::is_trusted_oauth_popup_url(&uri);

                        let outcome = shield_nav
                            .lock()
                            .map(|mut g| {
                                if !g.is_url_allowed(&uri) {
                                    return NavOutcome::Disallow;
                                }
                                if is_http {
                                    if let Some(t) = g.check_main_frame_threat(&uri) {
                                        return NavOutcome::Threat {
                                            kind: t.kind,
                                            rule: t.rule,
                                        };
                                    }
                                    if !is_oauth && g.config().enabled {
                                        let (clean, stripped) = g.sanitize_url_with_count(&uri);
                                        let upgraded_https = uri.starts_with("http://")
                                            && clean.starts_with("https://");
                                        if (stripped > 0 || upgraded_https)
                                            && clean != uri
                                            && clean != "about:blank"
                                        {
                                            return NavOutcome::Redirect(clean);
                                        }
                                    }
                                    let site_js = g.cosmetic_script(&uri);
                                    return NavOutcome::Allow {
                                        is_http: true,
                                        site_js,
                                    };
                                }
                                NavOutcome::Allow {
                                    is_http: false,
                                    site_js: String::new(),
                                }
                            })
                            .unwrap_or(NavOutcome::Disallow);

                        match outcome {
                            NavOutcome::Disallow => {
                                let _ = args.SetCancel(true);
                            }
                            NavOutcome::Threat { kind, rule } => {
                                let _ = args.SetCancel(true);
                                let _ = proxy_nav.send_event(UserEvent::ShieldBlockedRequest {
                                    tab_id: tab_id_nav.clone(),
                                    url: uri.clone(),
                                    resource_type: "document".to_string(),
                                    category: kind,
                                    rule_matched: rule
                                        .unwrap_or_else(|| "aether:safe-browsing".to_string()),
                                    timestamp: aether_core::models::now_millis(),
                                });
                                let _ = proxy_nav.send_event(UserEvent::ShieldStatsChanged);
                                let _ = proxy_nav.send_event(UserEvent::TabNavigationError {
                                    tab_id: tab_id_nav.clone(),
                                    url: uri,
                                    kind: "blocked".to_string(),
                                    code: "SAFE_BROWSING".to_string(),
                                });
                            }
                            NavOutcome::Redirect(clean_url) => {
                                let _ = args.SetCancel(true);
                                let _ = sender.Navigate(&HSTRING::from(clean_url));
                                let _ = proxy_nav.send_event(UserEvent::ShieldStatsChanged);
                            }
                            NavOutcome::Allow { is_http, site_js } => {
                                if is_http {
                                    if let Ok(mut top) = top_url_nav.lock() {
                                        *top = uri;
                                    }
                                    if let Ok(mut prev) = prev_script_id.lock() {
                                        if let Some(old_id) = prev.take() {
                                            let _ = sender.RemoveScriptToExecuteOnDocumentCreated(
                                                &HSTRING::from(old_id),
                                            );
                                        }
                                    }
                                    if !site_js.is_empty() {
                                        let h = HSTRING::from(site_js);
                                        let id_store = prev_script_id.clone();
                                        let done =
                                            AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(
                                                Box::new(move |_hr, id_str| {
                                                    if !id_str.is_empty() {
                                                        if let Ok(mut prev) = id_store.lock() {
                                                            *prev = Some(id_str);
                                                        }
                                                    }
                                                    Ok(())
                                                }),
                                            );
                                        let _ = sender.AddScriptToExecuteOnDocumentCreated(&h, &done);
                                    }
                                }
                            }
                        }
                        Ok(())
                    },
                ));
                let mut token = 0i64;
                let _ = core.add_NavigationStarting(&nav_handler, &mut token);
            }

            {
                let tab_id_nc = tab_id.clone();
                let proxy_nc = proxy.clone();
                let top_url_nc = current_top_url.clone();
                let pending_scroll = Arc::new(Mutex::new(initial_scroll_y.filter(|&y| y > 0)));
                let nav_completed_handler = NavigationCompletedEventHandler::create(Box::new(
                    move |sender, args| {
                        let (Some(sender), Some(args)) = (sender, args) else {
                            return Ok(());
                        };
                        let mut is_success = windows::core::BOOL(0);
                        let _ = args.IsSuccess(&mut is_success);
                        if is_success.as_bool() {
                            if let Some(y) = pending_scroll.lock().ok().and_then(|mut g| g.take()) {
                                let script = format!(
                                    "(() => {{ try {{ requestAnimationFrame(() => window.scrollTo(0, {y})); setTimeout(() => window.scrollTo(0, {y}), 120); }} catch (_) {{}} }})()"
                                );
                                let _ = sender.ExecuteScript(&HSTRING::from(script), None);
                            }
                            return Ok(());
                        }
                        let mut status = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
                        let _ = args.WebErrorStatus(&mut status);
                        let Some((kind, code)) = map_web_error_status_code(status.0) else {
                            return Ok(());
                        };
                        let mut src_raw = PWSTR::null();
                        let src_url = if sender.Source(&mut src_raw).is_ok() {
                            take_pwstr(src_raw)
                        } else {
                            String::new()
                        };
                        let failed_url = if !src_url.is_empty()
                            && !src_url.eq_ignore_ascii_case("about:blank")
                            && !src_url.starts_with("data:")
                        {
                            src_url
                        } else {
                            top_url_nc.lock().map(|g| g.clone()).unwrap_or_default()
                        };
                        if failed_url.is_empty()
                            || failed_url.eq_ignore_ascii_case("about:blank")
                            || failed_url.starts_with(aether_core::models::INTERNAL_PROTOCOL)
                        {
                            return Ok(());
                        }
                        let _ = proxy_nc.send_event(UserEvent::TabNavigationError {
                            tab_id: tab_id_nc.clone(),
                            url: failed_url,
                            kind: kind.to_string(),
                            code: code.to_string(),
                        });
                        Ok(())
                    },
                ));
                let mut token = 0i64;
                let _ = core.add_NavigationCompleted(&nav_completed_handler, &mut token);
            }

            if let Ok(core14) = core.cast::<ICoreWebView2_14>() {
                let tab_id_cert = tab_id.clone();
                let proxy_cert = proxy.clone();
                let cert_err_handler = ServerCertificateErrorDetectedEventHandler::create(
                    Box::new(move |_sender, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let mut status = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
                        let _ = args.ErrorStatus(&mut status);
                        let mut uri_raw = PWSTR::null();
                        let req_uri = if args.RequestUri(&mut uri_raw).is_ok() {
                            take_pwstr(uri_raw)
                        } else {
                            String::new()
                        };
                        let error_code = map_web_error_status_code(status.0)
                            .map(|(_, c)| c.to_string())
                            .unwrap_or_else(|| "ERR_CERT_INVALID".to_string());

                        let mut subject_name = String::new();
                        let mut issuer_name = String::new();
                        let mut valid_start = 0u64;
                        let mut valid_expiry = 0u64;
                        let mut fingerprint = String::new();

                        if let Ok(cert) = args.ServerCertificate() {
                            let mut raw = PWSTR::null();
                            if cert.Subject(&mut raw).is_ok() {
                                subject_name = take_pwstr(raw);
                            }
                            let mut raw_iss = PWSTR::null();
                            if cert.Issuer(&mut raw_iss).is_ok() {
                                issuer_name = take_pwstr(raw_iss);
                            }
                            let mut vf = 0.0f64;
                            if cert.ValidFrom(&mut vf).is_ok() {
                                valid_start = vf.max(0.0) as u64;
                            }
                            let mut vt = 0.0f64;
                            if cert.ValidTo(&mut vt).is_ok() {
                                valid_expiry = vt.max(0.0) as u64;
                            }
                            let mut pem_raw = PWSTR::null();
                            if cert.ToPemEncoding(&mut pem_raw).is_ok() {
                                let pem = take_pwstr(pem_raw);
                                if let Some(der) = decode_pem_der_bytes(&pem) {
                                    fingerprint = sha256_colon_hex(&der);
                                }
                            }
                        }

                        let summary = CertificateSummary {
                            subject_name,
                            issuer_name,
                            valid_start,
                            valid_expiry,
                            fingerprint,
                            protocol: Some("TLS".to_string()),
                            is_verified: false,
                            cert_error: Some(error_code),
                        };
                        let _ = proxy_cert.send_event(UserEvent::TabCertificateUpdated {
                            tab_id: tab_id_cert.clone(),
                            url: req_uri,
                            certificate: summary,
                        });
                        Ok(())
                    }),
                );
                let mut token = 0i64;
                let _ = core14.add_ServerCertificateErrorDetected(&cert_err_handler, &mut token);
            }

            if let Ok(receiver) =
                core.GetDevToolsProtocolEventReceiver(w!("Security.visibleSecurityStateChanged"))
            {
                let tab_id_sec = tab_id.clone();
                let proxy_sec = proxy.clone();
                let top_url_sec = current_top_url.clone();
                let sec_handler = DevToolsProtocolEventReceivedEventHandler::create(Box::new(
                    move |_sender, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let mut json_raw = PWSTR::null();
                        if args.ParameterObjectAsJson(&mut json_raw).is_ok() {
                            let raw = take_pwstr(json_raw);
                            if let Some(summary) = parse_cdp_visible_security_state(&raw) {
                                let cur_url =
                                    top_url_sec.lock().map(|g| g.clone()).unwrap_or_default();
                                if cur_url.starts_with("https://") {
                                    let _ =
                                        proxy_sec.send_event(UserEvent::TabCertificateUpdated {
                                            tab_id: tab_id_sec.clone(),
                                            url: cur_url,
                                            certificate: summary,
                                        });
                                }
                            }
                        }
                        Ok(())
                    },
                ));
                let mut token = 0i64;
                if receiver
                    .add_DevToolsProtocolEventReceived(&sec_handler, &mut token)
                    .is_ok()
                {
                    let _ = core.CallDevToolsProtocolMethod(w!("Security.enable"), w!("{}"), None);
                }
            }

            {
                let shield_src = shield.clone();
                let top_url_src = current_top_url.clone();
                let src_handler =
                    SourceChangedEventHandler::create(Box::new(move |sender, _args| {
                        let Some(sender) = sender else {
                            return Ok(());
                        };
                        let mut src_raw = PWSTR::null();
                        if sender.Source(&mut src_raw).is_ok() {
                            let current_url = take_pwstr(src_raw);
                            if current_url.starts_with("http://")
                                || current_url.starts_with("https://")
                            {
                                if let Ok(mut top) = top_url_src.lock() {
                                    *top = current_url.clone();
                                }
                                let site_js = shield_src
                                    .lock()
                                    .map(|g| g.site_cosmetic_delta_script(&current_url))
                                    .unwrap_or_default();
                                if !site_js.is_empty() {
                                    let _ = sender.ExecuteScript(&HSTRING::from(site_js), None);
                                }
                            }
                        }
                        Ok(())
                    }));
                let mut token = 0i64;
                let _ = core.add_SourceChanged(&src_handler, &mut token);
            }

            if let Ok(core2) = core.cast::<ICoreWebView2_2>() {
                let shield_dom = shield.clone();
                let boosts_dom = boost_css_map;
                let dom_handler =
                    DOMContentLoadedEventHandler::create(Box::new(move |sender, _args| {
                        let Some(sender) = sender else {
                            return Ok(());
                        };
                        let mut src_raw = PWSTR::null();
                        if sender.Source(&mut src_raw).is_ok() {
                            let current_url = take_pwstr(src_raw);
                            if !current_url.is_empty() {
                                if let Ok(guard) = shield_dom.lock() {
                                    let site_js = guard.site_cosmetic_delta_script(&current_url);
                                    if !site_js.is_empty() {
                                        let _ = sender.ExecuteScript(&HSTRING::from(site_js), None);
                                    }
                                }
                                if let Ok(parsed) = url::Url::parse(&current_url) {
                                    let origin = parsed.origin().ascii_serialization();
                                    let boost_css = boosts_dom
                                        .lock()
                                        .ok()
                                        .and_then(|m| m.get(&origin).cloned());
                                    if let Some(css) = boost_css {
                                        if !css.trim().is_empty() {
                                            let boost_js = build_site_boost_script(&css);
                                            let _ = sender
                                                .ExecuteScript(&HSTRING::from(boost_js), None);
                                        }
                                    }
                                }
                            }
                        }
                        Ok(())
                    }));
                let mut token = 0i64;
                let _ = core2.add_DOMContentLoaded(&dom_handler, &mut token);
            }

            if let Ok(core8) = core.cast::<ICoreWebView2_8>() {
                let tab_id_aud = tab_id.clone();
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
                let _ = core8.add_IsDocumentPlayingAudioChanged(&aud_handler, &mut token);
            }

            {
                let tab_id_fs = tab_id.clone();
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
                let _ = core.add_ContainsFullScreenElementChanged(&fs_handler, &mut token);
            }

            let _ = core.AddWebResourceRequestedFilter(
                w!("*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            );
            let env = core
                .cast::<ICoreWebView2_2>()
                .ok()
                .and_then(|c2| c2.Environment().ok());

            let tab_id_req = tab_id.clone();
            let shield_req = shield.clone();
            let proxy_req = proxy.clone();
            let top_url_req = current_top_url;
            let block_heavy_media_req = block_heavy_media;
            let req_handler =
                WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
                    enum ReqAction {
                        Allow,
                        HttpsUpgrade,
                        Block(aether_shield::BlockDecision),
                        HeavyMediaBlock,
                    }

                    let Some(args) = args else {
                        return Ok(());
                    };
                    let Ok(request) = args.Request() else {
                        return Ok(());
                    };
                    let mut uri_raw = PWSTR::null();
                    if request.Uri(&mut uri_raw).is_err() {
                        return Ok(());
                    }
                    let uri = take_pwstr(uri_raw);

                    let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
                    let _ = args.ResourceContext(&mut ctx);
                    let res_type = resource_context_to_str(ctx);

                    let req_headers = request.Headers().ok();
                    let referer_url = req_headers
                        .as_ref()
                        .and_then(|hdrs| {
                            let mut ref_raw = PWSTR::null();
                            hdrs.GetHeader(w!("Referer"), &mut ref_raw)
                                .ok()
                                .map(|_| take_pwstr(ref_raw))
                        })
                        .filter(|s| !s.is_empty());

                    let sender_source = sender
                        .and_then(|s| {
                            let mut src_raw = PWSTR::null();
                            s.Source(&mut src_raw).ok().map(|_| take_pwstr(src_raw))
                        })
                        .unwrap_or_default();

                    let nav_top = top_url_req
                        .lock()
                        .map(|s| s.clone())
                        .unwrap_or_default();

                    let uri_no_frag = uri.split('#').next().unwrap_or(&uri);
                    let nav_top_no_frag = nav_top.split('#').next().unwrap_or(&nav_top);
                    let src_no_frag = sender_source.split('#').next().unwrap_or(&sender_source);

                    let is_main_frame = res_type == "document"
                        && ((!nav_top_no_frag.is_empty() && uri_no_frag == nav_top_no_frag)
                            || (referer_url.is_none()
                                && (src_no_frag.is_empty()
                                    || src_no_frag == "about:blank"
                                    || src_no_frag == uri_no_frag)));

                    let source_url = if is_main_frame {
                        uri.clone()
                    } else if !nav_top.is_empty() {
                        nav_top
                    } else if !sender_source.is_empty() && sender_source != "about:blank" {
                        sender_source
                    } else {
                        referer_url.unwrap_or_default()
                    };

                    let is_http = uri.starts_with("http://");
                    let is_http_or_https = is_http || uri.starts_with("https://");
                    let heavy_media_enabled = block_heavy_media_req.load(Ordering::Relaxed);
                    let is_heavy_media = heavy_media_enabled
                        && !is_main_frame
                        && is_heavy_media_request(res_type, &uri);

                    let (send_gpc, action) = shield_req
                        .lock()
                        .ok()
                        .map(|mut s| {
                            let gpc = res_type == "document"
                                && is_http_or_https
                                && s.should_send_gpc_for(&uri);
                            if is_main_frame && is_http && s.is_https_only_for(&uri) {
                                s.record_https_upgrade();
                                return (gpc, ReqAction::HttpsUpgrade);
                            }
                            let dec = s.check_request_with_frame(
                                &uri,
                                res_type,
                                &source_url,
                                Some(&tab_id_req),
                                is_main_frame,
                            );
                            if dec.blocked {
                                return (gpc, ReqAction::Block(dec));
                            }
                            if is_heavy_media
                                && !s.is_whitelisted(&source_url)
                                && !s.is_whitelisted(&uri)
                            {
                                return (gpc, ReqAction::HeavyMediaBlock);
                            }
                            (gpc, ReqAction::Allow)
                        })
                        .unwrap_or((false, ReqAction::Allow));

                    if send_gpc {
                        if let Some(ref hdrs) = req_headers {
                            let _ = hdrs.SetHeader(w!("Sec-GPC"), w!("1"));
                        }
                    }

                    let send_204_blocked = |env_ref: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment| {
                        let req_origin = req_headers
                            .as_ref()
                            .and_then(|hdrs| {
                                let mut orig_raw = PWSTR::null();
                                hdrs.GetHeader(w!("Origin"), &mut orig_raw)
                                    .ok()
                                    .map(|_| take_pwstr(orig_raw))
                            })
                            .filter(|s| {
                                !s.is_empty() && !s.contains('\r') && !s.contains('\n')
                            });
                        let headers_str = if let Some(origin) = req_origin {
                            format!(
                                "Access-Control-Allow-Origin: {origin}\r\nAccess-Control-Allow-Credentials: true\r\nCache-Control: no-store"
                            )
                        } else {
                            "Access-Control-Allow-Origin: *\r\nCache-Control: no-store".to_string()
                        };
                        let headers_h = HSTRING::from(headers_str);
                        if let Ok(resp) = env_ref.CreateWebResourceResponse(
                            None,
                            204,
                            w!("No Content"),
                            &headers_h,
                        ) {
                            let _ = args.SetResponse(&resp);
                        }
                    };

                    match action {
                        ReqAction::Allow => {}
                        ReqAction::HttpsUpgrade => {
                            if let Some(ref env) = env {
                                let upgraded = format!("https://{}", &uri[7..]);
                                let headers_h = HSTRING::from(format!(
                                    "Location: {upgraded}\r\nCache-Control: no-store"
                                ));
                                if let Ok(resp) = env.CreateWebResourceResponse(
                                    None,
                                    307,
                                    w!("Temporary Redirect"),
                                    &headers_h,
                                ) {
                                    let _ = args.SetResponse(&resp);
                                    let _ = proxy_req.send_event(UserEvent::ShieldStatsChanged);
                                }
                            }
                        }
                        ReqAction::HeavyMediaBlock => {
                            if let Some(ref env) = env {
                                send_204_blocked(env);
                            }
                        }
                        ReqAction::Block(dec) => {
                            if let Some(ref env) = env {
                                let mut served_surrogate = false;
                                if let (Some(mime), Some(bytes)) =
                                    (dec.redirect_mime.as_deref(), dec.redirect_bytes())
                                {
                                    if let Some(stream) = bytes_to_istream(&bytes) {
                                        let headers_h = HSTRING::from(format!(
                                            "Content-Type: {mime}\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store"
                                        ));
                                        if let Ok(resp) = env.CreateWebResourceResponse(
                                            &stream,
                                            200,
                                            w!("OK"),
                                            &headers_h,
                                        ) {
                                            let _ = args.SetResponse(&resp);
                                            served_surrogate = true;
                                        }
                                    }
                                }
                                if !served_surrogate {
                                    send_204_blocked(env);
                                }
                            }
                            let _ = proxy_req.send_event(UserEvent::ShieldBlockedRequest {
                                tab_id: tab_id_req.clone(),
                                url: uri,
                                resource_type: if !is_main_frame && res_type == "document" {
                                    "subdocument".to_string()
                                } else {
                                    res_type.to_string()
                                },
                                category: dec.category.unwrap_or_else(|| "ad".to_string()),
                                rule_matched: dec.rule.unwrap_or_else(|| "filter".to_string()),
                                timestamp: aether_core::models::now_millis(),
                            });
                            let _ = proxy_req.send_event(UserEvent::ShieldStatsChanged);
                        }
                    }
                    Ok(())
                }));
            let mut token = 0i64;
            let _ = core.add_WebResourceRequested(&req_handler, &mut token);

            let tab_id_nw = tab_id.clone();
            let proxy_nw = proxy.clone();
            let shield_nw = shield;
            let nw_handler =
                NewWindowRequestedEventHandler::create(Box::new(move |_sender, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let mut uri_raw = PWSTR::null();
                    if args.Uri(&mut uri_raw).is_ok() {
                        let raw_url = take_pwstr(uri_raw);
                        if raw_url.is_empty() {
                            return Ok(());
                        }

                        let allowed = shield_nw
                            .lock()
                            .map(|g| g.is_url_allowed(&raw_url))
                            .unwrap_or(false);
                        if !allowed {
                            let _ = args.SetHandled(true);
                            return Ok(());
                        }

                        let popup_threat = shield_nw
                            .lock()
                            .ok()
                            .and_then(|g| g.check_main_frame_threat(&raw_url));
                        if let Some(t) = popup_threat {
                            let _ = args.SetHandled(true);
                            let _ = proxy_nw.send_event(UserEvent::ShieldBlockedRequest {
                                tab_id: tab_id_nw.clone(),
                                url: raw_url,
                                resource_type: "document".to_string(),
                                category: t.kind,
                                rule_matched: t
                                    .rule
                                    .unwrap_or_else(|| "aether:safe-browsing".to_string()),
                                timestamp: aether_core::models::now_millis(),
                            });
                            let _ = proxy_nw.send_event(UserEvent::ShieldStatsChanged);
                            return Ok(());
                        }

                        let is_oauth_popup = super::is_trusted_oauth_popup_url(&raw_url);

                        let mut user_initiated = windows::core::BOOL(0);
                        let _ = args.IsUserInitiated(&mut user_initiated);
                        if !user_initiated.as_bool() && !is_oauth_popup {
                            let block_popup = shield_nw
                                .lock()
                                .map(|mut g| {
                                    if g.config().enabled && g.config().block_popups {
                                        g.record_popup_blocked();
                                        true
                                    } else {
                                        false
                                    }
                                })
                                .unwrap_or(false);
                            if block_popup {
                                let _ = args.SetHandled(true);
                                let _ = proxy_nw.send_event(UserEvent::ShieldStatsChanged);
                                return Ok(());
                            }
                        }

                        let mut is_popup = false;
                        if let Ok(features) = args.WindowFeatures() {
                            let mut has_size = windows::core::BOOL(0);
                            let mut has_pos = windows::core::BOOL(0);
                            let _ = features.HasSize(&mut has_size);
                            let _ = features.HasPosition(&mut has_pos);
                            is_popup = has_size.as_bool() || has_pos.as_bool();
                        }

                        if is_popup
                            || is_oauth_popup
                            || (raw_url.eq_ignore_ascii_case("about:blank")
                                && user_initiated.as_bool())
                        {
                            let _ = args.SetHandled(false);
                            return Ok(());
                        }

                        let clean_url = shield_nw
                            .lock()
                            .map(|mut g| g.sanitize_url(&raw_url))
                            .unwrap_or(raw_url);
                        let _ = args.SetHandled(true);
                        if clean_url != "about:blank" {
                            let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                            let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
                            let middle = (GetKeyState(VK_MBUTTON.0 as i32) as u16 & 0x8000) != 0;
                            let open_in_background = (ctrl || middle) && !shift;
                            let _ = proxy_nw.send_event(UserEvent::OpenNewTab {
                                url: clean_url,
                                source_tab_id: tab_id_nw.clone(),
                                activate: !open_in_background,
                            });
                        }
                    }
                    Ok(())
                }));
            let mut token = 0i64;
            let _ = core.add_NewWindowRequested(&nw_handler, &mut token);

            let tab_id_hist = tab_id.clone();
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
            let _ = core.add_HistoryChanged(&hist_handler, &mut token);

            if let Ok(core12) = core.cast::<ICoreWebView2_12>() {
                let proxy_status = proxy.clone();
                let status_handler =
                    StatusBarTextChangedEventHandler::create(Box::new(move |sender, _args| {
                        if let Some(sender) = sender {
                            if let Ok(c12) = sender.cast::<ICoreWebView2_12>() {
                                let mut text_raw = PWSTR::null();
                                if c12.StatusBarText(&mut text_raw).is_ok() {
                                    let text = take_pwstr(text_raw);
                                    let _ = proxy_status
                                        .send_event(UserEvent::StatusBarTextChanged(text));
                                }
                            }
                        }
                        Ok(())
                    }));
                let mut token = 0i64;
                let _ = core12.add_StatusBarTextChanged(&status_handler, &mut token);
            }

            context_menu::attach_context_menu_handler(&core, &tab_id, proxy.clone());

            if let Ok(core15) = core.cast::<ICoreWebView2_15>() {
                let tab_id_fav = tab_id.clone();
                let proxy_fav = proxy.clone();
                let fav_handler =
                    FaviconChangedEventHandler::create(Box::new(move |sender, _args| {
                        if let Some(sender) = sender {
                            if let Ok(c15) = sender.cast::<ICoreWebView2_15>() {
                                let mut uri_raw = PWSTR::null();
                                if c15.FaviconUri(&mut uri_raw).is_ok() {
                                    let favicon = take_pwstr(uri_raw);
                                    if !favicon.is_empty() {
                                        let _ = proxy_fav.send_event(UserEvent::TabFaviconChanged {
                                            tab_id: tab_id_fav.clone(),
                                            favicon,
                                        });
                                    }
                                }
                            }
                        }
                        Ok(())
                    }));
                let mut token = 0i64;
                let _ = core15.add_FaviconChanged(&fav_handler, &mut token);
            }

            downloads::attach_download_handler(
                &core,
                owner_hwnd,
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
        permissions::cancel_pending_permissions_for_tab(tab_id);
    }
    pub fn attach_accelerator_keys(_webview: &WebView, _proxy: EventLoopProxy<UserEvent>) {}
    pub fn refresh_tab_shield_script_with_js(
        _webview: &WebView,
        _tab_id: &str,
        _cosmetic_js: &str,
    ) {
    }
    pub fn focus_webview(_webview: &WebView) {}
    pub fn open_devtools(_webview: &WebView) {}
    pub fn go_back(_webview: &WebView) {}
    pub fn go_forward(_webview: &WebView) {}
    pub fn reload(_webview: &WebView, _ignore_cache: bool) {}
    pub fn stop(_webview: &WebView) {}
    pub fn apply_site_boost_css(_webview: &WebView, _css: &str) {}
    #[allow(clippy::too_many_arguments)]
    pub fn attach_tab_hooks(
        _webview: &WebView,
        _tab_id: String,
        _is_private: bool,
        _initial_scroll_y: Option<u32>,
        _shield: Arc<Mutex<ShieldEngine>>,
        _boost_css_map: Arc<Mutex<HashMap<String, String>>>,
        _download_settings: Arc<Mutex<DownloadSettings>>,
        _block_heavy_media: Arc<AtomicBool>,
        _proxy: EventLoopProxy<UserEvent>,
    ) {
    }
}

pub use imp::{
    apply_site_boost_css, attach_accelerator_keys, attach_tab_hooks, cleanup_tab_hooks,
    focus_webview, go_back, go_forward, open_devtools, refresh_tab_shield_script_with_js, reload,
    stop,
};

#[cfg(test)]
mod tests {
    use super::{
        format_ipc_event_json, format_ipc_response_json, inspect_download_safety,
        is_heavy_media_request, is_trusted_oauth_popup_url,
    };
    use serde_json::{json, Value};

    #[cfg(target_os = "windows")]
    #[test]
    fn permission_and_shortcut_mappings_align_with_frontend_contracts() {
        use super::imp::map_accelerator_to_shortcut;
        use super::permissions::permission_kind_to_str;
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY, COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ,
        };

        assert_eq!(
            permission_kind_to_str(COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ),
            ("clipboard-read", true)
        );
        assert_eq!(
            permission_kind_to_str(COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY),
            ("media", false)
        );
        assert_eq!(
            map_accelerator_to_shortcut(0x42, true, false, false),
            Some(("view.sidebar", true))
        );
        assert_eq!(
            map_accelerator_to_shortcut(0x42, true, true, false),
            Some(("view.bookmarksBar", true))
        );
        assert_eq!(
            map_accelerator_to_shortcut(0x59, true, true, false),
            Some(("tab.visual-switcher", true))
        );
    }

    #[test]
    fn heavy_media_detection_matches_video_and_streaming_subresources() {
        assert!(is_heavy_media_request("media", "https://cdn.example/video"));
        assert!(is_heavy_media_request(
            "fetch",
            "https://cdn.example/stream/master.m3u8?token=1"
        ));
        assert!(is_heavy_media_request("xhr", "https://cdn.example/clip.MP4"));
        assert!(!is_heavy_media_request(
            "document",
            "https://cdn.example/clip.mp4"
        ));
        assert!(!is_heavy_media_request(
            "script",
            "https://cdn.example/player.js"
        ));
    }

    #[test]
    fn trusted_oauth_popup_url_classification() {
        assert!(is_trusted_oauth_popup_url(
            "https://accounts.google.com/gsi/select?client_id=123"
        ));
        assert!(is_trusted_oauth_popup_url(
            "https://appleid.apple.com/auth/authorize?response_type=code"
        ));
        assert!(is_trusted_oauth_popup_url(
            "https://api.x.com/oauth/authenticate?oauth_token=abc"
        ));

        assert!(!is_trusted_oauth_popup_url(
            "http://accounts.google.com/gsi/select"
        ));
        assert!(!is_trusted_oauth_popup_url(
            "https://accounts.google.com.evil.test/gsi/select"
        ));
        assert!(!is_trusted_oauth_popup_url("https://example.com/login"));
    }

    #[test]
    fn ipc_json_envelopes_match_protocol_contract() {
        let res_raw = format_ipc_response_json(
            "req-42",
            true,
            &json!({ "tabs": 3, "active": "tab-1" }),
        );
        let res_val: Value = serde_json::from_str(&res_raw).expect("valid response json");
        assert_eq!(res_val["t"], "res");
        assert_eq!(res_val["id"], "req-42");
        assert_eq!(res_val["ok"], true);
        assert_eq!(res_val["p"]["tabs"], 3);
        assert_eq!(res_val["p"]["active"], "tab-1");

        let err_raw = format_ipc_response_json("req-99", false, &json!("Permission denied"));
        let err_val: Value = serde_json::from_str(&err_raw).expect("valid error json");
        assert_eq!(err_val["t"], "res");
        assert_eq!(err_val["id"], "req-99");
        assert_eq!(err_val["ok"], false);
        assert_eq!(err_val["p"], "Permission denied");

        let ev_raw = format_ipc_event_json(
            "event:permission-prompt",
            &json!({ "requestId": "abc", "origin": "https://example.com" }),
        );
        let ev_val: Value = serde_json::from_str(&ev_raw).expect("valid event json");
        assert_eq!(ev_val["t"], "ev");
        assert_eq!(ev_val["ch"], "event:permission-prompt");
        assert_eq!(ev_val["p"]["requestId"], "abc");
        assert_eq!(ev_val["p"]["origin"], "https://example.com");
    }

    #[test]
    fn download_safety_flags_executables_and_double_extensions() {
        let (danger_exe, reason_exe) = inspect_download_safety("installer.exe");
        assert!(danger_exe);
        assert!(reason_exe.unwrap().contains(".exe"));

        let (danger_dbl, reason_dbl) = inspect_download_safety("invoice.pdf.ps1");
        assert!(danger_dbl);
        assert!(reason_dbl.unwrap().contains("double extension"));

        let (safe_pdf, reason_pdf) = inspect_download_safety("report.pdf");
        assert!(!safe_pdf);
        assert!(reason_pdf.is_none());
    }

    #[test]
    fn web_error_status_maps_and_builds_aether_error_urls() {
        use super::{
            build_aether_error_url, decode_pem_der_bytes, map_web_error_status_code,
            parse_cdp_visible_security_state,
        };

        assert_eq!(map_web_error_status_code(14), None);
        assert_eq!(map_web_error_status_code(9), None);
        assert_eq!(
            map_web_error_status_code(13),
            Some(("dns", "ERR_NAME_NOT_RESOLVED"))
        );
        assert_eq!(
            map_web_error_status_code(11),
            Some(("offline", "ERR_INTERNET_DISCONNECTED"))
        );
        assert_eq!(
            map_web_error_status_code(2),
            Some(("cert", "ERR_CERT_DATE_INVALID"))
        );
        assert_eq!(
            map_web_error_status_code(17),
            Some(("blocked", "ERR_AUTH_REQUIRED"))
        );

        let err_url = build_aether_error_url(
            "https://broken.example/path?a=1&b=2",
            "dns",
            "ERR_NAME_NOT_RESOLVED",
        );
        assert!(err_url.starts_with("aether://error?url=https%3A%2F%2Fbroken.example"));
        assert!(err_url.contains("&kind=dns&code=ERR_NAME_NOT_RESOLVED"));

        let pem = "-----BEGIN CERTIFICATE-----\nAQIDBA==\n-----END CERTIFICATE-----";
        assert_eq!(decode_pem_der_bytes(pem), Some(vec![1, 2, 3, 4]));

        let cdp_json = r#"{
            "visibleSecurityState": {
                "securityState": "secure",
                "certificateSecurityState": {
                    "protocol": "TLS 1.3",
                    "subjectName": "example.com",
                    "issuer": "DigiCert Global G2",
                    "validFrom": 1700000000,
                    "validTo": 1730000000,
                    "certificate": ["AQIDBA=="]
                }
            }
        }"#;
        let cert = parse_cdp_visible_security_state(cdp_json).unwrap();
        assert_eq!(cert.subject_name, "example.com");
        assert_eq!(cert.issuer_name, "DigiCert Global G2");
        assert_eq!(cert.valid_start, 1_700_000_000);
        assert_eq!(cert.valid_expiry, 1_730_000_000);
        assert_eq!(cert.protocol.as_deref(), Some("TLS 1.3"));
        assert!(cert.is_verified);
        assert!(cert.cert_error.is_none());
        assert!(!cert.fingerprint.is_empty());
    }
}
