//! Shared WebView2 environment & profile manager (`SharedTabEnvManager`) and `AetherWebView`.
//!
//! Collapses per-workspace `ICoreWebView2Environment` spawns into:
//! - ONE shared **Direct Environment** (`--enable-quic`, zero `--proxy-server`)
//! - ONE lazy **Tunneled Environment** (created ONLY when tunnel mode != `Off` or Private Tor
//!   is active, pointing `--proxy-server=http://127.0.0.1:<port>` with `--disable-quic`)
//!
//! Workspaces are isolated inside the shared environment via
//! `ICoreWebView2ControllerOptions::SetProfileName("ws-<id>")`, and Private tabs via
//! `SetIsInPrivateModeEnabled(true)`.

#![allow(dead_code)]

use aether_core::models::ShieldConfig;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

/// Custom scheme registration descriptor for `ICoreWebView2EnvironmentOptions4`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomSchemeConfig {
    pub scheme_name: String,
    pub treat_as_secure: bool,
    pub has_authority_component: bool,
    pub allowed_origins: Vec<String>,
}

/// Configuration for [`SharedTabEnvManager`].
#[derive(Debug, Clone)]
pub struct TabEnvConfig {
    pub data_root: PathBuf,
    pub shield_config: ShieldConfig,
    pub hardware_acceleration: bool,
    pub external_args: Option<String>,
    pub enable_browser_extensions: bool,
    pub fluent_overlay_scrollbars: bool,
    pub custom_schemes: Vec<CustomSchemeConfig>,
}

impl Default for TabEnvConfig {
    fn default() -> Self {
        Self {
            data_root: PathBuf::from("."),
            shield_config: ShieldConfig::default(),
            hardware_acceleration: true,
            external_args: None,
            enable_browser_extensions: true,
            fluent_overlay_scrollbars: false,
            custom_schemes: Vec::new(),
        }
    }
}

pub type CustomProtocolHandler = Arc<
    dyn Fn(
            &str,
            wry::http::Request<Vec<u8>>,
        ) -> wry::http::Response<std::borrow::Cow<'static, [u8]>>
        + Send
        + Sync,
>;
pub type IpcMessageHandler = Arc<dyn Fn(&str, &str) + Send + Sync>;
pub type IpcOriginVerifier = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// Per-tab WebView2 creation specification.
pub struct TabWebViewSpec {
    pub tab_id: String,
    pub workspace_id: String,
    pub is_private: bool,
    pub use_tunneled_env: bool,
    pub proxy_port: u16,
    pub bounds: (i32, i32, i32, i32),
    pub visible: bool,
    pub transparent_background: bool,
    pub devtools_enabled: bool,
    pub zoom_hotkeys_enabled: bool,
    pub default_context_menus: bool,
    pub browser_accelerator_keys: bool,
    pub swipe_navigation: bool,
    pub user_agent: Option<String>,
    pub init_scripts: Vec<String>,
    pub custom_protocols: Vec<(String, CustomProtocolHandler)>,
    pub use_https_custom_scheme: bool,
    pub expose_window_ipc: bool,
    pub ipc_handler: Option<IpcMessageHandler>,
    pub ipc_origin_verifier: Option<IpcOriginVerifier>,
    pub initial_url: Option<String>,
}

impl TabWebViewSpec {
    pub fn new(tab_id: impl Into<String>, workspace_id: impl Into<String>) -> Self {
        Self {
            tab_id: tab_id.into(),
            workspace_id: workspace_id.into(),
            is_private: false,
            use_tunneled_env: false,
            proxy_port: 0,
            bounds: (0, 0, 1, 1),
            visible: false,
            transparent_background: false,
            devtools_enabled: true,
            zoom_hotkeys_enabled: true,
            default_context_menus: true,
            browser_accelerator_keys: true,
            swipe_navigation: false,
            user_agent: None,
            init_scripts: Vec::new(),
            custom_protocols: Vec::new(),
            use_https_custom_scheme: false,
            expose_window_ipc: false,
            ipc_handler: None,
            ipc_origin_verifier: None,
            initial_url: None,
        }
    }
}

/// Sanitizes a workspace ID into a valid WebView2 profile name (`ws-<id>`),
/// using only ASCII alphanumerics, `-`, and `_` and capped at 64 characters.
///
/// Whenever non-allowed characters or truncation occur, a deterministic 8-hex-digit
/// FNV-1a suffix is appended so distinct raw IDs never collide.
pub fn sanitize_profile_name(workspace_id: &str) -> String {
    const MAX_LEN: usize = 64;
    let trimmed = workspace_id.trim();
    if trimmed.is_empty() {
        return "ws-default".to_string();
    }

    let raw_body = trimmed
        .strip_prefix("ws-")
        .or_else(|| trimmed.strip_prefix("WS-"))
        .unwrap_or(trimmed);

    let mut clean = String::with_capacity(raw_body.len());
    let mut lossy = false;
    for ch in raw_body.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            clean.push(ch);
        } else {
            lossy = true;
            if !clean.ends_with('-') {
                clean.push('-');
            }
        }
    }
    let clean = clean.trim_matches('-').to_string();
    if clean.is_empty() {
        lossy = true;
    }

    let mut out = if clean.is_empty() {
        "ws-workspace".to_string()
    } else {
        format!("ws-{clean}")
    };

    if out.len() > MAX_LEN || lossy {
        let hash = fnv1a_32(trimmed.as_bytes());
        let suffix = format!("-{hash:08x}");
        let max_prefix = MAX_LEN - suffix.len();
        if out.len() > max_prefix {
            out.truncate(max_prefix);
            while out.ends_with('-') {
                out.pop();
            }
            if out.len() < 3 {
                out = "ws".to_string();
            }
        }
        out.push_str(&suffix);
    }

    out
}

/// Computes the WebView2 profile name for a tab (`ws-private` for private tabs,
/// or [`sanitize_profile_name`] for regular workspace tabs).
pub fn profile_name_for_tab(workspace_id: &str, is_private: bool) -> String {
    if is_private {
        "ws-private".to_string()
    } else {
        sanitize_profile_name(workspace_id)
    }
}

fn fnv1a_32(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in bytes {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Builds Chromium launch args for the shared Direct Environment:
/// zero `--proxy-server`, `--enable-quic` for native HTTP/3 QUIC, and mandatory security flags.
pub fn build_direct_env_args(
    shield_config: &ShieldConfig,
    hardware_accel: bool,
    external_args: Option<&str>,
) -> String {
    let base = super::theme_eco::build_chromium_hardening_args(shield_config, hardware_accel, 0);
    let with_quic = if base.split_whitespace().any(|t| t == "--enable-quic") {
        base
    } else if base.is_empty() {
        "--enable-quic".to_string()
    } else {
        format!("{base} --enable-quic")
    };
    super::theme_eco::merge_mandatory_webview2_args(&with_quic, external_args)
}

/// Builds Chromium launch args for the lazy Tunneled Environment:
/// routes all traffic through `http://127.0.0.1:<proxy_port>` with `--disable-quic`.
/// Rejects `proxy_port == 0` so callers can never fall back to clearnet.
pub fn build_tunneled_env_args(
    shield_config: &ShieldConfig,
    hardware_accel: bool,
    proxy_port: u16,
    external_args: Option<&str>,
) -> Result<String, String> {
    if proxy_port == 0 {
        return Err("Tunneled environment requires a non-zero local proxy port".to_string());
    }
    let base =
        super::theme_eco::build_chromium_hardening_args(shield_config, hardware_accel, proxy_port);
    Ok(super::theme_eco::merge_mandatory_webview2_args(
        &base,
        external_args,
    ))
}

#[allow(dead_code)]
fn is_custom_protocol_request_uri(uri: &str, scheme: &str, protocol: &str) -> bool {
    let prefix = format!("{scheme}://{protocol}.");
    if uri.len() <= prefix.len() {
        return false;
    }
    if !uri[..prefix.len()].eq_ignore_ascii_case(&prefix) {
        return false;
    }
    // Enforce exact host boundary (`<protocol>.localhost/...` or `<protocol>.<host>`),
    // preventing spoofing via `<protocol>.evil.com` if host is restricted to `localhost`.
    let rest = &uri[prefix.len()..];
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_no_port = host.split(':').next().unwrap_or("");
    host_no_port.eq_ignore_ascii_case("localhost")
}

#[allow(dead_code)]
fn rewrite_custom_protocol_url(
    raw_url: &str,
    scheme: &str,
    registered_protocols: &HashSet<String>,
) -> String {
    let Some(pos) = raw_url.find("://") else {
        return raw_url.to_string();
    };
    let proto = &raw_url[..pos];
    if registered_protocols
        .iter()
        .any(|p| p.eq_ignore_ascii_case(proto))
    {
        let rest = &raw_url[pos + 3..];
        format!("{scheme}://{proto}.{rest}")
    } else {
        raw_url.to_string()
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::cell::Cell;
    use std::fmt::Write as _;
    use std::sync::{mpsc, Once};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2Controller,
        ICoreWebView2Controller2, ICoreWebView2Controller4, ICoreWebView2CustomSchemeRegistration,
        ICoreWebView2Environment, ICoreWebView2Environment10, ICoreWebView2EnvironmentOptions,
        ICoreWebView2Settings2, ICoreWebView2Settings3, ICoreWebView2Settings5,
        ICoreWebView2Settings6, ICoreWebView2Settings9, ICoreWebView2WebResourceRequest,
        ICoreWebView2WebResourceResponse, ICoreWebView2_22, COREWEBVIEW2_COLOR,
        COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC, COREWEBVIEW2_SCROLLBAR_STYLE_DEFAULT,
        COREWEBVIEW2_SCROLLBAR_STYLE_FLUENT_OVERLAY, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
    };
    use webview2_com::{
        take_pwstr, CoreWebView2CustomSchemeRegistration, CoreWebView2EnvironmentOptions,
        CreateCoreWebView2ControllerCompletedHandler,
        CreateCoreWebView2EnvironmentCompletedHandler, ExecuteScriptCompletedHandler,
        WebMessageReceivedEventHandler, WebResourceRequestedEventHandler,
    };
    use windows::core::{w, Interface, BOOL, HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        E_POINTER, E_UNEXPECTED, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM,
    };
    use windows::Win32::Globalization::{
        GetUserDefaultUILanguage, LCIDToLocaleName, LOCALE_ALLOW_NEUTRAL_NAMES, MAX_LOCALE_NAME,
    };
    use windows::Win32::Graphics::Gdi::HBRUSH;
    use windows::Win32::System::Com::StructuredStorage::GetHGlobalFromStream;
    use windows::Win32::System::Com::{
        CoInitializeEx, IStream, COINIT_APARTMENTTHREADED, STATFLAG_NONAME, STATSTG,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows::Win32::UI::Shell::SHCreateMemStream;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindow, RegisterClassExW, SetParent,
        SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, GW_CHILD, HCURSOR, HICON, HWND_TOP,
        SWP_ASYNCWINDOWPOS, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
        SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOW, WINDOW_EX_STYLE, WNDCLASSEXW, WS_CHILD,
        WS_CLIPCHILDREN, WS_VISIBLE,
    };

    static REGISTER_CONTAINER_CLASS: Once = Once::new();
    const CONTAINER_CLASS_NAME: PCWSTR = w!("AETHER_TAB_WEBVIEW");

    unsafe extern "system" fn container_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        const WM_SETFOCUS: u32 = 0x0007;
        if msg == WM_SETFOCUS {
            if let Ok(child) = GetWindow(hwnd, GW_CHILD) {
                if !child.is_invalid() {
                    let _ = SetFocus(Some(child));
                }
            }
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    fn ensure_container_class_registered() {
        REGISTER_CONTAINER_CLASS.call_once(|| unsafe {
            let h_instance = HINSTANCE(GetModuleHandleW(PCWSTR::null()).unwrap_or_default().0);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(container_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: h_instance,
                hIcon: HICON::default(),
                hCursor: HCURSOR::default(),
                hbrBackground: HBRUSH::default(),
                lpszMenuName: PCWSTR::null(),
                lpszClassName: CONTAINER_CLASS_NAME,
                hIconSm: HICON::default(),
            };
            let _ = RegisterClassExW(&wc);
        });
    }

    fn create_tab_container_hwnd(
        parent: HWND,
        bounds: (i32, i32, i32, i32),
        visible: bool,
    ) -> Result<HWND, String> {
        if parent.is_invalid() {
            return Err("Parent HWND is invalid".to_string());
        }
        ensure_container_class_registered();
        let (x, y, w, h) = bounds;
        let width = w.max(1);
        let height = h.max(1);
        let mut style = WS_CHILD | WS_CLIPCHILDREN;
        if visible {
            style |= WS_VISIBLE;
        }
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let h_instance: Option<HINSTANCE> = GetModuleHandleW(PCWSTR::null())
                .map(|m| HINSTANCE(m.0))
                .ok();
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CONTAINER_CLASS_NAME,
                PCWSTR::null(),
                style,
                x,
                y,
                width,
                height,
                Some(parent),
                None,
                h_instance,
                None,
            )
            .map_err(|e| format!("CreateWindowExW failed for tab container: {e}"))?;
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOOWNERZORDER | SWP_NOSIZE,
            );
            Ok(hwnd)
        }
    }

    /// Native Win32 WebView2 wrapper owned directly by Aether's shared environment manager.
    ///
    /// Exposes COM/HWND accessors and lifecycle methods compatible with `wry::WebView` and
    /// implements [`super::super::AsWebViewRef`].
    pub struct AetherWebView {
        pub(super) id: String,
        parent: Cell<HWND>,
        hwnd: HWND,
        controller: ICoreWebView2Controller,
        webview: ICoreWebView2,
        env: ICoreWebView2Environment,
        profile_name: String,
        is_private: bool,
        is_tunneled: bool,
        closed: Cell<bool>,
    }

    impl Drop for AetherWebView {
        fn drop(&mut self) {
            self.close();
            if !self.hwnd.is_invalid() {
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                }
            }
        }
    }

    impl AetherWebView {
        pub fn id(&self) -> &str {
            &self.id
        }

        pub fn controller(&self) -> ICoreWebView2Controller {
            self.controller.clone()
        }

        pub fn core_webview2(&self) -> &ICoreWebView2 {
            &self.webview
        }

        pub fn hwnd(&self) -> HWND {
            self.hwnd
        }

        pub fn parent_hwnd(&self) -> HWND {
            self.parent.get()
        }

        pub fn profile_name(&self) -> &str {
            &self.profile_name
        }

        pub fn is_private(&self) -> bool {
            self.is_private
        }

        pub fn is_tunneled(&self) -> bool {
            self.is_tunneled
        }

        pub fn is_closed(&self) -> bool {
            self.closed.get()
        }

        pub fn environment(&self) -> &ICoreWebView2Environment {
            &self.env
        }

        pub fn load_url(&self, url: &str) -> Result<(), String> {
            let h = HSTRING::from(url);
            unsafe {
                self.webview
                    .Navigate(&h)
                    .map_err(|e| format!("Navigate failed: {e}"))
            }
        }

        pub fn load_html(&self, html: &str) -> Result<(), String> {
            let h = HSTRING::from(html);
            unsafe {
                self.webview
                    .NavigateToString(&h)
                    .map_err(|e| format!("NavigateToString failed: {e}"))
            }
        }

        pub fn url(&self) -> Result<String, String> {
            let mut raw = PWSTR::null();
            unsafe {
                self.webview
                    .Source(&mut raw)
                    .map_err(|e| format!("Source failed: {e}"))?;
            }
            Ok(take_pwstr(raw))
        }

        pub fn evaluate_script(&self, js: &str) -> Result<(), String> {
            self.evaluate_script_with_callback(js, |_| {})
        }

        pub fn evaluate_script_with_callback(
            &self,
            js: &str,
            callback: impl FnOnce(String) + Send + 'static,
        ) -> Result<(), String> {
            let js_h = HSTRING::from(js);
            let handler = ExecuteScriptCompletedHandler::create(Box::new(move |_, res| {
                callback(res);
                Ok(())
            }));
            unsafe {
                self.webview
                    .ExecuteScript(&js_h, &handler)
                    .map_err(|e| format!("ExecuteScript failed: {e}"))
            }
        }

        pub fn zoom(&self, scale_factor: f64) -> Result<(), String> {
            unsafe {
                self.controller
                    .SetZoomFactor(scale_factor)
                    .map_err(|e| format!("SetZoomFactor failed: {e}"))
            }
        }

        pub fn reload(&self) -> Result<(), String> {
            unsafe {
                self.webview
                    .Reload()
                    .map_err(|e| format!("Reload failed: {e}"))
            }
        }

        pub fn set_visible(&self, visible: bool) -> Result<(), String> {
            unsafe {
                let _ = ShowWindow(self.hwnd, if visible { SW_SHOW } else { SW_HIDE });
                self.controller
                    .SetIsVisible(visible)
                    .map_err(|e| format!("SetIsVisible failed: {e}"))
            }
        }

        pub fn set_bounds(&self, x: i32, y: i32, width: i32, height: i32) -> Result<(), String> {
            let w = width.max(1);
            let h = height.max(1);
            unsafe {
                self.controller
                    .SetBounds(RECT {
                        left: 0,
                        top: 0,
                        right: w,
                        bottom: h,
                    })
                    .map_err(|e| format!("SetBounds failed: {e}"))?;
                SetWindowPos(
                    self.hwnd,
                    None,
                    x,
                    y,
                    w,
                    h,
                    SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOZORDER,
                )
                .map_err(|e| format!("SetWindowPos failed: {e}"))
            }
        }

        pub fn focus(&self) -> Result<(), String> {
            unsafe {
                self.controller
                    .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)
                    .map_err(|e| format!("MoveFocus failed: {e}"))
            }
        }

        pub fn reparent(&self, new_parent: HWND) -> Result<(), String> {
            if new_parent.is_invalid() {
                return Err("Target parent HWND is invalid".to_string());
            }
            unsafe {
                SetParent(self.hwnd, Some(new_parent))
                    .map_err(|e| format!("SetParent failed: {e}"))?;
                let _ = self.controller.SetParentWindow(self.hwnd);
                self.parent.set(new_parent);
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOP),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
                let _ = self.controller.NotifyParentWindowPositionChanged();
            }
            Ok(())
        }

        pub(in crate::webview2_hooks) fn note_reparented(&self, new_parent: HWND) {
            self.parent.set(new_parent);
        }

        pub fn set_transparent_background(&self, transparent: bool) -> Result<(), String> {
            set_controller_transparent_background(&self.controller, transparent)
        }

        pub fn close(&self) {
            if !self.closed.replace(true) {
                unsafe {
                    let _ = self.controller.Close();
                }
            }
        }
    }

    /// Sets `ICoreWebView2Controller2::SetDefaultBackgroundColor` to `{ A: 0, R: 0, G: 0, B: 0 }`
    /// when `transparent` is `true` for Windows 11 Mica compositing, or opaque white when `false`.
    pub(crate) fn set_controller_transparent_background(
        controller: &ICoreWebView2Controller,
        transparent: bool,
    ) -> Result<(), String> {
        let controller2: ICoreWebView2Controller2 = controller
            .cast()
            .map_err(|e| format!("ICoreWebView2Controller2 unavailable: {e}"))?;
        let color = if transparent {
            COREWEBVIEW2_COLOR {
                A: 0,
                R: 0,
                G: 0,
                B: 0,
            }
        } else {
            COREWEBVIEW2_COLOR {
                A: 255,
                R: 255,
                G: 255,
                B: 255,
            }
        };
        unsafe {
            controller2
                .SetDefaultBackgroundColor(color)
                .map_err(|e| format!("SetDefaultBackgroundColor failed: {e}"))
        }
    }

    /// Sets a WebView2 controller's default background to transparent (`A:0, R:0, G:0, B:0`)
    /// for Windows 11 Mica compositing, or restores opaque white when `transparent == false`.
    pub fn set_webview_transparent_background<W: super::super::AsWebViewRef + ?Sized>(
        webview: &W,
        transparent: bool,
    ) -> Result<(), String> {
        let Some(ctrl) = webview.wv_controller() else {
            return Err("WebView2 controller unavailable".to_string());
        };
        set_controller_transparent_background(&ctrl, transparent)
    }

    fn create_environment(
        user_data_dir: &std::path::Path,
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
                        let _ = reg.SetAllowedOrigins(
                            origin_pcwstrs.len() as u32,
                            origin_pcwstrs.as_ptr(),
                        );
                    }
                    regs.push(Some(reg));
                }
                options.set_scheme_registrations(regs);
            }

            let data_dir_h = HSTRING::from(user_data_dir);
            let env_opts: ICoreWebView2EnvironmentOptions = options.into();
            let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
                move |error_code, environment| {
                    error_code?;
                    tx.send(environment.ok_or_else(|| windows::core::Error::from(E_POINTER)))
                        .map_err(|_| windows::core::Error::from(E_UNEXPECTED))
                },
            ));

            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &data_dir_h,
                &env_opts,
                &handler,
            )
            .map_err(|e| format!("CreateCoreWebView2EnvironmentWithOptions failed: {e}"))?;
        }

        webview2_com::wait_with_pump(rx)
            .map_err(|e| format!("WebView2 environment wait failed: {e}"))?
            .map_err(|e| format!("WebView2 environment creation failed: {e}"))
    }

    fn create_controller_for_profile(
        hwnd: HWND,
        env: &ICoreWebView2Environment,
        profile_name: &str,
        is_private: bool,
    ) -> Result<ICoreWebView2Controller, String> {
        let (tx, rx) = mpsc::channel();
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |error_code, controller| {
                error_code?;
                tx.send(controller.ok_or_else(|| windows::core::Error::from(E_POINTER)))
                    .map_err(|_| windows::core::Error::from(E_UNEXPECTED))
            },
        ));

        unsafe {
            if let Ok(env10) = env.cast::<ICoreWebView2Environment10>() {
                let opts = env10
                    .CreateCoreWebView2ControllerOptions()
                    .map_err(|e| format!("CreateCoreWebView2ControllerOptions failed: {e}"))?;
                opts.SetProfileName(&HSTRING::from(profile_name))
                    .map_err(|e| format!("SetProfileName({profile_name}) failed: {e}"))?;
                opts.SetIsInPrivateModeEnabled(is_private)
                    .map_err(|e| format!("SetIsInPrivateModeEnabled({is_private}) failed: {e}"))?;
                env10
                    .CreateCoreWebView2ControllerWithOptions(hwnd, &opts, &handler)
                    .map_err(|e| format!("CreateCoreWebView2ControllerWithOptions failed: {e}"))?;
            } else {
                // Fallback for older runtimes lacking ICoreWebView2Environment10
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
            .and_then(|c4| unsafe { c4.SetAllowExternalDrop(false) });

        Ok(())
    }

    fn attach_spec_ipc_and_scripts(
        webview: &ICoreWebView2,
        spec: &TabWebViewSpec,
    ) -> Result<(), String> {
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
                let msg_handler =
                    WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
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

    unsafe fn prepare_custom_request(
        scheme: &str,
        protocol: &str,
        wv_req: &ICoreWebView2WebResourceRequest,
        uri: &str,
    ) -> Result<wry::http::Request<Vec<u8>>, String> {
        let mut method_raw = PWSTR::null();
        wv_req
            .Method(&mut method_raw)
            .map_err(|e| format!("Method failed: {e}"))?;
        let method = take_pwstr(method_raw);

        let mut builder = wry::http::Request::builder().method(method.as_str());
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
            let cap = if stream.Stat(&mut stat, STATFLAG_NONAME).is_ok() {
                (stat.cbSize as usize).min(16 * 1024 * 1024)
            } else {
                16 * 1024 * 1024
            };
            if let Ok(hg) = GetHGlobalFromStream(&stream) {
                let len = GlobalSize(hg).min(cap);
                let ptr = GlobalLock(hg) as *const u8;
                if !ptr.is_null() && len > 0 {
                    body.extend_from_slice(std::slice::from_raw_parts(ptr, len));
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

    unsafe fn build_web_resource_response(
        env: &ICoreWebView2Environment,
        resp: &wry::http::Response<std::borrow::Cow<'static, [u8]>>,
    ) -> windows::core::Result<ICoreWebView2WebResourceResponse> {
        let status = resp.status();
        let status_code = status.as_u16() as i32;
        let reason = HSTRING::from(status.canonical_reason().unwrap_or("OK"));
        let mut headers_str = String::new();
        for (k, v) in resp.headers().iter() {
            if let Ok(val) = v.to_str() {
                let _ = writeln!(headers_str, "{}: {}", k.as_str(), val);
            }
        }
        let headers_h = HSTRING::from(headers_str);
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
                        .AddWebResourceRequestedFilter(
                            &filter,
                            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                        )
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
                            let err_h = HSTRING::from(err);
                            if let Ok(wv_resp) = env_clone.CreateWebResourceResponse(
                                None,
                                400,
                                w!("Bad Request"),
                                &err_h,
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

    struct SpareTabEntry {
        webview: AetherWebView,
        profile_name: String,
        is_private: bool,
        use_tunneled_env: bool,
        proxy_port: u16,
    }

    /// Manages ONE shared Direct `ICoreWebView2Environment`, ONE lazy Tunneled
    /// `ICoreWebView2Environment`, per-workspace profile isolation, and a single
    /// pre-warmed spare tab `AetherWebView`.
    pub struct SharedTabEnvManager {
        config: TabEnvConfig,
        direct_env: Option<ICoreWebView2Environment>,
        tunneled_env: Option<(u16, ICoreWebView2Environment)>,
        spare: Option<SpareTabEntry>,
    }

    impl SharedTabEnvManager {
        pub fn new(config: TabEnvConfig) -> Self {
            Self {
                config,
                direct_env: None,
                tunneled_env: None,
                spare: None,
            }
        }

        pub fn config(&self) -> &TabEnvConfig {
            &self.config
        }

        pub fn update_config(&mut self, config: TabEnvConfig) {
            self.config = config;
        }

        pub fn has_direct_env(&self) -> bool {
            self.direct_env.is_some()
        }

        pub fn has_tunneled_env(&self) -> bool {
            self.tunneled_env.is_some()
        }

        pub fn has_spare(&self) -> bool {
            self.spare.is_some()
        }

        pub fn invalidate_spare(&mut self) {
            self.spare = None;
        }

        pub fn invalidate_tunneled_env(&mut self) {
            self.tunneled_env = None;
            if self.spare.as_ref().is_some_and(|s| s.use_tunneled_env) {
                self.spare = None;
            }
        }

        /// Lazily initializes and returns the single shared Direct WebView2 environment.
        pub fn ensure_direct_env(&mut self) -> Result<ICoreWebView2Environment, String> {
            if let Some(ref env) = self.direct_env {
                return Ok(env.clone());
            }
            let args = build_direct_env_args(
                &self.config.shield_config,
                self.config.hardware_acceleration,
                self.config.external_args.as_deref(),
            );
            let dir = self.config.data_root.join("direct");
            let env = create_environment(
                &dir,
                args,
                self.config.enable_browser_extensions,
                self.config.fluent_overlay_scrollbars,
                &self.config.custom_schemes,
            )?;
            self.direct_env = Some(env.clone());
            Ok(env)
        }

        /// Lazily initializes and returns the shared Tunneled WebView2 environment for `proxy_port`.
        /// Never created until explicitly requested with `proxy_port > 0`.
        pub fn ensure_tunneled_env(
            &mut self,
            proxy_port: u16,
        ) -> Result<ICoreWebView2Environment, String> {
            if let Some((cached_port, ref env)) = self.tunneled_env {
                if cached_port == proxy_port && proxy_port > 0 {
                    return Ok(env.clone());
                }
            }
            let args = build_tunneled_env_args(
                &self.config.shield_config,
                self.config.hardware_acceleration,
                proxy_port,
                self.config.external_args.as_deref(),
            )?;
            let dir = self.config.data_root.join(format!("tunneled-{proxy_port}"));
            let env = create_environment(
                &dir,
                args,
                self.config.enable_browser_extensions,
                self.config.fluent_overlay_scrollbars,
                &self.config.custom_schemes,
            )?;
            self.tunneled_env = Some((proxy_port, env.clone()));
            Ok(env)
        }

        fn ensure_env_for(
            &mut self,
            use_tunneled: bool,
            proxy_port: u16,
        ) -> Result<ICoreWebView2Environment, String> {
            if use_tunneled {
                self.ensure_tunneled_env(proxy_port)
            } else {
                self.ensure_direct_env()
            }
        }

        /// Pre-warms a hidden `about:blank` spare `AetherWebView` if none is currently parked.
        pub fn warm_spare_if_idle(
            &mut self,
            parent_hwnd: HWND,
            workspace_id: &str,
            is_private: bool,
            use_tunneled_env: bool,
            proxy_port: u16,
        ) -> bool {
            if self.spare.is_some() || parent_hwnd.is_invalid() {
                return false;
            }
            if use_tunneled_env && proxy_port == 0 {
                return false;
            }
            let profile_name = profile_name_for_tab(workspace_id, is_private);
            let Ok(env) = self.ensure_env_for(use_tunneled_env, proxy_port) else {
                return false;
            };
            let Ok(hwnd) = create_tab_container_hwnd(parent_hwnd, (0, 0, 1, 1), false) else {
                return false;
            };
            let Ok(controller) =
                create_controller_for_profile(hwnd, &env, &profile_name, is_private)
            else {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return false;
            };
            let Ok(webview) = (unsafe { controller.CoreWebView2() }) else {
                unsafe {
                    let _ = controller.Close();
                    let _ = DestroyWindow(hwnd);
                }
                return false;
            };
            unsafe {
                let _ = controller.SetIsVisible(false);
                let _ = webview.Navigate(w!("about:blank"));
            }
            let wv = AetherWebView {
                id: String::new(),
                parent: Cell::new(parent_hwnd),
                hwnd,
                controller,
                webview,
                env,
                profile_name: profile_name.clone(),
                is_private,
                is_tunneled: use_tunneled_env,
                closed: Cell::new(false),
            };
            self.spare = Some(SpareTabEntry {
                webview: wv,
                profile_name,
                is_private,
                use_tunneled_env,
                proxy_port,
            });
            true
        }

        /// Takes a matching pre-warmed spare tab if available (and finishes configuring its
        /// init scripts, IPC, custom schemes, bounds, and navigation), or creates a new one.
        pub fn take_or_create_tab_webview(
            &mut self,
            parent_hwnd: HWND,
            spec: TabWebViewSpec,
        ) -> Result<AetherWebView, String> {
            let target_profile = profile_name_for_tab(&spec.workspace_id, spec.is_private);
            let spare_matches = self.spare.as_ref().is_some_and(|s| {
                !s.webview.is_closed()
                    && s.profile_name == target_profile
                    && s.is_private == spec.is_private
                    && s.use_tunneled_env == spec.use_tunneled_env
                    && (!spec.use_tunneled_env || s.proxy_port == spec.proxy_port)
            });

            if spare_matches {
                if let Some(mut entry) = self.spare.take() {
                    if entry.webview.parent_hwnd() != parent_hwnd {
                        entry.webview.reparent(parent_hwnd)?;
                    }
                    entry.webview.id = spec.tab_id.clone();
                    Self::finalize_tab_webview(&entry.webview, &spec)?;
                    return Ok(entry.webview);
                }
            }

            self.create_tab_webview(parent_hwnd, spec)
        }

        /// Creates a fresh [`AetherWebView`] inside `parent_hwnd` using the shared Direct or
        /// lazy Tunneled WebView2 environment and workspace/private profile options.
        pub fn create_tab_webview(
            &mut self,
            parent_hwnd: HWND,
            spec: TabWebViewSpec,
        ) -> Result<AetherWebView, String> {
            let profile_name = profile_name_for_tab(&spec.workspace_id, spec.is_private);
            let env = self.ensure_env_for(spec.use_tunneled_env, spec.proxy_port)?;
            let hwnd = create_tab_container_hwnd(parent_hwnd, spec.bounds, spec.visible)?;
            let controller =
                match create_controller_for_profile(hwnd, &env, &profile_name, spec.is_private) {
                    Ok(c) => c,
                    Err(e) => {
                        unsafe {
                            let _ = DestroyWindow(hwnd);
                        }
                        return Err(e);
                    }
                };
            let webview = match unsafe { controller.CoreWebView2() } {
                Ok(core) => core,
                Err(e) => {
                    unsafe {
                        let _ = controller.Close();
                        let _ = DestroyWindow(hwnd);
                    }
                    return Err(format!("Controller::CoreWebView2 failed: {e}"));
                }
            };

            let awv = AetherWebView {
                id: spec.tab_id.clone(),
                parent: Cell::new(parent_hwnd),
                hwnd,
                controller,
                webview,
                env,
                profile_name,
                is_private: spec.is_private,
                is_tunneled: spec.use_tunneled_env,
                closed: Cell::new(false),
            };

            Self::finalize_tab_webview(&awv, &spec)?;
            Ok(awv)
        }

        fn finalize_tab_webview(awv: &AetherWebView, spec: &TabWebViewSpec) -> Result<(), String> {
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
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;

    pub struct AetherWebView {
        id: String,
    }

    impl AetherWebView {
        pub fn id(&self) -> &str {
            &self.id
        }
        pub fn evaluate_script(&self, _js: &str) -> Result<(), String> {
            Err("WebView2 unsupported on non-Windows".to_string())
        }
        pub fn close(&self) {}
    }

    pub fn set_webview_transparent_background<W: super::super::AsWebViewRef + ?Sized>(
        _webview: &W,
        _transparent: bool,
    ) -> Result<(), String> {
        Err("WebView2 unsupported on non-Windows".to_string())
    }

    pub struct SharedTabEnvManager {
        config: TabEnvConfig,
    }

    impl SharedTabEnvManager {
        pub fn new(config: TabEnvConfig) -> Self {
            Self { config }
        }
        pub fn config(&self) -> &TabEnvConfig {
            &self.config
        }
        pub fn update_config(&mut self, config: TabEnvConfig) {
            self.config = config;
        }
        pub fn has_direct_env(&self) -> bool {
            false
        }
        pub fn has_tunneled_env(&self) -> bool {
            false
        }
        pub fn has_spare(&self) -> bool {
            false
        }
        pub fn invalidate_spare(&mut self) {}
        pub fn invalidate_tunneled_env(&mut self) {}
        pub fn warm_spare_if_idle(
            &mut self,
            _parent_hwnd: isize,
            _workspace_id: &str,
            _is_private: bool,
            _use_tunneled_env: bool,
            _proxy_port: u16,
        ) -> bool {
            false
        }
        pub fn create_tab_webview(
            &mut self,
            _parent_hwnd: isize,
            _spec: TabWebViewSpec,
        ) -> Result<AetherWebView, String> {
            Err("WebView2 unsupported on non-Windows".to_string())
        }
        pub fn take_or_create_tab_webview(
            &mut self,
            _parent_hwnd: isize,
            _spec: TabWebViewSpec,
        ) -> Result<AetherWebView, String> {
            Err("WebView2 unsupported on non-Windows".to_string())
        }
    }
}

pub use imp::{set_webview_transparent_background, AetherWebView, SharedTabEnvManager};

#[cfg(test)]
mod tests {
    use super::{
        build_direct_env_args, build_tunneled_env_args, is_custom_protocol_request_uri,
        profile_name_for_tab, rewrite_custom_protocol_url, sanitize_profile_name,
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
    fn direct_and_tunneled_env_args_separate_quic_and_proxy_routing() {
        let cfg = ShieldConfig::default();
        let direct = build_direct_env_args(&cfg, true, Some("--enable-logging"));
        assert!(direct.contains("--enable-quic"));
        assert!(!direct.contains("--proxy-server="));
        assert!(!direct.contains("--disable-quic"));
        assert!(direct.contains("--enable-logging"));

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
}
