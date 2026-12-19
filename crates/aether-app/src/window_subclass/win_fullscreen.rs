use super::geometry::{strip_fullscreen_window_style, FullscreenMonitorRect};
use super::state::{FullscreenWindowRecord, FULLSCREEN_STATE};
use crate::compositor;
use std::cell::RefCell;
use tao::platform::windows::WindowExtWindows;
use tao::window::Window;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{ITaskbarList2, TaskbarList};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongW, IsZoomed, SetWindowLongW, SetWindowPos, GWL_STYLE, HWND_TOP, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, WS_MAXIMIZE,
    WS_MAXIMIZEBOX, WS_THICKFRAME,
};

fn query_monitor_rect_from_hmonitor(hmon: HMONITOR) -> Option<FullscreenMonitorRect> {
    // SAFETY: `mi` is stack-allocated with `cbSize` set to `size_of::<MONITORINFO>()`;
    // `GetMonitorInfoW` handles invalid `HMONITOR` handles cleanly by returning `FALSE`.
    unsafe {
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let rc = mi.rcMonitor;
            Some(FullscreenMonitorRect {
                left: rc.left,
                top: rc.top,
                right: rc.right,
                bottom: rc.bottom,
            })
        } else {
            None
        }
    }
}

fn query_monitor_rect(hwnd: HWND) -> Option<FullscreenMonitorRect> {
    // SAFETY: `MonitorFromWindow` accepts any `HWND` and returns the nearest monitor handle.
    let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    query_monitor_rect_from_hmonitor(hmon)
}

pub(super) fn query_monitor_rect_for_rect(rect: &RECT) -> Option<FullscreenMonitorRect> {
    // SAFETY: `rect` is a valid shared reference to a `RECT` for the duration of the call.
    let hmon = unsafe { MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST) };
    query_monitor_rect_from_hmonitor(hmon)
}

struct CachedTaskbarList {
    taskbar: Option<ITaskbarList2>,
    owns_com: bool,
}

impl Drop for CachedTaskbarList {
    fn drop(&mut self) {
        // Release the COM interface pointer strictly before calling `CoUninitialize`.
        self.taskbar = None;
        if self.owns_com {
            // SAFETY: Matches the successful `CoInitializeEx` call owned by this thread-local cache.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

thread_local! {
    static TASKBAR_LIST_CACHE: RefCell<Option<CachedTaskbarList>> = const { RefCell::new(None) };
}

fn mark_taskbar_fullscreen(hwnd: HWND, fullscreen: bool) {
    if hwnd.is_invalid() {
        return;
    }
    TASKBAR_LIST_CACHE.with(|slot| {
        let mut cache = slot.borrow_mut();
        if cache.is_none() {
            // SAFETY: Initializes STA COM on the UI thread (if not already initialized) and
            // lazily creates a single reusable `ITaskbarList2` instance released before `CoUninitialize`.
            let initialized = unsafe {
                let hr_init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let owns_com = hr_init.is_ok();
                match CoCreateInstance::<_, ITaskbarList2>(&TaskbarList, None, CLSCTX_ALL) {
                    Ok(taskbar) => {
                        let _ = taskbar.HrInit();
                        CachedTaskbarList {
                            taskbar: Some(taskbar),
                            owns_com,
                        }
                    }
                    Err(_) => CachedTaskbarList {
                        taskbar: None,
                        owns_com,
                    },
                }
            };
            *cache = Some(initialized);
        }
        if let Some(taskbar) = cache.as_ref().and_then(|c| c.taskbar.as_ref()) {
            // SAFETY: `taskbar` is a live initialized `ITaskbarList2` on this STA thread and `hwnd` is valid.
            unsafe {
                let _ = taskbar.MarkFullscreenWindow(hwnd, fullscreen);
            }
        }
    });
}

pub(super) fn is_hwnd_fullscreen(raw_hwnd: isize) -> bool {
    FULLSCREEN_STATE.with(|map| map.borrow().contains_key(&raw_hwnd))
}

pub(super) fn get_fullscreen_rect(raw_hwnd: isize) -> Option<FullscreenMonitorRect> {
    FULLSCREEN_STATE.with(|map| map.borrow().get(&raw_hwnd).map(|r| r.rect))
}

pub fn is_window_fullscreen(window: &Window) -> bool {
    is_hwnd_fullscreen(window.hwnd())
}

pub fn get_fullscreen_monitor_size(window: &Window) -> Option<(u32, u32)> {
    let raw = window.hwnd();
    if let Some(rc) = get_fullscreen_rect(raw) {
        return Some((rc.width() as u32, rc.height() as u32));
    }
    let hwnd = HWND(raw as *mut _);
    query_monitor_rect(hwnd).map(|rc| (rc.width() as u32, rc.height() as u32))
}

/// Records the target monitor `rcMonitor` and pre-fullscreen `GWL_STYLE` in `FULLSCREEN_STATE`
/// BEFORE `tao::Window::set_fullscreen` runs so any synchronous/async `WM_NCCALCSIZE`,
/// `WM_GETMINMAXINFO`, or `WM_WINDOWPOSCHANGING` triggered during transition is already
/// constrained to `rcMonitor`, and exiting fullscreen restores the original `GWL_STYLE`.
pub fn prepare_borderless_fullscreen(window: &Window) {
    let raw = window.hwnd();
    let hwnd = HWND(raw as *mut _);
    let Some(rc) = query_monitor_rect(hwnd) else {
        return;
    };
    // SAFETY: `hwnd` is a valid top-level window owned by `window`.
    let pre_style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) };
    FULLSCREEN_STATE.with(|map| {
        let mut guard = map.borrow_mut();
        let entry = guard.entry(raw).or_insert(FullscreenWindowRecord {
            rect: rc,
            saved_style: Some(pre_style),
        });
        entry.rect = rc;
        if entry.saved_style.is_none() {
            entry.saved_style = Some(pre_style);
        }
    });
}

pub fn sync_borderless_fullscreen_bounds(window: &Window) {
    // SAFETY: `hwnd` is a valid top-level window owned by `window`; style and position updates
    // run on the owning UI thread with validated monitor coordinates.
    unsafe {
        let raw = window.hwnd();
        let hwnd = HWND(raw as *mut _);
        let Some(rc) = query_monitor_rect(hwnd) else {
            return;
        };
        let cur_style = GetWindowLongW(hwnd, GWL_STYLE);
        FULLSCREEN_STATE.with(|map| {
            let mut guard = map.borrow_mut();
            let entry = guard.entry(raw).or_insert(FullscreenWindowRecord {
                rect: rc,
                saved_style: Some(cur_style),
            });
            entry.rect = rc;
            if entry.saved_style.is_none() {
                entry.saved_style = Some(cur_style);
            }
        });

        // Strip WS_MAXIMIZE + frame/caption bits BEFORE MarkFullscreenWindow so Windows
        // Shell treats the window as true borderless fullscreen rather than maximized rcWork.
        let fs_style = strip_fullscreen_window_style(cur_style);
        if fs_style != cur_style {
            SetWindowLongW(hwnd, GWL_STYLE, fs_style);
        }
        compositor::set_hwnd_corner_preference(raw, compositor::DWM_CORNER_DONOTROUND);

        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOP),
            rc.left,
            rc.top,
            rc.width(),
            rc.height(),
            SWP_FRAMECHANGED | SWP_SHOWWINDOW | SWP_NOACTIVATE,
        );
        mark_taskbar_fullscreen(hwnd, true);
    }
}

pub fn refresh_fullscreen_bounds_if_monitor_changed(window: &Window) {
    let raw = window.hwnd();
    let Some(prev) = get_fullscreen_rect(raw) else {
        return;
    };
    let hwnd = HWND(raw as *mut _);
    let Some(cur) = query_monitor_rect(hwnd) else {
        return;
    };
    if cur != prev {
        sync_borderless_fullscreen_bounds(window);
    }
}

pub fn exit_borderless_fullscreen_win32(window: &Window, restore_maximized: bool) {
    // SAFETY: `hwnd` is a valid top-level window owned by `window` on the UI thread; restores
    // saved `GWL_STYLE` bits and refreshes frame geometry safely.
    unsafe {
        let raw = window.hwnd();
        let hwnd = HWND(raw as *mut _);
        let record = FULLSCREEN_STATE.with(|map| map.borrow_mut().remove(&raw));

        mark_taskbar_fullscreen(hwnd, false);
        compositor::set_hwnd_corner_preference(raw, compositor::DWM_CORNER_ROUND);

        if window.fullscreen().is_some() {
            window.set_fullscreen(None);
        }

        if let Some(rec) = record {
            if let Some(orig_style) = rec.saved_style {
                let cur = GetWindowLongW(hwnd, GWL_STYLE);
                let target_base = orig_style & !(WS_MAXIMIZE.0 as i32);
                let frame_mask = (WS_THICKFRAME.0 | WS_MAXIMIZEBOX.0) as i32;
                if (cur & frame_mask) != (target_base & frame_mask) {
                    SetWindowLongW(hwnd, GWL_STYLE, target_base);
                }
            }
        }

        if restore_maximized {
            window.set_maximized(true);
        }
        refresh_window_frame_after_fullscreen_exit(window);
    }
}

fn refresh_window_frame_after_fullscreen_exit(window: &Window) {
    // SAFETY: `hwnd` is a live top-level window owned by `window`; `mi` is stack-allocated with
    // `cbSize` initialized before calling `GetMonitorInfoW` and `SetWindowPos`.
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
