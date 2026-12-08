//! Win32 frameless resize borders (`WM_NCHITTEST` + `HTMAXBUTTON`), `WM_MOVING`/`WM_EXITSIZEMOVE`
//! single-tab drag subclassing, and `ReleaseCapture + SendMessageW(WM_NCLBUTTONDOWN)` native drag.

use crate::browser;
use crate::window_manager::WindowManagerState;
use std::cell::RefCell;
#[cfg(target_os = "windows")]
use std::collections::HashSet;
use std::rc::Rc;
use tao::window::Window;
use wry::WebView;

thread_local! {
    static ACTIVE_WIN_MGR: RefCell<Option<Rc<RefCell<WindowManagerState>>>> = const { RefCell::new(None) };
    #[cfg(target_os = "windows")]
    static FULLSCREEN_HWNDS: RefCell<HashSet<isize>> = RefCell::new(HashSet::new());
}

/// Returns `true` when `WM_NCCALCSIZE` (`wparam != 0`) should return `0` directly for a
/// borderless fullscreen window so `tao`'s maximized `rcWork` clamp cannot shrink the client rect.
pub fn should_bypass_nccalcsize_for_fullscreen(wparam_nonzero: bool, is_fullscreen: bool) -> bool {
    wparam_nonzero && is_fullscreen
}

pub fn register_active_window_manager(mgr: Rc<RefCell<WindowManagerState>>) {
    ACTIVE_WIN_MGR.with(|slot| {
        *slot.borrow_mut() = Some(mgr);
    });
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use tao::dpi::PhysicalPosition;
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, ScreenToClient, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetWindow, IsZoomed, PostMessageW, SetWindowPos, GW_CHILD, HTBOTTOM,
        HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTLEFT, HTMAXBUTTON, HTRIGHT, HTTOP, HTTOPLEFT,
        HTTOPRIGHT, HTTRANSPARENT, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_NOZORDER, WM_EXITSIZEMOVE, WM_MOVING, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST,
        WM_NCLBUTTONDOWN,
    };

    const PARENT_SUBCLASS_ID: usize = 0xAE74_0001;
    const CHILD_SUBCLASS_ID: usize = 0xAE74_0002;

    fn lparam_screen_pt(lparam: LPARAM) -> (i32, i32) {
        let raw = lparam.0 as u32;
        (
            (raw & 0xFFFF) as i16 as i32,
            ((raw >> 16) & 0xFFFF) as i16 as i32,
        )
    }

    fn hit_test_frameless(hwnd: HWND, sx: i32, sy: i32, allow_max_button: bool) -> Option<isize> {
        unsafe {
            if IsZoomed(hwnd).as_bool() {
                return None;
            }
            let mut pt = POINT { x: sx, y: sy };
            if !ScreenToClient(hwnd, &mut pt).as_bool() {
                return None;
            }
            let mut rc = RECT::default();
            if GetClientRect(hwnd, &mut rc).is_err() {
                return None;
            }
            let dpi = GetDpiForWindow(hwnd);
            let scale = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
            let border = (6.0 * scale).round().max(4.0) as i32;

            let left = pt.x < border;
            let right = pt.x >= rc.right - border;
            let top = pt.y < border;
            let bottom = pt.y >= rc.bottom - border;

            let hit = match (left, right, top, bottom) {
                (true, _, true, _) => Some(HTTOPLEFT as isize),
                (_, true, true, _) => Some(HTTOPRIGHT as isize),
                (true, _, _, true) => Some(HTBOTTOMLEFT as isize),
                (_, true, _, true) => Some(HTBOTTOMRIGHT as isize),
                (true, _, _, _) => Some(HTLEFT as isize),
                (_, true, _, _) => Some(HTRIGHT as isize),
                (_, _, true, _) => Some(HTTOP as isize),
                (_, _, _, true) => Some(HTBOTTOM as isize),
                _ => None,
            };
            if hit.is_some() {
                return hit;
            }
            if allow_max_button {
                let btn_w = (44.0 * scale).round() as i32;
                let title_h = (36.0 * scale).round() as i32;
                if pt.y >= border
                    && pt.y < title_h
                    && pt.x >= rc.right - btn_w * 2
                    && pt.x < rc.right - btn_w
                {
                    return Some(HTMAXBUTTON as isize);
                }
            }
            None
        }
    }

    fn is_hwnd_fullscreen(raw_hwnd: isize) -> bool {
        FULLSCREEN_HWNDS.with(|set| set.borrow().contains(&raw_hwnd))
    }

    pub fn set_window_fullscreen_flag(window: &Window, fullscreen: bool) {
        let raw = window.hwnd();
        FULLSCREEN_HWNDS.with(|set| {
            let mut guard = set.borrow_mut();
            if fullscreen {
                guard.insert(raw);
            } else {
                guard.remove(&raw);
            }
        });
    }

    pub fn sync_borderless_fullscreen_bounds(window: &Window) {
        unsafe {
            let hwnd = HWND(window.hwnd() as *mut _);
            let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                let rc = mi.rcMonitor;
                let w = (rc.right - rc.left).max(1);
                let h = (rc.bottom - rc.top).max(1);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    rc.left,
                    rc.top,
                    w,
                    h,
                    SWP_NOZORDER | SWP_FRAMECHANGED,
                );
            }
        }
    }

    pub fn refresh_window_frame_after_fullscreen_exit(window: &Window) {
        unsafe {
            let hwnd = HWND(window.hwnd() as *mut _);
            if IsZoomed(hwnd).as_bool() {
                let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    let rc = mi.rcWork;
                    let w = (rc.right - rc.left).max(1);
                    let h = (rc.bottom - rc.top).max(1);
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        rc.left,
                        rc.top,
                        w,
                        h,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                    return;
                }
            }
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }

    fn window_hit_test_flags(raw_hwnd: isize) -> (bool, bool) {
        if is_hwnd_fullscreen(raw_hwnd) {
            return (true, false);
        }
        ACTIVE_WIN_MGR.with(|slot| {
            let Some(ref arc) = *slot.borrow() else {
                return (false, false);
            };
            let Ok(mgr) = arc.try_borrow() else {
                return (false, false);
            };
            for bw in mgr.windows.values() {
                if bw.window.hwnd() == raw_hwnd {
                    let fs = bw.engine.f11_fullscreen
                        || bw.engine.html_fullscreen
                        || bw.window.fullscreen().is_some();
                    let allow_max = !fs
                        && !bw.engine.overlay_visible
                        && !bw.engine.overlay_interactive
                        && !bw.window.is_maximized()
                        && bw.engine.insets.top >= 36;
                    return (fs, allow_max);
                }
            }
            (false, false)
        })
    }

    unsafe extern "system" fn parent_subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        uid_subclass: usize,
        _ref_data: usize,
    ) -> LRESULT {
        match msg {
            WM_NCCALCSIZE => {
                if super::should_bypass_nccalcsize_for_fullscreen(
                    wparam.0 != 0,
                    is_hwnd_fullscreen(hwnd.0 as isize),
                ) {
                    return LRESULT(0);
                }
            }
            WM_NCHITTEST => {
                let (sx, sy) = lparam_screen_pt(lparam);
                let (fs, allow_max) = window_hit_test_flags(hwnd.0 as isize);
                if !fs {
                    if let Some(hit) = hit_test_frameless(hwnd, sx, sy, allow_max) {
                        return LRESULT(hit);
                    }
                }
            }
            WM_MOVING => {
                let raw_hwnd = hwnd.0 as isize;
                ACTIVE_WIN_MGR.with(|slot| {
                    if let Some(ref arc) = *slot.borrow() {
                        if let Ok(mut mgr) = arc.try_borrow_mut() {
                            if let Some((source_wid, _)) = mgr.active_single_tab_drag.clone() {
                                if let Some((cx, cy)) = browser::get_cursor_screen_pos() {
                                    let target = mgr.find_redock_target_window(source_wid, cx, cy);
                                    mgr.update_drop_preview(target);
                                }
                            }
                            if let Some(bw) = mgr.windows.values().find(|bw| bw.window.hwnd() == raw_hwnd) {
                                bw.engine.notify_visible_webviews_moved();
                            }
                        }
                    }
                });
            }
            WM_EXITSIZEMOVE => {
                ACTIVE_WIN_MGR.with(|slot| {
                    if let Some(ref arc) = *slot.borrow() {
                        if let Ok(mut mgr) = arc.try_borrow_mut() {
                            if let Some((source_wid, tab_id)) = mgr.active_single_tab_drag.take() {
                                mgr.complete_single_tab_drop(source_wid, &tab_id);
                            }
                        }
                    }
                });
            }
            WM_NCDESTROY => {
                FULLSCREEN_HWNDS.with(|set| {
                    set.borrow_mut().remove(&(hwnd.0 as isize));
                });
                let _ = RemoveWindowSubclass(hwnd, Some(parent_subclass_proc), uid_subclass);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    unsafe extern "system" fn child_subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        uid_subclass: usize,
        ref_data: usize,
    ) -> LRESULT {
        match msg {
            WM_NCCALCSIZE => {
                if super::should_bypass_nccalcsize_for_fullscreen(
                    wparam.0 != 0,
                    is_hwnd_fullscreen(hwnd.0 as isize),
                ) {
                    return LRESULT(0);
                }
            }
            WM_NCHITTEST => {
                let parent = HWND(ref_data as *mut _);
                let (sx, sy) = lparam_screen_pt(lparam);
                let (fs, allow_max) = window_hit_test_flags(ref_data as isize);
                if !fs && hit_test_frameless(parent, sx, sy, allow_max).is_some() {
                    return LRESULT(HTTRANSPARENT as isize);
                }
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(child_subclass_proc), uid_subclass);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    pub fn install_frameless_subclasses(window: &Window) {
        unsafe {
            let parent_raw = window.hwnd();
            let parent = HWND(parent_raw as *mut _);
            let _ = SetWindowSubclass(parent, Some(parent_subclass_proc), PARENT_SUBCLASS_ID, 0);
            if let Ok(child) = GetWindow(parent, GW_CHILD) {
                if !child.is_invalid() {
                    let _ = SetWindowSubclass(
                        child,
                        Some(child_subclass_proc),
                        CHILD_SUBCLASS_ID,
                        parent_raw as usize,
                    );
                }
            }
        }
    }

    pub fn subclass_tab_webview_child(webview: &WebView, parent_window: &Window) {
        use wry::WebViewExtWindows;
        unsafe {
            let mut child = HWND::default();
            if webview.controller().ParentWindow(&mut child).is_ok() && !child.is_invalid() {
                let _ = SetWindowSubclass(
                    child,
                    Some(child_subclass_proc),
                    CHILD_SUBCLASS_ID,
                    parent_window.hwnd() as usize,
                );
            }
        }
    }

    /// Initiates a native frameless titlebar drag using `ReleaseCapture` + async `PostMessageW(WM_NCLBUTTONDOWN)`
    /// so `mgr_rc` borrow drops before Windows enters its modal move loop (keeping `WM_MOVING`/`WM_EXITSIZEMOVE` live).
    pub fn start_native_window_drag(window: &Window) {
        let (cx, cy) = browser::get_cursor_screen_pos().unwrap_or((0, 0));
        if window.is_maximized() {
            let ratio = match (window.outer_position(), Ok::<_, ()>(window.outer_size())) {
                (Ok(pos), Ok(size)) if size.width > 0 => {
                    ((cx - pos.x) as f64 / size.width as f64).clamp(0.15, 0.85)
                }
                _ => 0.5,
            };
            window.set_maximized(false);
            let restored = window.outer_size();
            let target_w = restored.width.max(400) as i32;
            let (wx, wy, ww, _wh, _scale) =
                browser::get_monitor_work_area(window).unwrap_or((0, 0, 1920, 1080, 1.0));
            let max_x = (wx + ww as i32 - target_w).max(wx);
            let new_x = (cx - (target_w as f64 * ratio).round() as i32).clamp(wx, max_x);
            let new_y = (cy - 18).max(wy);
            window.set_outer_position(PhysicalPosition::new(new_x, new_y));
        }
        unsafe {
            let hwnd = HWND(window.hwnd() as *mut _);
            let _ = ReleaseCapture();
            let packed = ((cx as i16 as u16 as u32) | ((cy as i16 as u16 as u32) << 16)) as isize;
            let _ = PostMessageW(
                Some(hwnd),
                WM_NCLBUTTONDOWN,
                WPARAM(HTCAPTION as usize),
                LPARAM(packed),
            );
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;
    pub fn install_frameless_subclasses(_window: &Window) {}
    pub fn subclass_tab_webview_child(_webview: &WebView, _parent_window: &Window) {}
    pub fn set_window_fullscreen_flag(_window: &Window, _fullscreen: bool) {}
    pub fn sync_borderless_fullscreen_bounds(_window: &Window) {}
    pub fn refresh_window_frame_after_fullscreen_exit(_window: &Window) {}
    pub fn start_native_window_drag(window: &Window) {
        let _ = window.drag_window();
    }
}

pub use imp::{
    install_frameless_subclasses, refresh_window_frame_after_fullscreen_exit,
    set_window_fullscreen_flag, start_native_window_drag, subclass_tab_webview_child,
    sync_borderless_fullscreen_bounds,
};

#[cfg(test)]
mod tests {
    use super::should_bypass_nccalcsize_for_fullscreen;

    #[test]
    fn bypasses_nccalcsize_only_for_valid_rect_calc_in_fullscreen() {
        assert!(should_bypass_nccalcsize_for_fullscreen(true, true));
        assert!(!should_bypass_nccalcsize_for_fullscreen(false, true));
        assert!(!should_bypass_nccalcsize_for_fullscreen(true, false));
        assert!(!should_bypass_nccalcsize_for_fullscreen(false, false));
    }
}
