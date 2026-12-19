//! Win32 container HWND creation, [`AetherWebView`] wrapper, and controller transparency helpers.

use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Once};
use webview2_com::ExecuteScriptCompletedHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2Controller, ICoreWebView2Controller2, ICoreWebView2Environment,
    COREWEBVIEW2_COLOR,
};
use windows::core::{w, Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindow, RegisterClassExW, SetParent,
    SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, GW_CHILD, HCURSOR, HICON, HWND_BOTTOM,
    HWND_TOP, SWP_ASYNCWINDOWPOS, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
    SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOW, WINDOW_EX_STYLE, WNDCLASSEXW, WS_CHILD,
    WS_CLIPCHILDREN, WS_VISIBLE,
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

pub(super) fn create_tab_container_hwnd(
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

pub(super) struct ControllerCounterGuard {
    counter: Arc<AtomicUsize>,
    released: Cell<bool>,
}

impl ControllerCounterGuard {
    pub(super) fn acquire(counter: &Arc<AtomicUsize>) -> Self {
        counter.fetch_add(1, Ordering::AcqRel);
        Self {
            counter: Arc::clone(counter),
            released: Cell::new(false),
        }
    }

    pub(super) fn release(&self) {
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
    pub(super) parent: Cell<HWND>,
    pub(super) hwnd: HWND,
    pub(super) controller: ICoreWebView2Controller,
    pub(super) webview: ICoreWebView2,
    pub(super) env: ICoreWebView2Environment,
    pub(super) profile_name: String,
    pub(super) is_private: bool,
    pub(super) is_tunneled: bool,
    pub(super) closed: Cell<bool>,
    pub(super) controller_guard: ControllerCounterGuard,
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

    pub fn load_url(&self, url: &str) -> Result<(), String> {
        let h = HSTRING::from(url);
        // SAFETY: Navigates a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            self.webview
                .Navigate(&h)
                .map_err(|e| format!("Navigate failed: {e}"))
        }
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
            SetParent(self.hwnd, Some(new_parent)).map_err(|e| format!("SetParent failed: {e}"))?;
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
pub(super) fn set_controller_transparent_background(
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
