//! Native Windows WebView2 COM hooks facade for Aether Browser v2.

pub mod accelerators;
pub mod cdp;
pub mod context_menu;
pub mod cutouts;
pub mod downloads;
pub mod ipc_bridge;
pub mod navigation_gate;
pub mod permissions;
pub mod process_info;
pub mod resource_filter;
pub mod security_cert;
pub mod tab_hooks;
pub mod theme_eco;

#[allow(unused_imports)]
pub use accelerators::{
    attach_accelerator_keys, register_tab_window_id, set_shortcut_recording, ShortcutMap,
};
#[allow(unused_imports)]
pub use cdp::{
    apply_network_throttle_cdp, apply_translated_nodes, build_clear_origin_storage_cdp_params,
    capture_fullpage_screenshot_cdp, capture_region_screenshot_cdp, capture_screenshot_async,
    capture_screenshot_with_done, clear_origin_storage_cdp, clear_origin_storage_cdp_with_done,
    extract_reader_content_async, extract_translatable_nodes_async, find_in_page,
    parse_png_dimensions, print_to_pdf_async, print_to_pdf_with_done, restore_translated_nodes,
    stop_find,
};
#[allow(unused_imports)]
pub use cutouts::{
    apply_webview_cutouts, invalidate_webview_region_cache, notify_parent_position_changed,
    reparent_tab_webview, send_webview_to_bottom, set_tab_webview_bounds_and_cutouts_sync,
    sync_webview_to_client_rect, OverlayCutoutRect,
};
#[allow(unused_imports)]
pub use downloads::{
    cancel_all_downloads, cancel_download, complete_save_as_download, compute_file_sha256,
    inspect_download_safety, pause_download, pick_folder_dialog, pick_folder_dialog_with_owner,
    resume_download, DownloadSettings,
};
#[allow(unused_imports)]
pub use ipc_bridge::{
    fill_credentials_in_tab, fill_credentials_in_tab_if_empty, format_ipc_event_json,
    format_ipc_response_json, paste_text_in_tab, post_chrome_event, post_chrome_json,
    read_text_from_clipboard, show_selection_translation, update_selection_toolbar_locale,
    write_text_to_clipboard,
};
#[allow(unused_imports)]
pub use navigation_gate::{
    build_aether_error_url, cancel_pending_oauth_popups_for_tab, clear_allowed_local_file_for_tab,
    complete_oauth_popup, register_tab_workspace_id, reset_allowed_local_file_for_tab,
    set_allowed_local_file_for_tab, unregister_tab_workspace_id,
};
#[allow(unused_imports)]
pub use permissions::{
    attach_permission_handler, cancel_pending_permissions_for_tab, resolve_pending_permission,
    PermissionsStore, ResolvedPermissionInfo,
};
#[allow(unused_imports)]
pub use process_info::{
    evict_extended_cache_for_env, get_webview_env_key, get_webview_process_extended_infos,
    get_webview_process_pids, prune_extended_cache, ProcessExtendedInfo,
};
#[allow(unused_imports)]
pub use resource_filter::refresh_tab_shield_script_with_js;
#[allow(unused_imports)]
pub use security_cert::{allow_temp_cert_bypass, clear_server_certificate_error_actions};
#[allow(unused_imports)]
pub use tab_hooks::{attach_chrome_webview_hooks, attach_tab_hooks, cleanup_tab_hooks};
#[allow(unused_imports)]
pub use theme_eco::{
    apply_background_eco_throttle, apply_background_eco_throttle_for_tab, apply_user_agent_preset,
    build_background_eco_throttle_script, build_chromium_hardening_args, cleanup_tab_eco_script,
    clear_webview2_browsing_data, clear_webview2_browsing_data_granular,
    clear_webview2_browsing_data_granular_with_done, control_tab_media_async,
    map_theme_to_color_scheme_name, resume_webview, set_memory_usage_target_low,
    set_preferred_color_scheme, set_webview_muted, set_zoom_factor, suspend_webview,
    update_tracking_prevention,
};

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

pub fn apply_site_boost_css(webview: &wry::WebView, css: &str) {
    let script = build_site_boost_script(css);
    let _ = webview.evaluate_script(&script);
}

#[cfg(target_os = "windows")]
mod nav_controls {
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC;
    use windows::core::{w, HSTRING};
    use wry::{WebView, WebViewExtWindows};

    pub fn is_webview_focused(webview: &WebView) -> bool {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
        use windows::Win32::UI::WindowsAndMessaging::IsChild;
        unsafe {
            let focused = GetFocus();
            if focused.is_invalid() {
                return false;
            }
            let mut hwnd = HWND::default();
            if webview.controller().ParentWindow(&mut hwnd).is_ok() && !hwnd.is_invalid() {
                hwnd == focused || IsChild(hwnd, focused).as_bool()
            } else {
                false
            }
        }
    }

    pub fn focus_webview(webview: &WebView) {
        if is_webview_focused(webview) {
            return;
        }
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

    pub fn go_back(webview: &WebView) -> bool {
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                let mut can = windows::core::BOOL(0);
                return core.CanGoBack(&mut can).is_ok() && can.as_bool() && core.GoBack().is_ok();
            }
        }
        false
    }

    pub fn go_forward(webview: &WebView) -> bool {
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                let mut can = windows::core::BOOL(0);
                return core.CanGoForward(&mut can).is_ok()
                    && can.as_bool()
                    && core.GoForward().is_ok();
            }
        }
        false
    }

    pub fn close_webview(webview: &WebView) {
        unsafe {
            let _ = webview.controller().Close();
        }
    }

    pub fn reload(webview: &WebView, ignore_cache: bool) {
        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                if ignore_cache {
                    let params = HSTRING::from(r#"{"ignoreCache":true}"#);
                    let _ = core.CallDevToolsProtocolMethod(w!("Page.reload"), &params, None);
                } else {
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
}

#[cfg(not(target_os = "windows"))]
mod nav_controls {
    use wry::WebView;

    pub fn is_webview_focused(_webview: &WebView) -> bool {
        false
    }
    pub fn focus_webview(_webview: &WebView) {}
    pub fn open_devtools(_webview: &WebView) {}
    pub fn go_back(_webview: &WebView) -> bool {
        false
    }
    pub fn go_forward(_webview: &WebView) -> bool {
        false
    }
    pub fn close_webview(_webview: &WebView) {}
    pub fn reload(_webview: &WebView, _ignore_cache: bool) {}
    pub fn stop(_webview: &WebView) {}
}

pub use nav_controls::{
    close_webview, focus_webview, go_back, go_forward, is_webview_focused, open_devtools, reload,
    stop,
};

#[cfg(test)]
mod tests {
    use super::navigation_gate::is_trusted_oauth_popup_url;
    use super::resource_filter::is_heavy_media_request;
    use super::security_cert::{
        decode_pem_der_bytes, map_web_error_status_code, parse_cdp_visible_security_state,
        should_suppress_error_page_for_http_response,
    };
    use super::tab_hooks::map_process_failed_kind_raw;
    use super::{format_ipc_event_json, format_ipc_response_json, inspect_download_safety};
    use serde_json::{json, Value};

    #[cfg(target_os = "windows")]
    #[test]
    fn permission_and_shortcut_mappings_align_with_frontend_contracts() {
        use super::accelerators::ShortcutMap;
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
        let map = ShortcutMap::default();
        assert_eq!(
            map.lookup(0x42, true, false, false, false),
            Some(("view.sidebar".to_string(), true))
        );
        assert_eq!(
            map.lookup(0x42, true, true, false, false),
            Some(("view.bookmarksBar".to_string(), true))
        );
        assert_eq!(
            map.lookup(0x59, true, true, false, false),
            Some(("tab.visual-switcher".to_string(), true))
        );
    }

    #[test]
    fn heavy_media_detection_matches_video_and_streaming_subresources() {
        assert!(is_heavy_media_request("media", "https://cdn.example/video"));
        assert!(is_heavy_media_request(
            "fetch",
            "https://cdn.example/stream/master.m3u8?token=1"
        ));
        assert!(is_heavy_media_request(
            "xhr",
            "https://cdn.example/clip.MP4"
        ));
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
        let res_raw =
            format_ipc_response_json("req-42", true, &json!({ "tabs": 3, "active": "tab-1" }));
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
        use super::navigation_gate::build_aether_error_url;

        assert_eq!(map_web_error_status_code(14), None);
        assert_eq!(map_web_error_status_code(9), None);
        assert!(should_suppress_error_page_for_http_response(0, 403));
        assert!(should_suppress_error_page_for_http_response(0, 404));
        assert!(should_suppress_error_page_for_http_response(0, 500));
        assert!(!should_suppress_error_page_for_http_response(0, 0));
        assert!(!should_suppress_error_page_for_http_response(12, 0));
        assert!(!should_suppress_error_page_for_http_response(13, 0));
        assert!(!should_suppress_error_page_for_http_response(17, 401));
        assert!(!should_suppress_error_page_for_http_response(18, 407));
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
            Some(("generic", "ERR_AUTH_REQUIRED"))
        );
        assert_eq!(
            map_web_error_status_code(18),
            Some(("generic", "ERR_PROXY_AUTH_REQUIRED"))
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

    #[test]
    fn process_failed_kind_maps_fatal_main_frame_and_ignores_subframes() {
        assert_eq!(
            map_process_failed_kind_raw(0),
            Some("ERR_BROWSER_PROCESS_EXITED")
        );
        assert_eq!(map_process_failed_kind_raw(1), Some("STATUS_BREAKPOINT"));
        assert_eq!(map_process_failed_kind_raw(2), Some("ERR_TAB_UNRESPONSIVE"));
        assert_eq!(map_process_failed_kind_raw(3), None);
        assert_eq!(map_process_failed_kind_raw(4), None);
        assert_eq!(map_process_failed_kind_raw(-1), None);
    }
}
