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

use aether_core::models::ShieldConfig;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Default bounded wait for a WebView2 browser process (`msedgewebview2.exe`) to flush
/// SQLite cookies/storage and exit cleanly during app shutdown or Direct <-> Tunneled switch.
pub const DEFAULT_ENV_SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(2500);

/// Strict finite cap on Win32 messages drained per slice in `pump_pending_messages`.
/// Prevents nested message-pump livelocks (such as `tao`'s `WM_PAINT` <-> `RDW_INTERNALPAINT`
/// re-arming cycle during `WindowEvent::CloseRequested`).
pub(crate) const MAX_PUMP_MSGS_PER_SLICE: usize = 64;

/// Maps an asynchronous WebView2 COM completion callback `(error_code, value)` into a single
/// `Result` so callers never early-return before sending on their `mpsc::Sender` (which would
/// deadlock `wait_with_pump`).
pub(crate) fn resolve_com_completion<T, E>(
    error_code: Result<(), E>,
    value: Option<T>,
    null_err: E,
) -> Result<T, E> {
    error_code.and_then(|()| value.ok_or(null_err))
}

/// Returns `true` only when a managed WebView2 environment handle exists and has zero live
/// controllers remaining on it.
pub(crate) fn should_release_managed_env(has_env: bool, live_controllers: usize) -> bool {
    has_env && live_controllers == 0
}

/// Deterministic WebView2 UserDataFolder layout resolved for [`SharedTabEnvManager`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedTabStorageLayout {
    /// Primary UserDataFolder shared across Direct and Tunneled modes so toggling tunnel
    /// modes or restarting with `autoConnectOnStart: false` never splits cookie jars.
    pub primary_user_data_dir: PathBuf,
    /// Deterministic fallback UserDataFolder if the primary UDF is temporarily held open by
    /// another window's Direct environment during a live multi-window switch.
    pub direct_fallback_dir: PathBuf,
    /// Deterministic, port-free fallback UserDataFolder if the primary UDF is temporarily held
    /// open by another window's Direct environment during a live multi-window switch.
    pub tunneled_fallback_dir: PathBuf,
    /// When `true`, the default Personal workspace (`"ws-default"`) uses WebView2's native
    /// `Default` profile (omitting `SetProfileName`), allowing v2.6.8 `WebView2Profile`
    /// cookies, localStorage, and DPAPI `Local State` keys to load in-place non-destructively.
    pub default_ws_uses_default_profile: bool,
}

fn resolve_app_data_dir_from_shared_tabs_root(data_root: &Path) -> Option<PathBuf> {
    let leaf = data_root.file_name()?.to_str()?;
    if !leaf.eq_ignore_ascii_case("shared-tabs") {
        return None;
    }
    let profiles_dir = data_root.parent()?;
    let profiles_name = profiles_dir.file_name()?.to_str()?;
    if !profiles_name.eq_ignore_ascii_case("Profiles") {
        return None;
    }
    profiles_dir.parent().map(Path::to_path_buf)
}

/// Resolves the deterministic, non-destructive WebView2 UserDataFolder layout for tabs:
///
/// - **Upgrading from v2.6.8 / v2.9.x** (`<data_dir>/WebView2Profile/EBWebView/Default` exists):
///   Reuses `<data_dir>/WebView2Profile` in-place with `"ws-default"` mapped to the native
///   `Default` profile so all existing cookies & DPAPI-encrypted `Local State` keys stay intact
///   without copying or deleting any profile directory.
/// - **Upgrading from a fresh v3.0.0 install** (no `WebView2Profile/EBWebView/Default`, but
///   `<data_root>/direct/EBWebView/WV2Profile_ws-default` exists):
///   Preserves `<data_root>/direct` + `SetProfileName("ws-default")` so fresh v3.0.0 users do
///   not lose existing logins either.
/// - **Brand-new install** (neither exists):
///   Uses `<data_dir>/WebView2Profile` with `"ws-default"` on the `Default` profile.
/// - **Direct & Tunneled environments** share `primary_user_data_dir` (and fall back to the
///   port-free `tunneled_fallback_dir` only if another window holds the primary UDF during a
///   live switch) — never embedding ephemeral proxy ports in folder names.
pub fn resolve_shared_tab_storage_layout(data_root: &Path) -> SharedTabStorageLayout {
    let v3_direct_dir = data_root.join("direct");
    let tunneled_fallback_dir = data_root.join("tunneled");

    if let Some(app_data_dir) = resolve_app_data_dir_from_shared_tabs_root(data_root) {
        let v2_profile_dir = app_data_dir.join("WebView2Profile");
        let v2_has_default = v2_profile_dir.join("EBWebView").join("Default").is_dir();
        let v3_has_ws_default = v3_direct_dir
            .join("EBWebView")
            .join("WV2Profile_ws-default")
            .is_dir();

        if v2_has_default || !v3_has_ws_default {
            return SharedTabStorageLayout {
                primary_user_data_dir: v2_profile_dir,
                direct_fallback_dir: v3_direct_dir,
                tunneled_fallback_dir,
                default_ws_uses_default_profile: true,
            };
        }

        return SharedTabStorageLayout {
            primary_user_data_dir: v3_direct_dir.clone(),
            direct_fallback_dir: v3_direct_dir,
            tunneled_fallback_dir,
            default_ws_uses_default_profile: false,
        };
    }

    let root_has_default = data_root.join("EBWebView").join("Default").is_dir();
    let v3_has_ws_default = v3_direct_dir
        .join("EBWebView")
        .join("WV2Profile_ws-default")
        .is_dir();
    if root_has_default && !v3_has_ws_default {
        SharedTabStorageLayout {
            primary_user_data_dir: data_root.to_path_buf(),
            direct_fallback_dir: v3_direct_dir,
            tunneled_fallback_dir,
            default_ws_uses_default_profile: true,
        }
    } else {
        SharedTabStorageLayout {
            primary_user_data_dir: v3_direct_dir.clone(),
            direct_fallback_dir: v3_direct_dir,
            tunneled_fallback_dir,
            default_ws_uses_default_profile: false,
        }
    }
}

/// Resolves the `ICoreWebView2ControllerOptions::SetProfileName` argument for a tab:
/// - Private tabs ALWAYS use `Some("ws-private")` (with `SetIsInPrivateModeEnabled(true)`)
///   and NEVER touch the `Default` profile.
/// - Regular tabs in the default Personal workspace (`"ws-default"`) return `None` (omit
///   `SetProfileName`, opening WebView2's native `Default` profile) when
///   `default_ws_uses_default_profile` is `true`.
/// - All other workspaces use their deterministic `Some("ws-<id>")` profile name.
pub fn controller_profile_name_for_options(
    profile_name: &str,
    is_private: bool,
    default_ws_uses_default_profile: bool,
) -> Option<&str> {
    if is_private {
        Some("ws-private")
    } else if default_ws_uses_default_profile && profile_name == "ws-default" {
        None
    } else {
        Some(profile_name)
    }
}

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
    dyn Fn(&str, http::Request<Vec<u8>>) -> http::Response<std::borrow::Cow<'static, [u8]>>
        + Send
        + Sync,
>;
pub type ChromeProtocolHandler =
    Arc<dyn Fn(&str) -> http::Response<std::borrow::Cow<'static, [u8]>> + Send + Sync>;
pub type IpcMessageHandler = Arc<dyn Fn(&str, &str) + Send + Sync>;
pub type IpcOriginVerifier = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// Dedicated non-tab profile name for the privileged Chrome UI inside `direct_env`.
/// Never prefixed with `"ws-"` and never falls back to the user's `Default` profile.
pub const CHROME_PROFILE_NAME: &str = "aether-chrome";

/// Returns custom schemes to register on an environment: only the Direct environment
/// receives `configured` (`aether-chrome`), while the Tunneled environment always gets `&[]`.
pub(crate) fn env_custom_schemes(
    use_tunneled: bool,
    configured: &[CustomSchemeConfig],
) -> &[CustomSchemeConfig] {
    if use_tunneled {
        &[]
    } else {
        configured
    }
}

/// Privileged Chrome UI WebView2 creation specification inside `direct_env`.
pub struct ChromeWebViewSpec {
    pub bounds: (i32, i32, i32, i32),
    pub visible: bool,
    pub z_order_bottom: bool,
    pub transparent_background: bool,
    pub devtools_enabled: bool,
    pub disable_reputation_checking: bool,
    pub initial_url: String,
    pub boot_script: Option<String>,
    pub expose_window_ipc: bool,
    pub ipc_handler: Option<IpcMessageHandler>,
    pub ipc_origin_verifier: Option<IpcOriginVerifier>,
    pub protocol_handler: Option<ChromeProtocolHandler>,
}

impl Default for ChromeWebViewSpec {
    fn default() -> Self {
        Self {
            bounds: (0, 0, 1, 1),
            visible: true,
            z_order_bottom: true,
            transparent_background: false,
            devtools_enabled: cfg!(debug_assertions),
            disable_reputation_checking: true,
            initial_url: "aether-chrome://localhost/index.html".to_string(),
            boot_script: None,
            expose_window_ipc: true,
            ipc_handler: None,
            ipc_origin_verifier: None,
            protocol_handler: None,
        }
    }
}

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
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
    use std::sync::{mpsc, Once};
    use std::time::Instant;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2Controller,
        ICoreWebView2Controller2, ICoreWebView2Controller4, ICoreWebView2CustomSchemeRegistration,
        ICoreWebView2Environment, ICoreWebView2Environment10, ICoreWebView2Environment5,
        ICoreWebView2EnvironmentOptions, ICoreWebView2Settings2, ICoreWebView2Settings3,
        ICoreWebView2Settings5, ICoreWebView2Settings6, ICoreWebView2Settings8,
        ICoreWebView2Settings9, ICoreWebView2WebResourceRequest, ICoreWebView2WebResourceResponse,
        ICoreWebView2_22, COREWEBVIEW2_COLOR, COREWEBVIEW2_SCROLLBAR_STYLE_DEFAULT,
        COREWEBVIEW2_SCROLLBAR_STYLE_FLUENT_OVERLAY, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
    };
    use webview2_com::{
        take_pwstr, BrowserProcessExitedEventHandler, CoreWebView2CustomSchemeRegistration,
        CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
        CreateCoreWebView2EnvironmentCompletedHandler, ExecuteScriptCompletedHandler,
        NavigationStartingEventHandler, NewWindowRequestedEventHandler,
        WebMessageReceivedEventHandler, WebResourceRequestedEventHandler,
    };
    use windows::core::{w, Interface, BOOL, HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, E_POINTER, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WAIT_OBJECT_0, WPARAM,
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
    use windows::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows::Win32::UI::Shell::SHCreateMemStream;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetWindow,
        MsgWaitForMultipleObjects, PeekMessageW, PostQuitMessage, RegisterClassExW, SetParent,
        SetWindowPos, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, GW_CHILD, HCURSOR,
        HICON, HWND_BOTTOM, HWND_TOP, MSG, PM_QS_POSTMESSAGE, PM_QS_SENDMESSAGE, PM_REMOVE,
        QS_POSTMESSAGE, QS_SENDMESSAGE, QS_TIMER, SWP_ASYNCWINDOWPOS, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOW,
        WINDOW_EX_STYLE, WM_QUIT, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN, WS_VISIBLE,
    };

    static REGISTER_CONTAINER_CLASS: Once = Once::new();
    const CONTAINER_CLASS_NAME: PCWSTR = w!("AETHER_TAB_WEBVIEW");

    /// Win32 window procedure for child WebView2 container HWNDs forwarding focus to child.
    ///
    /// # Safety
    /// Invoked by Win32 window dispatch with a valid container `hwnd` and message arguments.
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
        // SAFETY: Registers a static Win32 window class once per process using valid static strings.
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
        z_order_bottom: bool,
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
        // SAFETY: `parent` was checked non-invalid and `CONTAINER_CLASS_NAME` is registered above.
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
            let insert_after = if z_order_bottom {
                HWND_BOTTOM
            } else {
                HWND_TOP
            };
            let _ = SetWindowPos(
                hwnd,
                Some(insert_after),
                0,
                0,
                0,
                0,
                SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOOWNERZORDER | SWP_NOSIZE,
            );
            Ok(hwnd)
        }
    }

    struct ControllerCounterGuard {
        counter: Arc<AtomicUsize>,
        released: Cell<bool>,
    }

    impl ControllerCounterGuard {
        fn acquire(counter: &Arc<AtomicUsize>) -> Self {
            counter.fetch_add(1, Ordering::AcqRel);
            Self {
                counter: Arc::clone(counter),
                released: Cell::new(false),
            }
        }

        fn release(&self) {
            if !self.released.replace(true) {
                self.counter.fetch_sub(1, Ordering::AcqRel);
            }
        }
    }

    impl Drop for ControllerCounterGuard {
        fn drop(&mut self) {
            self.release();
        }
    }

    /// Native Win32 WebView2 wrapper owned directly by Aether's shared environment manager.
    ///
    /// Exposes COM/HWND accessors and lifecycle methods for both the Chrome UI and tab WebViews
    /// and implements [`super::super::AsWebViewRef`].
    pub struct AetherWebView {
        pub(super) id: String,
        parent: Cell<HWND>,
        hwnd: HWND,
        controller: ICoreWebView2Controller,
        webview: ICoreWebView2,
        env: ICoreWebView2Environment,
        is_private: bool,
        is_tunneled: bool,
        closed: Cell<bool>,
        controller_guard: ControllerCounterGuard,
    }

    impl Drop for AetherWebView {
        fn drop(&mut self) {
            self.close();
            if !self.hwnd.is_invalid() {
                // SAFETY: Destroys the child container HWND exclusively owned by this `AetherWebView`.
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

        pub fn is_private(&self) -> bool {
            self.is_private
        }

        pub fn is_tunneled(&self) -> bool {
            self.is_tunneled
        }

        pub fn is_closed(&self) -> bool {
            self.closed.get()
        }

        pub fn load_url(&self, url: &str) -> Result<(), String> {
            let h = HSTRING::from(url);
            // SAFETY: Navigates a live `ICoreWebView2` on the UI STA thread.
            unsafe {
                self.webview
                    .Navigate(&h)
                    .map_err(|e| format!("Navigate failed: {e}"))
            }
        }

        pub fn url(&self) -> Result<String, String> {
            let mut raw = PWSTR::null();
            // SAFETY: Reads the current URL from a live `ICoreWebView2` on the UI STA thread.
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
            // SAFETY: Executes `js_h` on a live `ICoreWebView2` on the UI STA thread.
            unsafe {
                self.webview
                    .ExecuteScript(&js_h, &handler)
                    .map_err(|e| format!("ExecuteScript failed: {e}"))
            }
        }

        pub fn zoom(&self, scale_factor: f64) -> Result<(), String> {
            // SAFETY: Updates zoom factor on a live `ICoreWebView2Controller` on the UI STA thread.
            unsafe {
                self.controller
                    .SetZoomFactor(scale_factor)
                    .map_err(|e| format!("SetZoomFactor failed: {e}"))
            }
        }

        pub fn set_visible(&self, visible: bool) -> Result<(), String> {
            // SAFETY: Shows/hides the owned container HWND and `ICoreWebView2Controller` on the UI thread.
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
            // SAFETY: Synchronizes owned container HWND and `ICoreWebView2Controller` bounds on the UI thread.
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

        pub fn reparent(&self, new_parent: HWND) -> Result<(), String> {
            if new_parent.is_invalid() {
                return Err("Target parent HWND is invalid".to_string());
            }
            // SAFETY: Reparents owned `self.hwnd` into verified live `new_parent` on the UI STA thread.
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

        pub fn close(&self) {
            if !self.closed.replace(true) {
                // SAFETY: Closes owned `ICoreWebView2Controller` once on the UI STA thread.
                unsafe {
                    let _ = self.controller.Close();
                }
                self.controller_guard.release();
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
        // SAFETY: Updates default background color on a live `ICoreWebView2Controller2` on the UI STA thread.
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
                    let res = resolve_com_completion(
                        error_code,
                        environment,
                        windows::core::Error::from(E_POINTER),
                    );
                    let _ = tx.send(res);
                    Ok(())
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

    fn create_controller_for_profile_strict(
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
        // SAFETY: Attaches the Chrome UI `NavigationStarting` allow-list guard on the UI STA
        // thread owning `webview` BEFORE the initial `load_url` executes.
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

    fn create_controller_for_profile(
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

    /// Builds a WebView2 `ICoreWebView2WebResourceResponse` from an HTTP response payload.
    ///
    /// # Safety
    /// Must be invoked on the UI STA thread with a valid `ICoreWebView2Environment`.
    unsafe fn build_web_resource_response(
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

    struct ManagedEnv {
        env: ICoreWebView2Environment,
        user_data_dir: PathBuf,
        browser_pid: Arc<AtomicU32>,
        exited: Arc<AtomicBool>,
        exited_token: i64,
    }

    impl ManagedEnv {
        fn new(env: ICoreWebView2Environment, user_data_dir: PathBuf) -> Self {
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

        fn note_controller_created(&self, webview: &ICoreWebView2) {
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

    fn shutdown_managed_env_and_wait(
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
        storage_layout: SharedTabStorageLayout,
        direct_env: Option<ManagedEnv>,
        tunneled_env: Option<(u16, ManagedEnv)>,
        live_direct_controllers: Arc<AtomicUsize>,
        live_tunneled_controllers: Arc<AtomicUsize>,
        spare: Option<SpareTabEntry>,
    }

    impl SharedTabEnvManager {
        pub fn new(config: TabEnvConfig) -> Self {
            let storage_layout = resolve_shared_tab_storage_layout(&config.data_root);
            Self {
                config,
                storage_layout,
                direct_env: None,
                tunneled_env: None,
                live_direct_controllers: Arc::new(AtomicUsize::new(0)),
                live_tunneled_controllers: Arc::new(AtomicUsize::new(0)),
                spare: None,
            }
        }

        #[cfg(test)]
        pub fn storage_layout(&self) -> &SharedTabStorageLayout {
            &self.storage_layout
        }

        pub fn update_config(&mut self, config: TabEnvConfig) {
            if config.data_root != self.config.data_root {
                self.storage_layout = resolve_shared_tab_storage_layout(&config.data_root);
            }
            self.config = config;
        }

        #[cfg(test)]
        pub fn has_direct_env(&self) -> bool {
            self.direct_env.is_some()
        }

        #[cfg(test)]
        pub fn has_tunneled_env(&self) -> bool {
            self.tunneled_env.is_some()
        }

        pub fn tunneled_proxy_port(&self) -> Option<u16> {
            self.tunneled_env.as_ref().map(|(port, _)| *port)
        }

        #[cfg(test)]
        pub fn live_direct_controller_count(&self) -> usize {
            self.live_direct_controllers.load(Ordering::Acquire)
        }

        #[cfg(test)]
        pub fn live_tunneled_controller_count(&self) -> usize {
            self.live_tunneled_controllers.load(Ordering::Acquire)
        }

        pub fn invalidate_spare(&mut self) {
            self.spare = None;
        }

        pub fn invalidate_direct_env(&mut self) {
            if self.spare.as_ref().is_some_and(|s| !s.use_tunneled_env) {
                self.spare = None;
            }
            self.direct_env = None;
        }

        pub fn invalidate_direct_env_if_exited(&mut self) -> bool {
            let exited = self.direct_env.as_ref().is_some_and(|m| {
                if m.exited.load(Ordering::Acquire) {
                    return true;
                }
                let pid = m.browser_pid.load(Ordering::Acquire);
                if pid == 0 {
                    return false;
                }
                // SAFETY: Opens a synchronize-only handle to probe whether `pid` has exited, then closes it.
                let Ok(handle) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else {
                    return true;
                };
                // SAFETY: Non-blocking exit check on the handle opened above.
                let done = unsafe { WaitForSingleObject(handle, 0) } == WAIT_OBJECT_0;
                // SAFETY: Closes the temporary process handle opened above.
                unsafe {
                    let _ = CloseHandle(handle);
                }
                done
            });
            if exited {
                self.invalidate_direct_env();
            }
            exited
        }

        pub fn invalidate_tunneled_env(&mut self) {
            if self.spare.as_ref().is_some_and(|s| s.use_tunneled_env) {
                self.spare = None;
            }
            self.tunneled_env = None;
        }

        /// Releases the Direct WebView2 environment and, when no controllers remain live on it,
        /// pumps Win32 messages until `msedgewebview2.exe` flushes cookies/storage and exits.
        pub fn shutdown_direct_env_and_wait(&mut self, timeout: Duration) -> bool {
            if self.spare.as_ref().is_some_and(|s| !s.use_tunneled_env) {
                self.spare = None;
            }
            if self.direct_env.is_none() {
                return true;
            }
            let live = self.live_direct_controllers.load(Ordering::Acquire);
            if !should_release_managed_env(true, live) {
                return false;
            }
            let Some(managed) = self.direct_env.take() else {
                return true;
            };
            shutdown_managed_env_and_wait(managed, 0, timeout)
        }

        /// Releases the Tunneled WebView2 environment and, when no controllers remain live on it,
        /// pumps Win32 messages until `msedgewebview2.exe` flushes cookies/storage and exits.
        pub fn shutdown_tunneled_env_and_wait(&mut self, timeout: Duration) -> bool {
            if self.spare.as_ref().is_some_and(|s| s.use_tunneled_env) {
                self.spare = None;
            }
            if self.tunneled_env.is_none() {
                return true;
            }
            let live = self.live_tunneled_controllers.load(Ordering::Acquire);
            if !should_release_managed_env(true, live) {
                return false;
            }
            let Some((_, managed)) = self.tunneled_env.take() else {
                return true;
            };
            shutdown_managed_env_and_wait(managed, 0, timeout)
        }

        /// Gracefully releases all managed WebView2 environments (spare, direct, tunneled) and
        /// waits up to `timeout` for their browser processes to flush SQLite cookie/storage WALs
        /// and exit cleanly before `tao` terminates the host process.
        pub fn shutdown_all_and_wait(&mut self, timeout: Duration) {
            self.invalidate_spare();
            let start = Instant::now();
            let _ = self.shutdown_direct_env_and_wait(timeout);
            let remaining = timeout.saturating_sub(start.elapsed());
            let _ = self.shutdown_tunneled_env_and_wait(remaining);
        }

        /// Lazily initializes and returns the single shared Direct WebView2 environment.
        pub fn ensure_direct_env(&mut self) -> Result<ICoreWebView2Environment, String> {
            if let Some(ref managed) = self.direct_env {
                return Ok(managed.env.clone());
            }
            if self.tunneled_env.is_some() {
                if self.spare.as_ref().is_some_and(|s| s.use_tunneled_env) {
                    self.spare = None;
                }
                if self.live_tunneled_controllers.load(Ordering::Acquire) == 0 {
                    let _ = self.shutdown_tunneled_env_and_wait(DEFAULT_ENV_SHUTDOWN_TIMEOUT);
                }
            }
            let args = build_direct_env_args(
                &self.config.shield_config,
                self.config.hardware_acceleration,
                self.config.external_args.as_deref(),
            );
            let primary_dir = self.storage_layout.primary_user_data_dir.clone();
            let fallback_dir = self.storage_layout.direct_fallback_dir.clone();
            let primary_in_use_by_tunneled = self
                .tunneled_env
                .as_ref()
                .is_some_and(|(_, m)| m.user_data_dir == primary_dir);

            let direct_schemes = env_custom_schemes(false, &self.config.custom_schemes);
            let (chosen_dir, env) = if !primary_in_use_by_tunneled {
                match create_environment(
                    &primary_dir,
                    args.clone(),
                    self.config.enable_browser_extensions,
                    self.config.fluent_overlay_scrollbars,
                    direct_schemes,
                ) {
                    Ok(env) => (primary_dir, env),
                    Err(primary_err) if fallback_dir != primary_dir => {
                        let env = create_environment(
                            &fallback_dir,
                            args,
                            self.config.enable_browser_extensions,
                            self.config.fluent_overlay_scrollbars,
                            direct_schemes,
                        )
                        .map_err(|fb_err| format!("{primary_err}; fallback failed: {fb_err}"))?;
                        (fallback_dir, env)
                    }
                    Err(err) => return Err(err),
                }
            } else {
                let env = create_environment(
                    &fallback_dir,
                    args,
                    self.config.enable_browser_extensions,
                    self.config.fluent_overlay_scrollbars,
                    direct_schemes,
                )?;
                (fallback_dir, env)
            };

            let managed = ManagedEnv::new(env.clone(), chosen_dir);
            self.direct_env = Some(managed);
            Ok(env)
        }

        /// Lazily initializes and returns the shared Tunneled WebView2 environment for `proxy_port`.
        /// Never created until explicitly requested with `proxy_port > 0`.
        ///
        /// Reuses the same `primary_user_data_dir` as Direct mode once the Direct environment has
        /// exited cleanly so toggling Fast-DPI/DoH/Proxy or restarting with `autoConnectOnStart: false`
        /// never logs the user out. If another window still holds the primary UDF open, falls back
        /// to a deterministic port-free `tunneled` directory (never `tunneled-{proxy_port}`).
        pub fn ensure_tunneled_env(
            &mut self,
            proxy_port: u16,
        ) -> Result<ICoreWebView2Environment, String> {
            if let Some((cached_port, ref managed)) = self.tunneled_env {
                if cached_port == proxy_port && proxy_port > 0 {
                    return Ok(managed.env.clone());
                }
            }
            if self.tunneled_env.is_some() {
                if self.spare.as_ref().is_some_and(|s| s.use_tunneled_env) {
                    self.spare = None;
                }
                if self.live_tunneled_controllers.load(Ordering::Acquire) == 0 {
                    let _ = self.shutdown_tunneled_env_and_wait(DEFAULT_ENV_SHUTDOWN_TIMEOUT);
                }
            }
            if self.direct_env.is_some() {
                if self.spare.as_ref().is_some_and(|s| !s.use_tunneled_env) {
                    self.spare = None;
                }
                if self.live_direct_controllers.load(Ordering::Acquire) == 0 {
                    let _ = self.shutdown_direct_env_and_wait(DEFAULT_ENV_SHUTDOWN_TIMEOUT);
                }
            }
            let args = build_tunneled_env_args(
                &self.config.shield_config,
                self.config.hardware_acceleration,
                proxy_port,
                self.config.external_args.as_deref(),
            )?;
            let primary_dir = self.storage_layout.primary_user_data_dir.clone();
            let fallback_dir = self.storage_layout.tunneled_fallback_dir.clone();
            let primary_in_use_by_direct = self
                .direct_env
                .as_ref()
                .is_some_and(|m| m.user_data_dir == primary_dir);

            let tunneled_schemes = env_custom_schemes(true, &self.config.custom_schemes);
            let (chosen_dir, env) = if !primary_in_use_by_direct {
                match create_environment(
                    &primary_dir,
                    args.clone(),
                    self.config.enable_browser_extensions,
                    self.config.fluent_overlay_scrollbars,
                    tunneled_schemes,
                ) {
                    Ok(env) => (primary_dir, env),
                    Err(primary_err) if fallback_dir != primary_dir => {
                        let env = create_environment(
                            &fallback_dir,
                            args,
                            self.config.enable_browser_extensions,
                            self.config.fluent_overlay_scrollbars,
                            tunneled_schemes,
                        )
                        .map_err(|fb_err| format!("{primary_err}; fallback failed: {fb_err}"))?;
                        (fallback_dir, env)
                    }
                    Err(err) => return Err(err),
                }
            } else {
                let env = create_environment(
                    &fallback_dir,
                    args,
                    self.config.enable_browser_extensions,
                    self.config.fluent_overlay_scrollbars,
                    tunneled_schemes,
                )?;
                (fallback_dir, env)
            };

            let managed = ManagedEnv::new(env.clone(), chosen_dir);
            self.tunneled_env = Some((proxy_port, managed));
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

        fn note_controller_created_on_env(&self, use_tunneled: bool, webview: &ICoreWebView2) {
            if use_tunneled {
                if let Some((_, ref managed)) = self.tunneled_env {
                    managed.note_controller_created(webview);
                }
            } else if let Some(ref managed) = self.direct_env {
                managed.note_controller_created(webview);
            }
        }

        fn acquire_controller_guard(&self, use_tunneled: bool) -> ControllerCounterGuard {
            if use_tunneled {
                ControllerCounterGuard::acquire(&self.live_tunneled_controllers)
            } else {
                ControllerCounterGuard::acquire(&self.live_direct_controllers)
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
            let opt_profile_name = controller_profile_name_for_options(
                &profile_name,
                is_private,
                self.storage_layout.default_ws_uses_default_profile,
            );
            let Ok(env) = self.ensure_env_for(use_tunneled_env, proxy_port) else {
                return false;
            };
            let Ok(hwnd) = create_tab_container_hwnd(parent_hwnd, (0, 0, 1, 1), false, false)
            else {
                return false;
            };
            let Ok(controller) =
                create_controller_for_profile(hwnd, &env, opt_profile_name, is_private)
            else {
                // SAFETY: Cleans up the unattached container HWND created on the UI thread above.
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return false;
            };
            // SAFETY: Queries the `ICoreWebView2` belonging to `controller` on the UI STA thread.
            let Ok(webview) = (unsafe { controller.CoreWebView2() }) else {
                // SAFETY: Closes failed controller and destroys container HWND on the UI STA thread.
                unsafe {
                    let _ = controller.Close();
                    let _ = DestroyWindow(hwnd);
                }
                return false;
            };
            self.note_controller_created_on_env(use_tunneled_env, &webview);
            let controller_guard = self.acquire_controller_guard(use_tunneled_env);
            // SAFETY: Hides the spare controller and primes it at `about:blank` on the UI STA thread.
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
                is_private,
                is_tunneled: use_tunneled_env,
                closed: Cell::new(false),
                controller_guard,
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
            let opt_profile_name = controller_profile_name_for_options(
                &profile_name,
                spec.is_private,
                self.storage_layout.default_ws_uses_default_profile,
            );
            let env = self.ensure_env_for(spec.use_tunneled_env, spec.proxy_port)?;
            let hwnd = create_tab_container_hwnd(parent_hwnd, spec.bounds, spec.visible, false)?;
            let controller = match create_controller_for_profile(
                hwnd,
                &env,
                opt_profile_name,
                spec.is_private,
            ) {
                Ok(c) => c,
                Err(e) => {
                    // SAFETY: Cleans up the unattached container HWND created on the UI thread above.
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                    return Err(e);
                }
            };
            // SAFETY: Queries the `ICoreWebView2` belonging to `controller` on the UI STA thread.
            let webview = match unsafe { controller.CoreWebView2() } {
                Ok(core) => core,
                Err(e) => {
                    // SAFETY: Closes failed controller and destroys container HWND on the UI STA thread.
                    unsafe {
                        let _ = controller.Close();
                        let _ = DestroyWindow(hwnd);
                    }
                    return Err(format!("Controller::CoreWebView2 failed: {e}"));
                }
            };

            self.note_controller_created_on_env(spec.use_tunneled_env, &webview);
            let controller_guard = self.acquire_controller_guard(spec.use_tunneled_env);

            let awv = AetherWebView {
                id: spec.tab_id.clone(),
                parent: Cell::new(parent_hwnd),
                hwnd,
                controller,
                webview,
                env,
                is_private: spec.is_private,
                is_tunneled: spec.use_tunneled_env,
                closed: Cell::new(false),
                controller_guard,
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

        /// Creates the privileged Chrome UI [`AetherWebView`] inside `direct_env` using strict
        /// `ICoreWebView2Environment10` profile isolation (`SetProfileName("aether-chrome")`,
        /// never falling back to default profile and never prefixed with `"ws-"`).
        pub fn create_chrome_webview(
            &mut self,
            parent_hwnd: HWND,
            spec: ChromeWebViewSpec,
        ) -> Result<AetherWebView, String> {
            self.invalidate_direct_env_if_exited();
            let env = self.ensure_direct_env()?;
            let hwnd = create_tab_container_hwnd(
                parent_hwnd,
                spec.bounds,
                spec.visible,
                spec.z_order_bottom,
            )?;
            let controller = match create_controller_for_profile_strict(
                hwnd,
                &env,
                CHROME_PROFILE_NAME,
                false,
            ) {
                Ok(c) => c,
                Err(e) => {
                    // SAFETY: Cleans up the unattached Chrome container HWND on the UI thread.
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                    return Err(e);
                }
            };
            // SAFETY: Queries the `ICoreWebView2` belonging to `controller` on the UI STA thread.
            let webview = match unsafe { controller.CoreWebView2() } {
                Ok(core) => core,
                Err(e) => {
                    // SAFETY: Closes failed Chrome controller and destroys its container HWND.
                    unsafe {
                        let _ = controller.Close();
                        let _ = DestroyWindow(hwnd);
                    }
                    return Err(format!("Controller::CoreWebView2 failed: {e}"));
                }
            };

            self.note_controller_created_on_env(false, &webview);
            let controller_guard = self.acquire_controller_guard(false);

            let awv = AetherWebView {
                id: "aether-chrome".to_string(),
                parent: Cell::new(parent_hwnd),
                hwnd,
                controller,
                webview,
                env,
                is_private: false,
                is_tunneled: false,
                closed: Cell::new(false),
                controller_guard,
            };

            Self::finalize_chrome_webview(&awv, &spec)?;
            Ok(awv)
        }

        fn finalize_chrome_webview(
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
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;

    pub fn wait_for_browser_pid_exit(_pid: u32, _timeout: Duration) -> bool {
        true
    }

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
        storage_layout: SharedTabStorageLayout,
    }

    impl SharedTabEnvManager {
        pub fn new(config: TabEnvConfig) -> Self {
            let storage_layout = resolve_shared_tab_storage_layout(&config.data_root);
            Self {
                config,
                storage_layout,
            }
        }
        pub fn config(&self) -> &TabEnvConfig {
            &self.config
        }
        pub fn storage_layout(&self) -> &SharedTabStorageLayout {
            &self.storage_layout
        }
        pub fn update_config(&mut self, config: TabEnvConfig) {
            if config.data_root != self.config.data_root {
                self.storage_layout = resolve_shared_tab_storage_layout(&config.data_root);
            }
            self.config = config;
        }
        pub fn has_direct_env(&self) -> bool {
            false
        }
        pub fn has_tunneled_env(&self) -> bool {
            false
        }
        pub fn tunneled_proxy_port(&self) -> Option<u16> {
            None
        }
        pub fn live_direct_controller_count(&self) -> usize {
            0
        }
        pub fn live_tunneled_controller_count(&self) -> usize {
            0
        }
        pub fn has_spare(&self) -> bool {
            false
        }
        pub fn invalidate_spare(&mut self) {}
        pub fn invalidate_direct_env(&mut self) {}
        pub fn invalidate_direct_env_if_exited(&mut self) -> bool {
            false
        }
        pub fn invalidate_tunneled_env(&mut self) {}
        pub fn shutdown_direct_env_and_wait(&mut self, _timeout: Duration) -> bool {
            true
        }
        pub fn shutdown_tunneled_env_and_wait(&mut self, _timeout: Duration) -> bool {
            true
        }
        pub fn shutdown_all_and_wait(&mut self, _timeout: Duration) {}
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
        pub fn create_chrome_webview(
            &mut self,
            _parent_hwnd: isize,
            _spec: ChromeWebViewSpec,
        ) -> Result<AetherWebView, String> {
            Err("WebView2 unsupported on non-Windows".to_string())
        }
    }
}

pub use imp::{
    set_webview_transparent_background, wait_for_browser_pid_exit, AetherWebView,
    SharedTabEnvManager,
};

#[cfg(test)]
mod tests {
    use super::{
        build_direct_env_args, build_tunneled_env_args, controller_profile_name_for_options,
        env_custom_schemes, is_custom_protocol_request_uri, profile_name_for_tab,
        resolve_com_completion, resolve_shared_tab_storage_layout, rewrite_custom_protocol_url,
        sanitize_profile_name, should_release_managed_env, ChromeWebViewSpec, CustomSchemeConfig,
        SharedTabEnvManager, TabEnvConfig, TabWebViewSpec, CHROME_PROFILE_NAME,
        MAX_PUMP_MSGS_PER_SLICE,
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
        let sandbox =
            std::env::temp_dir().join(format!("aether-udf-layout-{}", uuid::Uuid::new_v4()));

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
        assert_eq!(mgr1.live_direct_controller_count(), 0);
        assert_eq!(mgr1.live_tunneled_controller_count(), 0);

        let _ = std::fs::remove_dir_all(&sandbox);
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

    #[test]
    fn chrome_scheme_isolation_registers_only_on_direct_env_and_isolates_chrome_profile() {
        let schemes = vec![CustomSchemeConfig {
            scheme_name: "aether-chrome".to_string(),
            treat_as_secure: true,
            has_authority_component: true,
            allowed_origins: Vec::new(),
        }];

        // Direct env gets aether-chrome; Tunneled env NEVER registers custom schemes.
        assert_eq!(env_custom_schemes(false, &schemes), schemes.as_slice());
        assert!(env_custom_schemes(true, &schemes).is_empty());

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

            assert!(super::wait_for_browser_pid_exit(
                0,
                Duration::from_millis(10)
            ));
            assert!(super::wait_for_browser_pid_exit(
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
                let _ = super::imp::pump_pending_messages(&mut init_quit);
                PAINT_COUNT.store(0, Ordering::SeqCst);
                APP_MSG_COUNT.store(0, Ordering::SeqCst);

                // Arm a pending internal WM_PAINT and post more than MAX_PUMP_MSGS_PER_SLICE
                // application messages; one pump slice must drain at most 64 posted messages
                // and must NEVER dispatch WM_PAINT.
                let _ = RedrawWindow(Some(hwnd), None, None, RDW_INTERNALPAINT);
                let extra = 10usize;
                for _ in 0..(MAX_PUMP_MSGS_PER_SLICE + extra) {
                    PostMessageW(Some(hwnd), TEST_APP_MSG, WPARAM(0), LPARAM(0))
                        .expect("PostMessageW");
                }

                let mut deferred_quit = None;
                let pumped1 = super::imp::pump_pending_messages(&mut deferred_quit);
                assert!(deferred_quit.is_none());
                assert_eq!(pumped1, MAX_PUMP_MSGS_PER_SLICE);
                assert_eq!(
                    APP_MSG_COUNT.load(Ordering::SeqCst),
                    MAX_PUMP_MSGS_PER_SLICE
                );
                assert_eq!(PAINT_COUNT.load(Ordering::SeqCst), 0);

                let pumped2 = super::imp::pump_pending_messages(&mut deferred_quit);
                assert_eq!(pumped2, extra);
                assert_eq!(
                    APP_MSG_COUNT.load(Ordering::SeqCst),
                    MAX_PUMP_MSGS_PER_SLICE + extra
                );
                assert_eq!(PAINT_COUNT.load(Ordering::SeqCst), 0);

                PostQuitMessage(42);
                super::imp::pump_pending_messages(&mut deferred_quit);
                assert_eq!(deferred_quit, Some(42));

                let _ = DestroyWindow(hwnd);
            })
            .join()
            .expect("pump test thread panicked");
        }
    }

    /// Real Edge WebView2 end-to-end persistence gate (isolated in `%TEMP%`, never touches
    /// `%APPDATA%\AetherBrowser`). Run explicitly with:
    /// `cargo test -p aether-app live_shared_tab_env_persists_cookies -- --ignored --nocapture`
    #[cfg(target_os = "windows")]
    #[test]
    #[ignore]
    fn live_shared_tab_env_persists_cookies_across_restart_and_tunnel_switch() {
        use super::DEFAULT_ENV_SHUTDOWN_TIMEOUT;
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

        fn wait_nav(awv: &super::AetherWebView, url: &str) {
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

        fn eval_sync(awv: &super::AetherWebView, js: &str) -> String {
            let res = Arc::new(Mutex::new(None::<String>));
            let res_cb = Arc::clone(&res);
            awv.evaluate_script_with_callback(js, move |s| {
                *res_cb.lock().unwrap() = Some(s);
            })
            .expect("eval");
            pump_until(Duration::from_secs(5), || res.lock().unwrap().is_some());
            let out = res.lock().unwrap().clone().unwrap_or_default();
            out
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

        let root =
            std::env::temp_dir().join(format!("aether-persist-e2e-{}", uuid::Uuid::new_v4()));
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
                    let res =
                        resolve_com_completion(error_code, controller, WinError::from(E_POINTER));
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

    #[cfg(target_os = "windows")]
    #[test]
    #[ignore]
    fn live_tunnel_switch_with_chrome_webview_does_not_deadlock() {
        use super::DEFAULT_ENV_SHUTDOWN_TIMEOUT;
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
        assert!(mgr.has_direct_env());
        assert_eq!(mgr.live_direct_controller_count(), 1);

        let t_direct = mgr
            .create_tab_webview(host, TabWebViewSpec::new("t-direct", "ws-default"))
            .expect("create direct tab");
        assert_eq!(mgr.live_direct_controller_count(), 2);

        // Close the direct tab while chrome_webview stays open on direct_env
        t_direct.close();
        drop(t_direct);
        assert_eq!(mgr.live_direct_controller_count(), 1);

        // Reconciling Direct -> Tunneled must NOT drop direct_env while chrome_webview is live
        assert!(!mgr.shutdown_direct_env_and_wait(DEFAULT_ENV_SHUTDOWN_TIMEOUT));
        assert!(mgr.has_direct_env());

        // Creating a tunneled tab must succeed without deadlocking
        let mut tun_spec = TabWebViewSpec::new("t-tunneled", "ws-default");
        tun_spec.use_tunneled_env = true;
        tun_spec.proxy_port = proxy_port;
        let t_tun = mgr
            .create_tab_webview(host, tun_spec)
            .expect("create tunneled tab while chrome_webview is live");
        assert!(t_tun.is_tunneled());
        assert!(mgr.has_tunneled_env());
        assert!(mgr.has_direct_env());
        assert_eq!(mgr.live_tunneled_controller_count(), 1);

        // Switch back Tunneled -> Direct
        t_tun.close();
        drop(t_tun);
        assert!(mgr.shutdown_tunneled_env_and_wait(DEFAULT_ENV_SHUTDOWN_TIMEOUT));
        assert!(!mgr.has_tunneled_env());
        assert!(mgr.has_direct_env());

        let t_direct_2 = mgr
            .create_tab_webview(host, TabWebViewSpec::new("t-direct-2", "ws-default"))
            .expect("recreate direct tab on preserved direct_env");
        assert!(!t_direct_2.is_tunneled());
        t_direct_2.close();
        drop(t_direct_2);

        chrome_wv.close();
        drop(chrome_wv);
        assert_eq!(mgr.live_direct_controller_count(), 0);
        mgr.shutdown_all_and_wait(Duration::from_millis(2500));
        drop(listener);
    }
}
