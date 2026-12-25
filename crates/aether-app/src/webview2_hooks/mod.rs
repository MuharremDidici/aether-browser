//! Native Windows WebView2 COM hooks facade for Aether Browser v2.

pub mod accelerators;
pub mod capture;
pub mod cdp;
pub mod context_menu;
pub mod cutouts;
pub mod downloads;
pub mod env_manager;
pub mod extensions;
pub mod ipc_bridge;
pub mod navigation_gate;
pub mod permissions;
pub mod process_info;
pub mod resource_filter;
pub mod security_cert;
pub mod tab_hooks;
pub mod theme_eco;

/// Abstraction over [`AetherWebView`] (used for both the Chrome UI and shared-environment
/// tab WebViews) so all `webview2_hooks` operate uniformly.
#[cfg(target_os = "windows")]
pub trait AsWebViewRef {
    fn wv_controller(
        &self,
    ) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller>;

    fn wv_eval(&self, js: &str) -> Result<(), String>;

    fn wv_core(&self) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2> {
        let ctrl = self.wv_controller()?;
        // SAFETY: Queries the live `ICoreWebView2` from its owning `ICoreWebView2Controller` on the UI STA thread.
        unsafe { ctrl.CoreWebView2().ok() }
    }

    fn wv_hwnd(&self) -> Option<windows::Win32::Foundation::HWND> {
        let ctrl = self.wv_controller()?;
        let mut hwnd = windows::Win32::Foundation::HWND::default();
        // SAFETY: Queries the container Win32 HWND of a live `ICoreWebView2Controller` on the UI STA thread.
        unsafe {
            if ctrl.ParentWindow(&mut hwnd).is_ok() && !hwnd.is_invalid() {
                Some(hwnd)
            } else {
                None
            }
        }
    }

    fn wv_on_reparented(&self, _new_parent: windows::Win32::Foundation::HWND) {}

    fn wv_close(&self) {
        if let Some(ctrl) = self.wv_controller() {
            // SAFETY: Closes a live `ICoreWebView2Controller` on the UI STA thread.
            unsafe {
                let _ = ctrl.Close();
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub trait AsWebViewRef {
    fn wv_eval(&self, js: &str) -> Result<(), String>;
    fn wv_close(&self) {}
}

#[cfg(target_os = "windows")]
impl AsWebViewRef for env_manager::AetherWebView {
    fn wv_controller(
        &self,
    ) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller> {
        if self.is_closed() {
            None
        } else {
            Some(self.controller())
        }
    }

    fn wv_eval(&self, js: &str) -> Result<(), String> {
        self.evaluate_script(js)
    }

    fn wv_core(&self) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2> {
        if self.is_closed() {
            None
        } else {
            Some(self.core_webview2().clone())
        }
    }

    fn wv_hwnd(&self) -> Option<windows::Win32::Foundation::HWND> {
        if self.is_closed() {
            None
        } else {
            Some(self.hwnd())
        }
    }

    fn wv_on_reparented(&self, new_parent: windows::Win32::Foundation::HWND) {
        self.note_reparented(new_parent);
    }

    fn wv_close(&self) {
        self.close();
    }
}

#[cfg(not(target_os = "windows"))]
impl AsWebViewRef for env_manager::AetherWebView {
    fn wv_eval(&self, js: &str) -> Result<(), String> {
        self.evaluate_script(js)
    }

    fn wv_close(&self) {
        self.close();
    }
}

impl<T: AsWebViewRef + ?Sized> AsWebViewRef for &T {
    #[cfg(target_os = "windows")]
    fn wv_controller(
        &self,
    ) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller> {
        (**self).wv_controller()
    }
    fn wv_eval(&self, js: &str) -> Result<(), String> {
        (**self).wv_eval(js)
    }
    #[cfg(target_os = "windows")]
    fn wv_core(&self) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2> {
        (**self).wv_core()
    }
    #[cfg(target_os = "windows")]
    fn wv_hwnd(&self) -> Option<windows::Win32::Foundation::HWND> {
        (**self).wv_hwnd()
    }
    #[cfg(target_os = "windows")]
    fn wv_on_reparented(&self, new_parent: windows::Win32::Foundation::HWND) {
        (**self).wv_on_reparented(new_parent)
    }
    fn wv_close(&self) {
        (**self).wv_close()
    }
}

impl<T: AsWebViewRef + ?Sized> AsWebViewRef for Box<T> {
    #[cfg(target_os = "windows")]
    fn wv_controller(
        &self,
    ) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller> {
        (**self).wv_controller()
    }
    fn wv_eval(&self, js: &str) -> Result<(), String> {
        (**self).wv_eval(js)
    }
    #[cfg(target_os = "windows")]
    fn wv_core(&self) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2> {
        (**self).wv_core()
    }
    #[cfg(target_os = "windows")]
    fn wv_hwnd(&self) -> Option<windows::Win32::Foundation::HWND> {
        (**self).wv_hwnd()
    }
    #[cfg(target_os = "windows")]
    fn wv_on_reparented(&self, new_parent: windows::Win32::Foundation::HWND) {
        (**self).wv_on_reparented(new_parent)
    }
    fn wv_close(&self) {
        (**self).wv_close()
    }
}

impl<T: AsWebViewRef + ?Sized> AsWebViewRef for std::rc::Rc<T> {
    #[cfg(target_os = "windows")]
    fn wv_controller(
        &self,
    ) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller> {
        (**self).wv_controller()
    }
    fn wv_eval(&self, js: &str) -> Result<(), String> {
        (**self).wv_eval(js)
    }
    #[cfg(target_os = "windows")]
    fn wv_core(&self) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2> {
        (**self).wv_core()
    }
    #[cfg(target_os = "windows")]
    fn wv_hwnd(&self) -> Option<windows::Win32::Foundation::HWND> {
        (**self).wv_hwnd()
    }
    #[cfg(target_os = "windows")]
    fn wv_on_reparented(&self, new_parent: windows::Win32::Foundation::HWND) {
        (**self).wv_on_reparented(new_parent)
    }
    fn wv_close(&self) {
        (**self).wv_close()
    }
}

impl<T: AsWebViewRef + ?Sized> AsWebViewRef for std::sync::Arc<T> {
    #[cfg(target_os = "windows")]
    fn wv_controller(
        &self,
    ) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller> {
        (**self).wv_controller()
    }
    fn wv_eval(&self, js: &str) -> Result<(), String> {
        (**self).wv_eval(js)
    }
    #[cfg(target_os = "windows")]
    fn wv_core(&self) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2> {
        (**self).wv_core()
    }
    #[cfg(target_os = "windows")]
    fn wv_hwnd(&self) -> Option<windows::Win32::Foundation::HWND> {
        (**self).wv_hwnd()
    }
    #[cfg(target_os = "windows")]
    fn wv_on_reparented(&self, new_parent: windows::Win32::Foundation::HWND) {
        (**self).wv_on_reparented(new_parent)
    }
    fn wv_close(&self) {
        (**self).wv_close()
    }
}

pub use accelerators::{register_tab_window_id, set_shortcut_recording, ShortcutMap};
pub use capture::capture_tab_preview_png;
pub use cdp::{
    apply_network_throttle_cdp, apply_translated_chunk, clear_origin_storage_cdp,
    clear_origin_storage_cdp_with_done, extract_page_segments_async, extract_reader_content_async,
    extract_translatable_nodes_async, extract_work_dom_async, find_in_page, parse_png_dimensions,
    print_to_pdf_async, restore_page_translation, set_page_translate_mode, stop_find,
    PageTranslateApplyItem, PageTranslateExtractPayload, PageTranslateSegment, WorkExtractedLink,
};
pub use cutouts::{
    apply_webview_cutouts, invalidate_webview_region_cache, notify_parent_position_changed,
    reparent_tab_webview, send_webview_to_bottom, set_tab_webview_bounds_and_cutouts_sync,
    sync_webview_to_client_rect, OverlayCutoutRect,
};
pub use downloads::{
    cancel_all_downloads, cancel_download, complete_save_as_download, compute_file_sha256,
    pause_download, pick_folder_dialog_with_owner, resume_download, DownloadSettings,
};
pub use env_manager::{
    set_webview_transparent_background, AetherWebView, ChromeWebViewSpec, CustomSchemeConfig,
    SharedTabEnvManager, TabEnvConfig, TabWebViewSpec,
};
#[allow(unused_imports)]
pub use extensions::{
    add_browser_extension, chromium_id_from_manifest_key, extract_crx_chromium_id,
    extract_extension_archive, parse_manifest_json, remove_browser_extension,
    remove_browser_extension_matching, select_best_extension_icon, set_browser_extension_enabled,
    set_browser_extension_enabled_matching, BrowserExtensionInfo, ExtensionManifest,
};
#[allow(unused_imports)]
pub use ipc_bridge::{
    fill_credentials_in_tab, fill_credentials_in_tab_for_origin, fill_generated_password_in_tab,
    fill_generated_password_in_tab_for_origin, format_ipc_response_json, paste_text_in_tab,
    post_chrome_event, post_chrome_json, send_selection_translation_result,
    send_selection_translation_start, start_element_zapper, stop_element_zapper,
    update_selection_toolbar_locale, update_selection_toolbar_theme, write_text_to_clipboard,
};
pub use navigation_gate::{
    build_aether_error_url, complete_oauth_popup, register_tab_workspace_id,
    reset_allowed_local_file_for_tab, set_allowed_local_file_for_tab,
};
pub use permissions::{
    attach_permission_handler, cancel_pending_permissions_for_tab, resolve_pending_permission,
    PermissionsStore, ResolvedPermissionInfo,
};
pub use process_info::{
    evict_extended_cache_for_env, get_webview_env_key, get_webview_process_extended_infos,
    prune_extended_cache, ProcessExtendedInfo,
};
pub use resource_filter::refresh_tab_shield_script_with_js;
pub use security_cert::clear_server_certificate_error_actions;
pub use tab_hooks::{attach_chrome_webview_hooks, attach_tab_hooks, cleanup_tab_hooks};
#[cfg(test)]
pub use theme_eco::build_chromium_hardening_args;
pub use theme_eco::{
    apply_background_eco_throttle, apply_background_eco_throttle_for_tab, apply_user_agent_preset,
    clear_webview2_browsing_data, clear_webview2_browsing_data_granular,
    clear_webview2_browsing_data_granular_with_done, control_tab_media_async, resume_webview,
    set_memory_usage_target_low, set_preferred_color_scheme, set_webview_muted, set_zoom_factor,
    suspend_webview, toggle_pip_for_tab,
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

pub fn apply_site_boost_css<W: AsWebViewRef + ?Sized>(webview: &W, css: &str) {
    let script = build_site_boost_script(css);
    let _ = webview.wv_eval(&script);
}

#[cfg(target_os = "windows")]
mod nav_controls {
    use super::AsWebViewRef;
    use std::collections::{HashMap, HashSet};
    use std::sync::{LazyLock, Mutex};
    use std::time::{Duration, Instant};
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC;
    use windows::core::{w, BOOL, HSTRING};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowTextW, GetWindowThreadProcessId, IsWindow,
        IsWindowVisible, PostMessageW, WM_CLOSE,
    };

    #[allow(dead_code)]
    #[derive(Debug, Clone)]
    struct DevToolsWindowEntry {
        is_open: bool,
        hwnd: Option<isize>,
        browser_pid: u32,
        known_before: HashSet<isize>,
        opened_at: Instant,
    }

    static DEVTOOLS_WINDOWS: LazyLock<Mutex<HashMap<usize, DevToolsWindowEntry>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));

    pub(super) fn is_devtools_window_title(title: &str) -> bool {
        title.starts_with("DevTools") || title.starts_with("Developer Tools")
    }

    fn snapshot_devtools_hwnds_for_pid(browser_pid: u32) -> HashSet<isize> {
        struct EnumCtx {
            target_pid: u32,
            found: HashSet<isize>,
        }
        /// Win32 `EnumWindows` callback inspecting visible top-level windows for DevTools matches.
        ///
        /// # Safety
        /// `lparam` must point to a valid `EnumCtx` alive for the synchronous `EnumWindows` call.
        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut EnumCtx);
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if ctx.target_pid != 0 && pid != ctx.target_pid {
                return BOOL(1);
            }
            let mut class_buf = [0u16; 64];
            let class_len = GetClassNameW(hwnd, &mut class_buf);
            if class_len <= 0 {
                return BOOL(1);
            }
            let class_name = String::from_utf16_lossy(&class_buf[..class_len as usize]);
            if class_name != "Chrome_WidgetWin_1" {
                return BOOL(1);
            }
            let mut title_buf = [0u16; 128];
            let title_len = GetWindowTextW(hwnd, &mut title_buf);
            if title_len > 0 {
                let title = String::from_utf16_lossy(&title_buf[..title_len as usize]);
                if is_devtools_window_title(&title) {
                    ctx.found.insert(hwnd.0 as isize);
                }
            }
            BOOL(1)
        }
        let mut ctx = EnumCtx {
            target_pid: browser_pid,
            found: HashSet::new(),
        };
        // SAFETY: `ctx` stays pinned on the stack for the synchronous `EnumWindows` enumeration.
        unsafe {
            let _ = EnumWindows(Some(enum_proc), LPARAM((&mut ctx as *mut EnumCtx) as isize));
        }
        ctx.found
    }

    #[allow(dead_code)]
    fn resolve_live_devtools_hwnd(core_key: usize) -> Option<HWND> {
        let (cached_hwnd, browser_pid, known_before) = {
            let guard = DEVTOOLS_WINDOWS.lock().ok()?;
            let entry = guard.get(&core_key)?;
            if !entry.is_open {
                return None;
            }
            (entry.hwnd, entry.browser_pid, entry.known_before.clone())
        };

        if let Some(raw) = cached_hwnd {
            let hwnd = HWND(raw as *mut core::ffi::c_void);
            // SAFETY: `IsWindow` safely probes whether a cached Win32 HWND is still valid.
            if unsafe { IsWindow(Some(hwnd)).as_bool() } {
                return Some(hwnd);
            }
            // User closed the DevTools window manually via its window close button.
            if let Ok(mut guard) = DEVTOOLS_WINDOWS.lock() {
                guard.remove(&core_key);
            }
            return None;
        }

        let current = snapshot_devtools_hwnds_for_pid(browser_pid);
        let claimed_by_others: HashSet<isize> = DEVTOOLS_WINDOWS
            .lock()
            .ok()
            .map(|g| {
                g.iter()
                    .filter(|(&k, _)| k != core_key)
                    .filter_map(|(_, e)| e.hwnd)
                    .collect()
            })
            .unwrap_or_default();

        let matched = current
            .into_iter()
            .find(|h| !known_before.contains(h) && !claimed_by_others.contains(h));

        if let Some(raw) = matched {
            if let Ok(mut guard) = DEVTOOLS_WINDOWS.lock() {
                if let Some(entry) = guard.get_mut(&core_key) {
                    entry.hwnd = Some(raw);
                }
            }
            return Some(HWND(raw as *mut core::ffi::c_void));
        }

        // If >1.5s elapsed since opening and still no DevTools HWND exists, user closed it.
        if let Ok(mut guard) = DEVTOOLS_WINDOWS.lock() {
            if let Some(entry) = guard.get(&core_key) {
                if entry.opened_at.elapsed() > Duration::from_millis(1500) {
                    guard.remove(&core_key);
                }
            }
        }
        None
    }

    pub fn is_webview_focused<W: AsWebViewRef + ?Sized>(webview: &W) -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
        use windows::Win32::UI::WindowsAndMessaging::IsChild;
        // SAFETY: Queries thread focus HWND and checks Win32 parent-child relationship on the UI thread.
        unsafe {
            let focused = GetFocus();
            if focused.is_invalid() {
                return false;
            }
            if let Some(hwnd) = webview.wv_hwnd() {
                hwnd == focused || IsChild(hwnd, focused).as_bool()
            } else {
                false
            }
        }
    }

    pub fn focus_webview<W: AsWebViewRef + ?Sized>(webview: &W) {
        if is_webview_focused(webview) {
            return;
        }
        if let Some(ctrl) = webview.wv_controller() {
            // SAFETY: Moves keyboard focus into a live `ICoreWebView2Controller` on the UI STA thread.
            unsafe {
                let _ = ctrl.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            }
        }
    }

    /// Returns `true` if DevTools is currently tracked as open for `webview` (verifying any
    /// resolved DevTools HWND is still a live window).
    #[allow(dead_code)]
    pub fn is_devtools_open<W: AsWebViewRef + ?Sized>(webview: &W) -> bool {
        let Some(core) = webview.wv_core() else {
            return false;
        };
        let core_key = windows::core::Interface::as_raw(&core) as usize;
        if resolve_live_devtools_hwnd(core_key).is_some() {
            return true;
        }
        DEVTOOLS_WINDOWS
            .lock()
            .ok()
            .and_then(|g| g.get(&core_key).map(|e| e.is_open))
            .unwrap_or(false)
    }

    pub fn open_devtools<W: AsWebViewRef + ?Sized>(webview: &W) {
        let Some(core) = webview.wv_core() else {
            return;
        };
        let core_key = windows::core::Interface::as_raw(&core) as usize;
        let mut browser_pid = 0u32;
        // SAFETY: Queries browser process PID from a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            let _ = core.BrowserProcessId(&mut browser_pid);
        }
        let known_before = snapshot_devtools_hwnds_for_pid(browser_pid);
        // SAFETY: Opens the DevTools window for a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            if core.OpenDevToolsWindow().is_ok() {
                if let Ok(mut guard) = DEVTOOLS_WINDOWS.lock() {
                    guard.insert(
                        core_key,
                        DevToolsWindowEntry {
                            is_open: true,
                            hwnd: None,
                            browser_pid,
                            known_before,
                            opened_at: Instant::now(),
                        },
                    );
                }
            }
        }
    }

    /// Closes an open DevTools window for `webview` via Win32 `WM_CLOSE` (with
    /// `SetAreDevToolsEnabled(false/true)` fallback if the DevTools HWND is not enumerable).
    #[allow(dead_code)]
    pub fn close_devtools<W: AsWebViewRef + ?Sized>(webview: &W) -> bool {
        let Some(core) = webview.wv_core() else {
            return false;
        };
        let core_key = windows::core::Interface::as_raw(&core) as usize;
        let hwnd_opt = resolve_live_devtools_hwnd(core_key);
        let was_tracked_open = DEVTOOLS_WINDOWS
            .lock()
            .ok()
            .and_then(|mut g| g.remove(&core_key))
            .is_some_and(|e| e.is_open);

        if let Some(hwnd) = hwnd_opt {
            // SAFETY: Posts a non-blocking `WM_CLOSE` to a verified live DevTools HWND.
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return true;
        }
        if was_tracked_open {
            // SAFETY: Toggles DevTools settings on a live `ICoreWebView2` to close any untrackable DevTools window.
            unsafe {
                if let Ok(settings) = core.Settings() {
                    let mut enabled = BOOL(0);
                    if settings.AreDevToolsEnabled(&mut enabled).is_ok() && enabled.as_bool() {
                        let _ = settings.SetAreDevToolsEnabled(false);
                        let _ = settings.SetAreDevToolsEnabled(true);
                    }
                }
            }
            return true;
        }
        false
    }

    /// Toggles DevTools open/closed for `webview` (used by `F12` / `Ctrl+Shift+I`).
    /// Returns `true` if DevTools is now open, `false` if closed.
    pub fn toggle_devtools<W: AsWebViewRef + ?Sized>(webview: &W) -> bool {
        if is_devtools_open(webview) {
            close_devtools(webview);
            false
        } else {
            open_devtools(webview);
            true
        }
    }

    pub fn go_back<W: AsWebViewRef + ?Sized>(webview: &W) -> bool {
        // SAFETY: Queries and triggers history back navigation on a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            if let Some(core) = webview.wv_core() {
                let mut can = windows::core::BOOL(0);
                return core.CanGoBack(&mut can).is_ok() && can.as_bool() && core.GoBack().is_ok();
            }
        }
        false
    }

    pub fn go_forward<W: AsWebViewRef + ?Sized>(webview: &W) -> bool {
        // SAFETY: Queries and triggers history forward navigation on a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            if let Some(core) = webview.wv_core() {
                let mut can = windows::core::BOOL(0);
                return core.CanGoForward(&mut can).is_ok()
                    && can.as_bool()
                    && core.GoForward().is_ok();
            }
        }
        false
    }

    pub fn close_webview<W: AsWebViewRef + ?Sized>(webview: &W) {
        if let Some(core) = webview.wv_core() {
            let core_key = windows::core::Interface::as_raw(&core) as usize;
            if let Ok(mut guard) = DEVTOOLS_WINDOWS.lock() {
                guard.remove(&core_key);
            }
        }
        webview.wv_close();
    }

    pub fn reload<W: AsWebViewRef + ?Sized>(webview: &W, ignore_cache: bool) {
        // SAFETY: Invokes `Reload` or CDP `Page.reload` on a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            if let Some(core) = webview.wv_core() {
                if ignore_cache {
                    let params = HSTRING::from(r#"{"ignoreCache":true}"#);
                    let _ = core.CallDevToolsProtocolMethod(w!("Page.reload"), &params, None);
                } else {
                    let _ = core.Reload();
                }
            }
        }
    }

    pub fn stop<W: AsWebViewRef + ?Sized>(webview: &W) {
        // SAFETY: Stops active navigation on a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            if let Some(core) = webview.wv_core() {
                let _ = core.Stop();
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
#[allow(dead_code)]
mod nav_controls {
    use super::AsWebViewRef;

    pub fn is_webview_focused<W: AsWebViewRef + ?Sized>(_webview: &W) -> bool {
        false
    }
    pub fn focus_webview<W: AsWebViewRef + ?Sized>(_webview: &W) {}
    pub fn is_devtools_open<W: AsWebViewRef + ?Sized>(_webview: &W) -> bool {
        false
    }
    pub fn open_devtools<W: AsWebViewRef + ?Sized>(_webview: &W) {}
    pub fn close_devtools<W: AsWebViewRef + ?Sized>(_webview: &W) -> bool {
        false
    }
    pub fn toggle_devtools<W: AsWebViewRef + ?Sized>(_webview: &W) -> bool {
        false
    }
    pub fn go_back<W: AsWebViewRef + ?Sized>(_webview: &W) -> bool {
        false
    }
    pub fn go_forward<W: AsWebViewRef + ?Sized>(_webview: &W) -> bool {
        false
    }
    pub fn close_webview<W: AsWebViewRef + ?Sized>(webview: &W) {
        webview.wv_close();
    }
    pub fn reload<W: AsWebViewRef + ?Sized>(_webview: &W, _ignore_cache: bool) {}
    pub fn stop<W: AsWebViewRef + ?Sized>(_webview: &W) {}
}

pub use nav_controls::{
    close_webview, focus_webview, go_back, go_forward, is_webview_focused, open_devtools, reload,
    stop, toggle_devtools,
};

#[cfg(test)]
mod tests {
    use super::downloads::inspect_download_safety;
    use super::format_ipc_response_json;
    use super::ipc_bridge::format_ipc_event_json;
    use super::navigation_gate::is_trusted_oauth_popup_url;
    use super::resource_filter::is_heavy_media_request;
    use super::security_cert::{
        decode_pem_der_bytes, map_web_error_status_code, parse_cdp_visible_security_state,
        should_suppress_error_page_for_http_response,
    };
    use super::tab_hooks::map_process_failed_kind_raw;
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

    #[test]
    fn as_webview_ref_trait_works_across_smart_pointers_and_devtools_titles_match() {
        use super::{apply_site_boost_css, close_webview, AsWebViewRef};
        use std::rc::Rc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};

        struct MockWebView {
            evals: Mutex<Vec<String>>,
            closed: AtomicBool,
        }
        impl MockWebView {
            fn new() -> Self {
                Self {
                    evals: Mutex::new(Vec::new()),
                    closed: AtomicBool::new(false),
                }
            }
        }
        impl AsWebViewRef for MockWebView {
            #[cfg(target_os = "windows")]
            fn wv_controller(
                &self,
            ) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller>
            {
                None
            }
            fn wv_eval(&self, js: &str) -> Result<(), String> {
                self.evals.lock().unwrap().push(js.to_string());
                Ok(())
            }
            fn wv_close(&self) {
                self.closed.store(true, Ordering::Relaxed);
            }
        }

        let direct = MockWebView::new();
        apply_site_boost_css(&direct, "body { color: red; }");
        assert_eq!(direct.evals.lock().unwrap().len(), 1);
        close_webview(&direct);
        assert!(direct.closed.load(Ordering::Relaxed));

        let rc = Rc::new(MockWebView::new());
        apply_site_boost_css(&rc, "a { opacity: 1; }");
        assert_eq!(rc.evals.lock().unwrap().len(), 1);

        let boxed = Box::new(MockWebView::new());
        close_webview(&boxed);
        assert!(boxed.closed.load(Ordering::Relaxed));

        let arc = Arc::new(MockWebView::new());
        close_webview(&arc);
        assert!(arc.closed.load(Ordering::Relaxed));

        #[cfg(target_os = "windows")]
        {
            use super::nav_controls::is_devtools_window_title;
            assert!(is_devtools_window_title("DevTools - https://example.com/"));
            assert!(is_devtools_window_title("Developer Tools"));
            assert!(!is_devtools_window_title("Aether Browser"));
        }
    }
}
