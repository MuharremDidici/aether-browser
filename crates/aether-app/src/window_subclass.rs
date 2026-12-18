//! Win32 frameless resize borders (`WM_NCHITTEST` + `HTMAXBUTTON`), `WM_MOVING`/`WM_EXITSIZEMOVE`
//! single-tab drag subclassing, borderless fullscreen DWM/Taskbar/bounds enforcement,
//! and `ReleaseCapture + SendMessageW(WM_NCLBUTTONDOWN)` native drag.

use crate::browser;
use crate::compositor;
use crate::events::UserEvent;
use crate::window_manager::WindowManagerState;
use serde_json::Value;
use std::cell::{Cell, RefCell};
#[cfg(target_os = "windows")]
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::Duration;
use tao::event_loop::EventLoopProxy;
use tao::window::{Window, WindowId};

/// Win32 global hotkey identifier (`0xAE74`) used by `RegisterHotKey` / `UnregisterHotKey`.
pub const GLOBAL_LAUNCHER_HOTKEY_ID: i32 = 0xAE74;

#[inline]
pub(crate) fn is_global_launcher_hotkey_wparam(wparam: usize) -> bool {
    wparam == GLOBAL_LAUNCHER_HOTKEY_ID as usize
}

/// Monitor bounds (`rcMonitor` in virtual screen physical pixels) recorded while a window is fullscreen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FullscreenMonitorRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl FullscreenMonitorRect {
    #[inline]
    pub fn width(self) -> i32 {
        (self.right - self.left).max(1)
    }

    #[inline]
    pub fn height(self) -> i32 {
        (self.bottom - self.top).max(1)
    }
}

/// Logical CSS-pixel bounding box (relative to client top-left) of the active maximize button,
/// reported by the frontend inside `window:set-insets` (`maxButtonRect`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaxButtonRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Parses an optional `maxButtonRect: { x, y, width, height } | null` JSON field.
pub fn parse_max_button_rect(val: Option<&Value>) -> Option<MaxButtonRect> {
    let obj = val?.as_object()?;
    let x = obj.get("x")?.as_f64()?;
    let y = obj.get("y")?.as_f64()?;
    let width = obj.get("width")?.as_f64()?;
    let height = obj.get("height")?.as_f64()?;
    if !x.is_finite()
        || !y.is_finite()
        || !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
    {
        return None;
    }
    Some(MaxButtonRect {
        x,
        y,
        width,
        height,
    })
}

/// Hit-tests a client-relative physical point `(pt_x, pt_y)` against an optional logical `MaxButtonRect`
/// via `aether_shell_native::ShellRect` as the single source of truth.
#[cfg(test)]
pub fn hit_test_max_button_rect(
    pt_x: i32,
    pt_y: i32,
    scale: f64,
    rect: Option<MaxButtonRect>,
) -> bool {
    let Some(r) = rect else {
        return false;
    };
    if !scale.is_finite() || scale <= 0.0 {
        return false;
    }
    aether_shell_native::ShellRect::new(r.x as f32, r.y as f32, r.width as f32, r.height as f32)
        .contains_physical(pt_x, pt_y, scale as f32)
}

/// Returns `true` when `HTMAXBUTTON` (Windows 11 Snap Layouts) is permitted for the window.
/// Remains enabled in maximized mode so hovering the Restore button opens Snap Layouts.
#[inline]
pub(crate) const fn should_allow_max_button_hit_test(
    is_fullscreen: bool,
    overlay_visible: bool,
    overlay_interactive: bool,
) -> bool {
    !is_fullscreen && !overlay_visible && !overlay_interactive
}

/// Window style mask stripped during borderless fullscreen (`WS_MAXIMIZE | WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX`).
pub const FULLSCREEN_STRIP_STYLE_MASK: u32 =
    0x0100_0000 | 0x00C0_0000 | 0x0004_0000 | 0x0002_0000 | 0x0001_0000;

/// Strips `WS_MAXIMIZE`, `WS_CAPTION`, `WS_THICKFRAME`, `WS_MINIMIZEBOX`, and `WS_MAXIMIZEBOX`
/// from a Win32 `GWL_STYLE` value so `tao`/`ShowWindow(SW_MAXIMIZE)` cannot clamp fullscreen to `rcWork`.
#[inline]
pub fn strip_fullscreen_window_style(style: i32) -> i32 {
    ((style as u32) & !FULLSCREEN_STRIP_STYLE_MASK) as i32
}

/// Computes `MINMAXINFO` `(ptMaxPosition.x, ptMaxPosition.y, ptMaxSize.x/ptMaxTrackSize.x, ptMaxSize.y/ptMaxTrackSize.y)`
/// for a fullscreen monitor rect so Windows never clamps to `rcWork`.
#[inline]
pub fn compute_fullscreen_minmaxinfo(rc: FullscreenMonitorRect) -> (i32, i32, i32, i32) {
    (0, 0, rc.width(), rc.height())
}

/// Win32 `SWP_NOSIZE` (`0x0001`) and `SWP_NOMOVE` (`0x0002`) flag values for `WM_WINDOWPOSCHANGING`.
pub const FULLSCREEN_SWP_NOSIZE: u32 = 0x0001;
pub const FULLSCREEN_SWP_NOMOVE: u32 = 0x0002;

/// Checks an incoming `WM_WINDOWPOSCHANGING` `(flags, x, y, cx, cy)` against the fullscreen
/// `rcMonitor` bounds. Returns `Some((nx, ny, ncx, ncy))` if coordinates/size must be overridden.
pub fn clamp_windowpos_to_fullscreen_rect(
    flags: u32,
    x: i32,
    y: i32,
    cx: i32,
    cy: i32,
    rc: FullscreenMonitorRect,
) -> Option<(i32, i32, i32, i32)> {
    let no_size = (flags & FULLSCREEN_SWP_NOSIZE) != 0;
    let no_move = (flags & FULLSCREEN_SWP_NOMOVE) != 0;
    if no_size && no_move {
        return None;
    }
    let nx = if no_move { x } else { rc.left };
    let ny = if no_move { y } else { rc.top };
    let ncx = if no_size { cx } else { rc.width() };
    let ncy = if no_size { cy } else { rc.height() };
    if (nx, ny, ncx, ncy) != (x, y, cx, cy) {
        Some((nx, ny, ncx, ncy))
    } else {
        None
    }
}

/// Returns `true` when `WM_WINDOWPOSCHANGING` should clamp to `cached_rc`
/// (i.e. when the target position's monitor matches `cached_rc`, not during cross-monitor moves).
#[inline]
pub fn should_clamp_windowpos_for_monitor(
    cached_rc: FullscreenMonitorRect,
    target_monitor_rc: FullscreenMonitorRect,
) -> bool {
    cached_rc == target_monitor_rc
}

#[cfg(target_os = "windows")]
#[derive(Debug, Clone, Copy)]
struct FullscreenWindowRecord {
    rect: FullscreenMonitorRect,
    saved_style: Option<i32>,
}

static PENDING_CLEAR_SINGLE_TAB_DRAG_HWND: AtomicIsize = AtomicIsize::new(0);

pub fn consume_pending_single_tab_drag_clear_hwnd() -> Option<isize> {
    let raw = PENDING_CLEAR_SINGLE_TAB_DRAG_HWND.swap(0, Ordering::AcqRel);
    (raw != 0).then_some(raw)
}

pub fn reset_pending_single_tab_drag_clear() {
    PENDING_CLEAR_SINGLE_TAB_DRAG_HWND.store(0, Ordering::Release);
}

#[inline]
pub(crate) fn should_abort_drag_on_killfocus(
    is_drag_window: bool,
    in_sizemove: bool,
    pending_start: bool,
    focus_moved_to_descendant: bool,
) -> bool {
    is_drag_window && !in_sizemove && !pending_start && !focus_moved_to_descendant
}

#[inline]
pub(crate) fn should_abort_drag_on_capture_changed(
    is_drag_window: bool,
    starting_native_drag: bool,
    in_sizemove: bool,
    pending_start: bool,
    lost_to_unrelated_window: bool,
) -> bool {
    is_drag_window
        && !starting_native_drag
        && !in_sizemove
        && !pending_start
        && lost_to_unrelated_window
}

#[inline]
pub(crate) fn should_expire_single_tab_drag(
    entered_sizemove: bool,
    elapsed: Duration,
    pre_sizemove_timeout: Duration,
) -> bool {
    !entered_sizemove && elapsed > pre_sizemove_timeout
}

thread_local! {
    static ACTIVE_WIN_MGR: RefCell<Option<Rc<RefCell<WindowManagerState>>>> = const { RefCell::new(None) };
    static GLOBAL_EVENT_PROXY: RefCell<Option<EventLoopProxy<UserEvent>>> = const { RefCell::new(None) };
    #[cfg(target_os = "windows")]
    static FULLSCREEN_STATE: RefCell<HashMap<isize, FullscreenWindowRecord>> = RefCell::new(HashMap::new());
    #[cfg(target_os = "windows")]
    static MAX_BUTTON_RECTS: RefCell<HashMap<isize, Option<MaxButtonRect>>> = RefCell::new(HashMap::new());
    #[cfg(target_os = "windows")]
    static IN_SIZEMOVE_HWNDS: RefCell<HashSet<isize>> = RefCell::new(HashSet::new());
    #[cfg(target_os = "windows")]
    static CANCELLED_SIZEMOVE_HWNDS: RefCell<HashSet<isize>> = RefCell::new(HashSet::new());
    #[cfg(target_os = "windows")]
    static WINDOW_BG_BRUSHES: RefCell<HashMap<isize, (u32, isize)>> = RefCell::new(HashMap::new());
    #[cfg(target_os = "windows")]
    static STARTING_NATIVE_DRAG: Cell<bool> = const { Cell::new(false) };
    #[cfg(target_os = "windows")]
    static PENDING_DRAG_START_HWND: Cell<isize> = const { Cell::new(0) };
    #[cfg(target_os = "windows")]
    static GLOBAL_HOTKEY_OWNER_HWND: Cell<isize> = const { Cell::new(0) };
}

/// Returns `true` when `WM_NCCALCSIZE` (`wparam != 0`) should return `0` directly for a
/// borderless fullscreen window so `tao`'s maximized `rcWork` clamp cannot shrink the client rect.
pub fn should_bypass_nccalcsize_for_fullscreen(wparam_nonzero: bool, is_fullscreen: bool) -> bool {
    wparam_nonzero && is_fullscreen
}

pub fn register_active_window_manager(mgr: Rc<RefCell<WindowManagerState>>) {
    let proxy = mgr.borrow().proxy.clone();
    GLOBAL_EVENT_PROXY.with(|slot| {
        *slot.borrow_mut() = Some(proxy);
    });
    ACTIVE_WIN_MGR.with(|slot| {
        *slot.borrow_mut() = Some(mgr);
    });
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use tao::dpi::PhysicalPosition;
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateSolidBrush, DeleteObject, FillRect, GetMonitorInfoW, MonitorFromRect,
        MonitorFromWindow, ScreenToClient, HBRUSH, HDC, HMONITOR, MONITORINFO,
        MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, RegisterHotKey, ReleaseCapture, UnregisterHotKey, MOD_CONTROL,
        MOD_NOREPEAT, MOD_SHIFT, VK_ESCAPE, VK_SPACE,
    };
    use windows::Win32::UI::Shell::{
        DefSubclassProc, ITaskbarList2, RemoveWindowSubclass, SetWindowSubclass, TaskbarList,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetAncestor, GetClientRect, GetWindow, GetWindowLongW, IsChild, IsIconic, IsWindow,
        IsWindowVisible, IsZoomed, PostMessageW, SetForegroundWindow, SetWindowLongW, SetWindowPos,
        ShowWindow, GA_ROOT, GWL_STYLE, GW_CHILD, HTCAPTION, HTTRANSPARENT, HWND_TOP, MINMAXINFO,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
        SW_RESTORE, SW_SHOW, WINDOWPOS, WM_CANCELMODE, WM_CAPTURECHANGED, WM_ENTERSIZEMOVE,
        WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_GETMINMAXINFO, WM_HOTKEY, WM_KILLFOCUS, WM_MOVING,
        WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_SETFOCUS,
        WM_WINDOWPOSCHANGING, WS_MAXIMIZE, WS_MAXIMIZEBOX, WS_THICKFRAME,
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

    fn query_monitor_rect_for_rect(rect: &RECT) -> Option<FullscreenMonitorRect> {
        // SAFETY: `rect` is a valid shared reference to a `RECT` for the duration of the call.
        let hmon = unsafe { MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST) };
        query_monitor_rect_from_hmonitor(hmon)
    }

    fn mark_taskbar_fullscreen(hwnd: HWND, fullscreen: bool) {
        if hwnd.is_invalid() {
            return;
        }
        // SAFETY: Initializes STA COM on the UI thread if needed, calls `ITaskbarList2` on a valid
        // top-level `hwnd`, and balances `CoUninitialize` only when `CoInitializeEx` succeeded.
        unsafe {
            let hr_init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let should_uninit = hr_init.is_ok();
            if let Ok(taskbar) =
                CoCreateInstance::<_, ITaskbarList2>(&TaskbarList, None, CLSCTX_ALL)
            {
                let _ = taskbar.HrInit();
                let _ = taskbar.MarkFullscreenWindow(hwnd, fullscreen);
            }
            if should_uninit {
                CoUninitialize();
            }
        }
    }

    fn hit_test_frameless(
        hwnd: HWND,
        sx: i32,
        sy: i32,
        max_btn_rect: Option<MaxButtonRect>,
    ) -> Option<isize> {
        // SAFETY: `hwnd` is a valid subclassed top-level window handle; `pt` and `rc` are live
        // stack structs initialized before calling `ScreenToClient` and `GetClientRect`.
        unsafe {
            let is_maximized = IsZoomed(hwnd).as_bool();
            if is_maximized && max_btn_rect.is_none() {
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
            let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
            let max_rect = max_btn_rect.map(|r| {
                aether_shell_native::ShellRect::new(
                    r.x as f32,
                    r.y as f32,
                    r.width as f32,
                    r.height as f32,
                )
            });
            aether_shell_native::hit_test_frameless_window(
                pt.x,
                pt.y,
                rc.right,
                rc.bottom,
                scale,
                is_maximized,
                false,
                max_rect,
            )
            .map(|hit| hit.to_win32_ht())
        }
    }

    fn is_hwnd_fullscreen(raw_hwnd: isize) -> bool {
        FULLSCREEN_STATE.with(|map| map.borrow().contains_key(&raw_hwnd))
    }

    fn get_fullscreen_rect(raw_hwnd: isize) -> Option<FullscreenMonitorRect> {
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

    pub fn set_window_max_button_rect(window: &Window, rect: Option<MaxButtonRect>) {
        let raw = window.hwnd();
        MAX_BUTTON_RECTS.with(|map| {
            map.borrow_mut().insert(raw, rect);
        });
    }

    fn get_or_create_bg_brush(raw: isize, colorref: u32) -> HBRUSH {
        WINDOW_BG_BRUSHES.with(|map| {
            let mut guard = map.borrow_mut();
            if let Some(&(cached_color, cached_brush)) = guard.get(&raw) {
                if cached_color == colorref && cached_brush != 0 {
                    return HBRUSH(cached_brush as *mut _);
                }
                if cached_brush != 0 {
                    // SAFETY: `cached_brush` was created by `CreateSolidBrush` on this UI thread,
                    // is owned exclusively by `WINDOW_BG_BRUSHES`, and is replaced immediately below.
                    unsafe {
                        let _ = DeleteObject(HBRUSH(cached_brush as *mut _).into());
                    }
                }
            }
            // SAFETY: `CreateSolidBrush` allocates a standalone GDI brush handle for `COLORREF`.
            let brush = unsafe { CreateSolidBrush(COLORREF(colorref)) };
            if !brush.is_invalid() {
                guard.insert(raw, (colorref, brush.0 as isize));
            }
            brush
        })
    }

    fn clear_cached_bg_brush(raw: isize) {
        WINDOW_BG_BRUSHES.with(|map| {
            if let Some((_, cached_brush)) = map.borrow_mut().remove(&raw) {
                if cached_brush != 0 {
                    // SAFETY: `cached_brush` was removed from `WINDOW_BG_BRUSHES` and is deleted once.
                    unsafe {
                        let _ = DeleteObject(HBRUSH(cached_brush as *mut _).into());
                    }
                }
            }
        });
    }

    fn unregister_hotkey_for_owner_hwnd(raw: isize) {
        if raw != 0 {
            unsafe {
                let _ = UnregisterHotKey(Some(HWND(raw as *mut _)), GLOBAL_LAUNCHER_HOTKEY_ID);
            }
            GLOBAL_HOTKEY_OWNER_HWND.with(|slot| {
                if slot.get() == raw {
                    slot.set(0);
                }
            });
        }
    }

    /// Registers or unregisters the opt-in Win32 global launcher hotkey (`Ctrl+Shift+Space`).
    /// Gracefully ignores conflicts when another application already owns the system hotkey.
    pub fn sync_global_launcher_hotkey(window: &Window, enabled: bool) -> bool {
        let raw = window.hwnd();
        if raw == 0 {
            return false;
        }
        let prev_owner = GLOBAL_HOTKEY_OWNER_HWND.with(|slot| slot.get());
        if !enabled {
            if prev_owner != 0 {
                unregister_hotkey_for_owner_hwnd(prev_owner);
            }
            return false;
        }
        if prev_owner == raw {
            return true;
        }
        if prev_owner != 0 {
            let still_alive = unsafe { IsWindow(Some(HWND(prev_owner as *mut _))).as_bool() };
            if still_alive {
                return true;
            }
            unregister_hotkey_for_owner_hwnd(prev_owner);
        }
        let hwnd = HWND(raw as *mut _);
        let registered = unsafe {
            RegisterHotKey(
                Some(hwnd),
                GLOBAL_LAUNCHER_HOTKEY_ID,
                MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT,
                VK_SPACE.0 as u32,
            )
            .is_ok()
        };
        if registered {
            GLOBAL_HOTKEY_OWNER_HWND.with(|slot| slot.set(raw));
        } else {
            eprintln!(
                "[aether] global launcher hotkey Ctrl+Shift+Space unavailable (likely held by another app)"
            );
        }
        registered
    }

    /// Unregisters any active Win32 global launcher hotkey owned by this thread.
    pub fn unregister_global_launcher_hotkey() {
        let prev_owner = GLOBAL_HOTKEY_OWNER_HWND.with(|slot| slot.get());
        if prev_owner != 0 {
            unregister_hotkey_for_owner_hwnd(prev_owner);
        }
    }

    fn dispatch_global_launcher_hotkey(raw_hwnd: isize) {
        let mut target_wid: Option<WindowId> = None;
        ACTIVE_WIN_MGR.with(|slot| {
            if let Some(ref arc) = *slot.borrow() {
                if let Ok(mgr) = arc.try_borrow() {
                    target_wid = mgr
                        .windows
                        .iter()
                        .find(|(_, bw)| bw.window.hwnd() == raw_hwnd)
                        .map(|(&wid, _)| wid);
                }
            }
        });
        GLOBAL_EVENT_PROXY.with(|slot| {
            if let Some(ref proxy) = *slot.borrow() {
                let _ = proxy.send_event(UserEvent::OpenCommandPalette {
                    window_id: target_wid,
                });
            }
        });
    }

    pub fn clear_window_subclass_state(window: &Window) {
        let raw = window.hwnd();
        if GLOBAL_HOTKEY_OWNER_HWND.with(|slot| slot.get()) == raw {
            unregister_hotkey_for_owner_hwnd(raw);
        }
        FULLSCREEN_STATE.with(|map| {
            map.borrow_mut().remove(&raw);
        });
        MAX_BUTTON_RECTS.with(|map| {
            map.borrow_mut().remove(&raw);
        });
        IN_SIZEMOVE_HWNDS.with(|set| {
            set.borrow_mut().remove(&raw);
        });
        clear_cached_bg_brush(raw);
        compositor::clear_window_bg_colorref(raw);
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

    pub fn refresh_window_frame_after_fullscreen_exit(window: &Window) {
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

    fn window_hit_test_flags(raw_hwnd: isize) -> (bool, Option<MaxButtonRect>) {
        if is_hwnd_fullscreen(raw_hwnd) {
            return (true, None);
        }
        let max_btn_rect =
            MAX_BUTTON_RECTS.with(|map| map.borrow().get(&raw_hwnd).copied().flatten());
        ACTIVE_WIN_MGR.with(|slot| {
            let Some(ref arc) = *slot.borrow() else {
                return (false, None);
            };
            let Ok(mgr) = arc.try_borrow() else {
                return (false, None);
            };
            for bw in mgr.windows.values() {
                if bw.window.hwnd() == raw_hwnd {
                    let fs = bw.engine.f11_fullscreen
                        || bw.engine.html_fullscreen
                        || bw.window.fullscreen().is_some();
                    let allow_max = should_allow_max_button_hit_test(
                        fs,
                        bw.engine.overlay_visible,
                        bw.engine.overlay_interactive,
                    );
                    return (fs, if allow_max { max_btn_rect } else { None });
                }
            }
            (false, None)
        })
    }

    // SAFETY: Win32 `SUBCLASSPROC` callback invoked by `ComCtl32` on the owning UI thread with a
    // valid `hwnd` and message-specific `wparam`/`lparam` payloads; always chains `DefSubclassProc`.
    unsafe extern "system" fn parent_subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        uid_subclass: usize,
        _ref_data: usize,
    ) -> LRESULT {
        match msg {
            WM_ERASEBKGND => {
                let raw = hwnd.0 as isize;
                if let Some(colorref) = compositor::get_window_bg_colorref(raw) {
                    let hdc = HDC(wparam.0 as *mut _);
                    if !hdc.is_invalid() {
                        let mut rc = RECT::default();
                        if GetClientRect(hwnd, &mut rc).is_ok() {
                            let brush = get_or_create_bg_brush(raw, colorref);
                            if !brush.is_invalid() {
                                let _ = FillRect(hdc, &rc, brush);
                                return LRESULT(1);
                            }
                        }
                    }
                }
            }
            WM_NCCALCSIZE => {
                if super::should_bypass_nccalcsize_for_fullscreen(
                    wparam.0 != 0,
                    is_hwnd_fullscreen(hwnd.0 as isize),
                ) {
                    return LRESULT(0);
                }
            }
            WM_GETMINMAXINFO => {
                if let Some(rc) = get_fullscreen_rect(hwnd.0 as isize) {
                    let res = DefSubclassProc(hwnd, msg, wparam, lparam);
                    if lparam.0 != 0 {
                        // SAFETY: For `WM_GETMINMAXINFO`, Win32 guarantees non-zero `lparam` points
                        // to a writable, aligned `MINMAXINFO` struct for the duration of the message.
                        let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
                        let (max_x, max_y, max_w, max_h) = compute_fullscreen_minmaxinfo(rc);
                        mmi.ptMaxPosition = POINT { x: max_x, y: max_y };
                        mmi.ptMaxSize = POINT { x: max_w, y: max_h };
                        mmi.ptMaxTrackSize.x = mmi.ptMaxTrackSize.x.max(max_w);
                        mmi.ptMaxTrackSize.y = mmi.ptMaxTrackSize.y.max(max_h);
                    }
                    return res;
                }
            }
            WM_WINDOWPOSCHANGING => {
                if let Some(rc) = get_fullscreen_rect(hwnd.0 as isize) {
                    if lparam.0 != 0 {
                        // SAFETY: For `WM_WINDOWPOSCHANGING`, Win32 guarantees non-zero `lparam`
                        // points to a writable, aligned `WINDOWPOS` struct for the duration of the message.
                        let wp = &mut *(lparam.0 as *mut WINDOWPOS);
                        let probe_x = if (wp.flags.0 & FULLSCREEN_SWP_NOMOVE) != 0 {
                            rc.left
                        } else {
                            wp.x
                        };
                        let probe_y = if (wp.flags.0 & FULLSCREEN_SWP_NOMOVE) != 0 {
                            rc.top
                        } else {
                            wp.y
                        };
                        let probe_w = if (wp.flags.0 & FULLSCREEN_SWP_NOSIZE) != 0 {
                            rc.width()
                        } else {
                            wp.cx.max(1)
                        };
                        let probe_h = if (wp.flags.0 & FULLSCREEN_SWP_NOSIZE) != 0 {
                            rc.height()
                        } else {
                            wp.cy.max(1)
                        };
                        let probe_rect = RECT {
                            left: probe_x,
                            top: probe_y,
                            right: probe_x.saturating_add(probe_w),
                            bottom: probe_y.saturating_add(probe_h),
                        };
                        let same_monitor = query_monitor_rect_for_rect(&probe_rect)
                            .map(|target_rc| should_clamp_windowpos_for_monitor(rc, target_rc))
                            .unwrap_or(true);
                        if same_monitor {
                            if let Some((nx, ny, ncx, ncy)) = clamp_windowpos_to_fullscreen_rect(
                                wp.flags.0, wp.x, wp.y, wp.cx, wp.cy, rc,
                            ) {
                                wp.x = nx;
                                wp.y = ny;
                                wp.cx = ncx;
                                wp.cy = ncy;
                            }
                        }
                    }
                }
            }
            WM_NCHITTEST => {
                let (sx, sy) = lparam_screen_pt(lparam);
                let (fs, max_btn_rect) = window_hit_test_flags(hwnd.0 as isize);
                if !fs {
                    if let Some(hit) = hit_test_frameless(hwnd, sx, sy, max_btn_rect) {
                        return LRESULT(hit);
                    }
                }
            }
            WM_ENTERSIZEMOVE => {
                let raw_hwnd = hwnd.0 as isize;
                IN_SIZEMOVE_HWNDS.with(|set| {
                    set.borrow_mut().insert(raw_hwnd);
                });
                CANCELLED_SIZEMOVE_HWNDS.with(|set| {
                    set.borrow_mut().remove(&raw_hwnd);
                });
                PENDING_DRAG_START_HWND.with(|slot| {
                    if slot.get() == raw_hwnd {
                        slot.set(0);
                    }
                });
                reset_pending_single_tab_drag_clear();
                ACTIVE_WIN_MGR.with(|slot| {
                    if let Some(ref arc) = *slot.borrow() {
                        if let Ok(mut mgr) = arc.try_borrow_mut() {
                            if let Some((&wid, _)) = mgr
                                .windows
                                .iter()
                                .find(|(_, bw)| bw.window.hwnd() == raw_hwnd)
                            {
                                mgr.mark_single_tab_drag_entered_sizemove(wid);
                            }
                        }
                    }
                });
            }
            WM_SETFOCUS => {
                if IsWindowVisible(hwnd).as_bool() {
                    let raw_hwnd = hwnd.0 as isize;
                    ACTIVE_WIN_MGR.with(|slot| {
                        if let Some(ref arc) = *slot.borrow() {
                            if let Ok(mgr) = arc.try_borrow() {
                                if let Some((&window_id, _)) = mgr
                                    .windows
                                    .iter()
                                    .find(|(_, bw)| bw.window.hwnd() == raw_hwnd)
                                {
                                    let _ = mgr
                                        .proxy
                                        .send_event(UserEvent::RestoreWindowFocus(window_id));
                                }
                            }
                        }
                    });
                }
            }
            WM_CANCELMODE => {
                let raw_hwnd = hwnd.0 as isize;
                let in_sizemove = IN_SIZEMOVE_HWNDS.with(|set| set.borrow().contains(&raw_hwnd));
                if in_sizemove {
                    CANCELLED_SIZEMOVE_HWNDS.with(|set| {
                        set.borrow_mut().insert(raw_hwnd);
                    });
                }
                PENDING_DRAG_START_HWND.with(|slot| {
                    if slot.get() == raw_hwnd {
                        slot.set(0);
                    }
                });
                clear_single_tab_drag_for_hwnd(raw_hwnd);
            }
            WM_KILLFOCUS => {
                let raw_hwnd = hwnd.0 as isize;
                let new_focus = HWND(wparam.0 as *mut _);
                let in_sizemove = IN_SIZEMOVE_HWNDS.with(|set| set.borrow().contains(&raw_hwnd));
                let pending_start = PENDING_DRAG_START_HWND.with(|slot| slot.get() == raw_hwnd);
                let focus_to_descendant = is_same_or_descendant_hwnd(hwnd, new_focus);
                let is_drag_win = is_hwnd_active_drag_window(raw_hwnd);
                if should_abort_drag_on_killfocus(
                    is_drag_win,
                    in_sizemove,
                    pending_start,
                    focus_to_descendant,
                ) {
                    clear_single_tab_drag_for_hwnd(raw_hwnd);
                }
            }
            WM_CAPTURECHANGED => {
                let raw_hwnd = hwnd.0 as isize;
                let starting = STARTING_NATIVE_DRAG.with(|flag| flag.get());
                let in_sizemove = IN_SIZEMOVE_HWNDS.with(|set| set.borrow().contains(&raw_hwnd));
                let pending_start = PENDING_DRAG_START_HWND.with(|slot| slot.get() == raw_hwnd);
                let new_cap = HWND(lparam.0 as *mut _);
                let lost_to_unrelated =
                    !new_cap.is_invalid() && !is_same_or_descendant_hwnd(hwnd, new_cap);
                let is_drag_win = is_hwnd_active_drag_window(raw_hwnd);
                if should_abort_drag_on_capture_changed(
                    is_drag_win,
                    starting,
                    in_sizemove,
                    pending_start,
                    lost_to_unrelated,
                ) {
                    clear_single_tab_drag_for_hwnd(raw_hwnd);
                }
            }
            WM_MOVING => {
                let raw_hwnd = hwnd.0 as isize;
                let cancelled =
                    CANCELLED_SIZEMOVE_HWNDS.with(|set| set.borrow().contains(&raw_hwnd));
                ACTIVE_WIN_MGR.with(|slot| {
                    if let Some(ref arc) = *slot.borrow() {
                        if let Ok(mut mgr) = arc.try_borrow_mut() {
                            let wid_opt = mgr
                                .windows
                                .iter()
                                .find(|(_, bw)| bw.window.hwnd() == raw_hwnd)
                                .map(|(&wid, _)| wid);
                            if let Some(wid) = wid_opt {
                                if mgr
                                    .active_single_tab_drag
                                    .as_ref()
                                    .is_some_and(|d| d.window_id == wid)
                                {
                                    mgr.mark_single_tab_drag_entered_sizemove(wid);
                                    let expired =
                                        mgr.active_single_tab_drag.as_ref().is_some_and(|d| {
                                            should_expire_single_tab_drag(
                                                d.entered_sizemove,
                                                d.started_at.elapsed(),
                                                Duration::from_secs(10),
                                            )
                                        });
                                    if cancelled || expired {
                                        mgr.clear_single_tab_drag();
                                    } else if let Some((cx, cy)) = browser::get_cursor_screen_pos()
                                    {
                                        let target = mgr.find_redock_target_window(wid, cx, cy);
                                        mgr.update_drop_preview(target);
                                    }
                                }
                                if let Some(bw) = mgr.windows.get_mut(&wid) {
                                    bw.engine.notify_visible_webviews_moved();
                                }
                            }
                        }
                    }
                });
            }
            WM_EXITSIZEMOVE => {
                let raw_hwnd = hwnd.0 as isize;
                IN_SIZEMOVE_HWNDS.with(|set| {
                    set.borrow_mut().remove(&raw_hwnd);
                });
                PENDING_DRAG_START_HWND.with(|slot| {
                    if slot.get() == raw_hwnd {
                        slot.set(0);
                    }
                });
                let cancelled_flag =
                    CANCELLED_SIZEMOVE_HWNDS.with(|set| set.borrow_mut().remove(&raw_hwnd));
                let escape_down = (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0;
                ACTIVE_WIN_MGR.with(|slot| {
                    if let Some(ref arc) = *slot.borrow() {
                        if let Ok(mut mgr) = arc.try_borrow_mut() {
                            if let Some((&wid, _)) = mgr
                                .windows
                                .iter()
                                .find(|(_, bw)| bw.window.hwnd() == raw_hwnd)
                            {
                                if cancelled_flag || escape_down {
                                    mgr.clear_single_tab_drag_for_window(wid);
                                } else if let Some(drag) = mgr
                                    .take_single_tab_drag_for_window(wid, Duration::from_secs(10))
                                {
                                    mgr.complete_single_tab_drop(drag.window_id, &drag.tab_id);
                                }
                            }
                        }
                    }
                });
            }
            WM_HOTKEY => {
                if super::is_global_launcher_hotkey_wparam(wparam.0) {
                    let raw = hwnd.0 as isize;
                    unsafe {
                        if IsIconic(hwnd).as_bool() {
                            let _ = ShowWindow(hwnd, SW_RESTORE);
                        } else if !IsWindowVisible(hwnd).as_bool() {
                            let _ = ShowWindow(hwnd, SW_SHOW);
                        }
                        let _ = SetForegroundWindow(hwnd);
                    }
                    dispatch_global_launcher_hotkey(raw);
                    return LRESULT(0);
                }
            }
            WM_NCDESTROY => {
                let raw = hwnd.0 as isize;
                if GLOBAL_HOTKEY_OWNER_HWND.with(|slot| slot.get()) == raw {
                    unregister_hotkey_for_owner_hwnd(raw);
                }
                FULLSCREEN_STATE.with(|map| {
                    map.borrow_mut().remove(&raw);
                });
                MAX_BUTTON_RECTS.with(|map| {
                    map.borrow_mut().remove(&raw);
                });
                IN_SIZEMOVE_HWNDS.with(|set| {
                    set.borrow_mut().remove(&raw);
                });
                CANCELLED_SIZEMOVE_HWNDS.with(|set| {
                    set.borrow_mut().remove(&raw);
                });
                PENDING_DRAG_START_HWND.with(|slot| {
                    if slot.get() == raw {
                        slot.set(0);
                    }
                });
                clear_cached_bg_brush(raw);
                compositor::clear_window_bg_colorref(raw);
                let _ = RemoveWindowSubclass(hwnd, Some(parent_subclass_proc), uid_subclass);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    pub fn is_window_in_native_drag(window: &Window) -> bool {
        let raw = window.hwnd();
        IN_SIZEMOVE_HWNDS.with(|set| set.borrow().contains(&raw))
            || PENDING_DRAG_START_HWND.with(|slot| slot.get() == raw)
    }

    pub fn is_window_hwnd(window: &Window, raw_hwnd: isize) -> bool {
        window.hwnd() == raw_hwnd
    }

    fn is_same_or_descendant_hwnd(parent: HWND, candidate: HWND) -> bool {
        if candidate.is_invalid() {
            return false;
        }
        // SAFETY: `IsChild` and `GetAncestor` safely inspect window hierarchy handles.
        unsafe {
            candidate == parent
                || IsChild(parent, candidate).as_bool()
                || GetAncestor(candidate, GA_ROOT) == parent
        }
    }

    fn is_hwnd_active_drag_window(raw_hwnd: isize) -> bool {
        ACTIVE_WIN_MGR.with(|slot| {
            let slot_ref = slot.borrow();
            let Some(ref arc) = *slot_ref else {
                return false;
            };
            let result = if let Ok(mgr) = arc.try_borrow() {
                mgr.active_single_tab_drag.as_ref().is_some_and(|drag| {
                    mgr.windows
                        .get(&drag.window_id)
                        .is_some_and(|bw| bw.window.hwnd() == raw_hwnd)
                })
            } else {
                PENDING_DRAG_START_HWND.with(|s| s.get() == raw_hwnd)
                    || IN_SIZEMOVE_HWNDS.with(|set| set.borrow().contains(&raw_hwnd))
            };
            result
        })
    }

    fn clear_single_tab_drag_for_hwnd(raw_hwnd: isize) {
        let mut cleared = false;
        ACTIVE_WIN_MGR.with(|slot| {
            if let Some(ref arc) = *slot.borrow() {
                if let Ok(mut mgr) = arc.try_borrow_mut() {
                    if let Some((&wid, _)) = mgr
                        .windows
                        .iter()
                        .find(|(_, bw)| bw.window.hwnd() == raw_hwnd)
                    {
                        mgr.clear_single_tab_drag_for_window(wid);
                    }
                    cleared = true;
                }
            }
        });
        if cleared {
            let _ = PENDING_CLEAR_SINGLE_TAB_DRAG_HWND.compare_exchange(
                raw_hwnd,
                0,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        } else {
            PENDING_CLEAR_SINGLE_TAB_DRAG_HWND.store(raw_hwnd, Ordering::Release);
        }
    }

    // SAFETY: Win32 `SUBCLASSPROC` callback invoked by `ComCtl32` on child WebView container HWNDs;
    // validates `ref_data` parent `HWND` with `IsWindow` before use and chains `DefSubclassProc`.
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
                let parent = HWND(ref_data as *mut _);
                if !parent.is_invalid()
                    && IsWindow(Some(parent)).as_bool()
                    && super::should_bypass_nccalcsize_for_fullscreen(
                        wparam.0 != 0,
                        is_hwnd_fullscreen(ref_data as isize),
                    )
                {
                    return LRESULT(0);
                }
            }
            WM_NCHITTEST => {
                let parent = HWND(ref_data as *mut _);
                if !parent.is_invalid() && IsWindow(Some(parent)).as_bool() {
                    let (sx, sy) = lparam_screen_pt(lparam);
                    let (fs, max_btn_rect) = window_hit_test_flags(ref_data as isize);
                    if !fs && hit_test_frameless(parent, sx, sy, max_btn_rect).is_some() {
                        return LRESULT(HTTRANSPARENT as isize);
                    }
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
        // SAFETY: `parent` is a live top-level window owned by `window` on the UI thread; both
        // subclass callbacks are valid `extern "system"` functions that detach on `WM_NCDESTROY`.
        unsafe {
            let parent_raw = window.hwnd();
            let parent = HWND(parent_raw as *mut _);
            let _ = SetWindowSubclass(parent, Some(parent_subclass_proc), PARENT_SUBCLASS_ID, 0);
            if let Ok(child) = GetWindow(parent, GW_CHILD) {
                if !child.is_invalid() && child.0 as isize != parent_raw {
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

    pub fn subclass_tab_webview_child<W: crate::webview2_hooks::AsWebViewRef + ?Sized>(
        webview: &W,
        parent_window: &Window,
    ) {
        // SAFETY: `controller` is a live COM `ICoreWebView2Controller` on the UI thread; `child`
        // is verified non-null and distinct from `parent_window` before subclassing.
        unsafe {
            let Some(controller) = webview.wv_controller() else {
                return;
            };
            let mut child = HWND::default();
            if controller.ParentWindow(&mut child).is_ok()
                && !child.is_invalid()
                && child.0 as isize != parent_window.hwnd()
            {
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
        let raw_hwnd = window.hwnd();
        PENDING_DRAG_START_HWND.with(|slot| slot.set(raw_hwnd));
        reset_pending_single_tab_drag_clear();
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
        // SAFETY: `hwnd` is a valid top-level window owned by `window`; `ReleaseCapture` and async
        // `PostMessageW(WM_NCLBUTTONDOWN, HTCAPTION)` run on the UI thread without raw pointer aliasing.
        unsafe {
            let hwnd = HWND(raw_hwnd as *mut _);
            STARTING_NATIVE_DRAG.with(|flag| flag.set(true));
            let _ = ReleaseCapture();
            STARTING_NATIVE_DRAG.with(|flag| flag.set(false));
            reset_pending_single_tab_drag_clear();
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
    pub fn subclass_tab_webview_child<W: crate::webview2_hooks::AsWebViewRef + ?Sized>(
        _webview: &W,
        _parent_window: &Window,
    ) {
    }
    pub fn is_window_in_native_drag(_window: &Window) -> bool {
        false
    }
    pub fn is_window_hwnd(_window: &Window, _raw_hwnd: isize) -> bool {
        false
    }
    pub fn prepare_borderless_fullscreen(_window: &Window) {}
    pub fn is_window_fullscreen(_window: &Window) -> bool {
        false
    }
    pub fn get_fullscreen_monitor_size(_window: &Window) -> Option<(u32, u32)> {
        None
    }
    pub fn set_window_max_button_rect(_window: &Window, _rect: Option<MaxButtonRect>) {}
    pub fn clear_window_subclass_state(_window: &Window) {}
    pub fn sync_borderless_fullscreen_bounds(_window: &Window) {}
    pub fn refresh_fullscreen_bounds_if_monitor_changed(_window: &Window) {}
    pub fn exit_borderless_fullscreen_win32(_window: &Window, _restore_maximized: bool) {}
    pub fn start_native_window_drag(window: &Window) {
        let _ = window.drag_window();
    }
    pub fn sync_global_launcher_hotkey(_window: &Window, _enabled: bool) -> bool {
        false
    }
    pub fn unregister_global_launcher_hotkey() {}
}

pub use imp::{
    clear_window_subclass_state, exit_borderless_fullscreen_win32, get_fullscreen_monitor_size,
    install_frameless_subclasses, is_window_fullscreen, is_window_hwnd, is_window_in_native_drag,
    prepare_borderless_fullscreen, refresh_fullscreen_bounds_if_monitor_changed,
    set_window_max_button_rect, start_native_window_drag, subclass_tab_webview_child,
    sync_borderless_fullscreen_bounds, sync_global_launcher_hotkey,
    unregister_global_launcher_hotkey,
};

#[cfg(test)]
mod tests {
    use super::{
        clamp_windowpos_to_fullscreen_rect, compute_fullscreen_minmaxinfo,
        hit_test_max_button_rect, parse_max_button_rect, should_bypass_nccalcsize_for_fullscreen,
        strip_fullscreen_window_style, FullscreenMonitorRect, MaxButtonRect,
        FULLSCREEN_STRIP_STYLE_MASK, FULLSCREEN_SWP_NOMOVE, FULLSCREEN_SWP_NOSIZE,
    };
    use serde_json::json;

    #[test]
    fn bypasses_nccalcsize_only_for_valid_rect_calc_in_fullscreen() {
        assert!(should_bypass_nccalcsize_for_fullscreen(true, true));
        assert!(!should_bypass_nccalcsize_for_fullscreen(false, true));
        assert!(!should_bypass_nccalcsize_for_fullscreen(true, false));
        assert!(!should_bypass_nccalcsize_for_fullscreen(false, false));
    }

    #[test]
    fn strip_fullscreen_style_clears_maximize_and_frame_bits() {
        let original = 0x16CF_0000u32 as i32; // WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN | WS_MAXIMIZE | WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX
        let stripped = strip_fullscreen_window_style(original);
        assert_eq!((stripped as u32) & FULLSCREEN_STRIP_STYLE_MASK, 0);
        assert_ne!((stripped as u32) & 0x1000_0000, 0); // WS_VISIBLE preserved

        #[cfg(target_os = "windows")]
        {
            use windows::Win32::UI::WindowsAndMessaging::{
                WS_CAPTION, WS_MAXIMIZE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_THICKFRAME,
            };
            let sdk_mask =
                (WS_MAXIMIZE | WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX).0;
            assert_eq!(FULLSCREEN_STRIP_STYLE_MASK, sdk_mask);
        }
    }

    #[test]
    fn windowposchanging_overrides_rc_work_clamping_to_exact_rc_monitor() {
        let mon = FullscreenMonitorRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };

        #[cfg(target_os = "windows")]
        {
            use windows::Win32::UI::WindowsAndMessaging::{SWP_NOMOVE, SWP_NOSIZE};
            assert_eq!(FULLSCREEN_SWP_NOSIZE, SWP_NOSIZE.0);
            assert_eq!(FULLSCREEN_SWP_NOMOVE, SWP_NOMOVE.0);
        }

        // Delayed tao SWP_ASYNCWINDOWPOS / ShowWindow shrinking height to rcWork (1032) is overridden
        assert_eq!(
            clamp_windowpos_to_fullscreen_rect(0, 0, 0, 1920, 1032, mon),
            Some((0, 0, 1920, 1080))
        );
        // SWP_NOMOVE with shrunk size still restores monitor size while keeping x/y
        assert_eq!(
            clamp_windowpos_to_fullscreen_rect(FULLSCREEN_SWP_NOMOVE, 0, 0, 1920, 1032, mon),
            Some((0, 0, 1920, 1080))
        );
        // SWP_NOSIZE with shifted origin restores monitor origin while keeping cx/cy
        assert_eq!(
            clamp_windowpos_to_fullscreen_rect(FULLSCREEN_SWP_NOSIZE, 12, 24, 1920, 1080, mon),
            Some((0, 0, 1920, 1080))
        );
        // Secondary monitor rect also enforced exactly
        let mon2 = FullscreenMonitorRect {
            left: 1920,
            top: 0,
            right: 4480,
            bottom: 1440,
        };
        assert_eq!(
            clamp_windowpos_to_fullscreen_rect(0, 1920, 0, 2560, 1392, mon2),
            Some((1920, 0, 2560, 1440))
        );
        // Exact rcMonitor match requires no override
        assert_eq!(
            clamp_windowpos_to_fullscreen_rect(0, 1920, 0, 2560, 1440, mon2),
            None
        );
        // Z-order-only (SWP_NOMOVE | SWP_NOSIZE) is left untouched
        assert_eq!(
            clamp_windowpos_to_fullscreen_rect(
                FULLSCREEN_SWP_NOSIZE | FULLSCREEN_SWP_NOMOVE,
                0,
                0,
                0,
                0,
                mon
            ),
            None
        );
        // MINMAXINFO matches full monitor size
        assert_eq!(compute_fullscreen_minmaxinfo(mon2), (0, 0, 2560, 1440));
    }

    #[test]
    fn htmaxbutton_hit_test_uses_reported_rect_with_dpi_and_disables_when_absent() {
        // Omitted, null, or invalid rects disable HTMAXBUTTON completely
        assert_eq!(parse_max_button_rect(None), None);
        assert_eq!(parse_max_button_rect(Some(&json!(null))), None);
        assert_eq!(
            parse_max_button_rect(Some(&json!({ "x": 100, "y": 4, "width": 0, "height": 28 }))),
            None
        );
        assert!(!hit_test_max_button_rect(1200, 14, 1.0, None));

        // Reported rect from AuraCaptionBar / UnifiedIslandBar / Titlebar
        let rect = parse_max_button_rect(Some(&json!({
            "x": 1190,
            "y": 4,
            "width": 32,
            "height": 28
        })))
        .expect("valid maxButtonRect");
        assert_eq!(
            rect,
            MaxButtonRect {
                x: 1190.0,
                y: 4.0,
                width: 32.0,
                height: 28.0
            }
        );

        // At 100% DPI: [1190, 1222) x [4, 32)
        assert!(hit_test_max_button_rect(1190, 4, 1.0, Some(rect)));
        assert!(hit_test_max_button_rect(1205, 18, 1.0, Some(rect)));
        assert!(!hit_test_max_button_rect(1189, 18, 1.0, Some(rect))); // Minimize button neighbor
        assert!(!hit_test_max_button_rect(1222, 18, 1.0, Some(rect))); // Close button neighbor

        // At 150% DPI: [1785, 1833) x [6, 48)
        assert!(hit_test_max_button_rect(1800, 20, 1.5, Some(rect)));
        assert!(!hit_test_max_button_rect(1780, 20, 1.5, Some(rect)));
    }

    #[test]
    fn cross_monitor_windowpos_skips_fullscreen_clamping() {
        let mon1 = FullscreenMonitorRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let mon2 = FullscreenMonitorRect {
            left: 1920,
            top: 0,
            right: 4480,
            bottom: 1440,
        };
        assert!(super::should_clamp_windowpos_for_monitor(mon1, mon1));
        assert!(!super::should_clamp_windowpos_for_monitor(mon1, mon2));
    }

    #[test]
    fn frameless_hit_test_delegates_resize_borders_and_htmaxbutton_to_native_shell() {
        use aether_shell_native::{
            hit_test::{
                HT_BOTTOM, HT_BOTTOMLEFT, HT_BOTTOMRIGHT, HT_CAPTION, HT_CLIENT, HT_LEFT,
                HT_MAXBUTTON, HT_RIGHT, HT_TOP, HT_TOPLEFT, HT_TOPRIGHT,
            },
            hit_test_frameless_window, HitTestResult, ResizeEdge, ShellRect,
        };

        let max_btn = Some(ShellRect::new(1190.0, 4.0, 32.0, 28.0));

        // 8 resize borders at 100% DPI (border = 6px)
        assert_eq!(
            hit_test_frameless_window(2, 2, 1280, 800, 1.0, false, false, max_btn),
            Some(HitTestResult::ResizeBorder(ResizeEdge::TopLeft))
        );
        assert_eq!(
            hit_test_frameless_window(1278, 2, 1280, 800, 1.0, false, false, max_btn),
            Some(HitTestResult::ResizeBorder(ResizeEdge::TopRight))
        );
        assert_eq!(
            hit_test_frameless_window(2, 798, 1280, 800, 1.0, false, false, max_btn),
            Some(HitTestResult::ResizeBorder(ResizeEdge::BottomLeft))
        );
        assert_eq!(
            hit_test_frameless_window(1278, 798, 1280, 800, 1.0, false, false, max_btn),
            Some(HitTestResult::ResizeBorder(ResizeEdge::BottomRight))
        );
        assert_eq!(
            hit_test_frameless_window(2, 400, 1280, 800, 1.0, false, false, max_btn),
            Some(HitTestResult::ResizeBorder(ResizeEdge::Left))
        );
        assert_eq!(
            hit_test_frameless_window(1278, 400, 1280, 800, 1.0, false, false, max_btn),
            Some(HitTestResult::ResizeBorder(ResizeEdge::Right))
        );
        assert_eq!(
            hit_test_frameless_window(640, 2, 1280, 800, 1.0, false, false, max_btn),
            Some(HitTestResult::ResizeBorder(ResizeEdge::Top))
        );
        assert_eq!(
            hit_test_frameless_window(640, 798, 1280, 800, 1.0, false, false, max_btn),
            Some(HitTestResult::ResizeBorder(ResizeEdge::Bottom))
        );

        // HTMAXBUTTON inside caption area (below top 6px resize border)
        assert_eq!(
            hit_test_frameless_window(1205, 18, 1280, 800, 1.0, false, false, max_btn),
            Some(HitTestResult::MaximizeButton)
        );

        // Maximized suppresses all 8 resize borders while preserving HTMAXBUTTON (Windows 11 Snap Layouts)
        for (px, py) in [
            (2, 2),
            (1278, 2),
            (2, 798),
            (1278, 798),
            (2, 400),
            (1278, 400),
            (640, 2),
            (640, 798),
        ] {
            assert_eq!(
                hit_test_frameless_window(px, py, 1280, 800, 1.0, true, false, max_btn),
                None,
                "maximized resize border ({px}, {py}) must be disabled"
            );
        }
        assert_eq!(
            hit_test_frameless_window(1205, 18, 1280, 800, 1.0, true, false, max_btn),
            Some(HitTestResult::MaximizeButton)
        );
        // Even inside top 6px strip, maximized Restore button returns HTMAXBUTTON instead of HTTOP
        assert_eq!(
            hit_test_frameless_window(1205, 4, 1280, 800, 1.0, true, false, max_btn),
            Some(HitTestResult::MaximizeButton)
        );
        // 150% DPI maximized HTMAXBUTTON hit-testing
        assert_eq!(
            hit_test_frameless_window(1800, 20, 1920, 1200, 1.5, true, false, max_btn),
            Some(HitTestResult::MaximizeButton)
        );
        // Absent max_btn (e.g. modal overlay) disables HTMAXBUTTON while maximized
        assert_eq!(
            hit_test_frameless_window(1205, 18, 1280, 800, 1.0, true, false, None),
            None
        );

        // Fullscreen suppresses both resize borders and HTMAXBUTTON
        assert_eq!(
            hit_test_frameless_window(2, 2, 1280, 800, 1.0, false, true, max_btn),
            None
        );
        assert_eq!(
            hit_test_frameless_window(1205, 18, 1280, 800, 1.0, false, true, max_btn),
            None
        );

        // Window subclass gate keeps HTMAXBUTTON enabled when not fullscreen and no overlay is active
        assert!(super::should_allow_max_button_hit_test(false, false, false));
        assert!(!super::should_allow_max_button_hit_test(true, false, false));
        assert!(!super::should_allow_max_button_hit_test(false, true, false));
        assert!(!super::should_allow_max_button_hit_test(false, false, true));

        #[cfg(target_os = "windows")]
        {
            use windows::Win32::UI::WindowsAndMessaging::{
                HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTMAXBUTTON,
                HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT,
            };
            assert_eq!(HT_CLIENT, HTCLIENT as isize);
            assert_eq!(HT_CAPTION, HTCAPTION as isize);
            assert_eq!(HT_MAXBUTTON, HTMAXBUTTON as isize);
            assert_eq!(HT_LEFT, HTLEFT as isize);
            assert_eq!(HT_RIGHT, HTRIGHT as isize);
            assert_eq!(HT_TOP, HTTOP as isize);
            assert_eq!(HT_TOPLEFT, HTTOPLEFT as isize);
            assert_eq!(HT_TOPRIGHT, HTTOPRIGHT as isize);
            assert_eq!(HT_BOTTOM, HTBOTTOM as isize);
            assert_eq!(HT_BOTTOMLEFT, HTBOTTOMLEFT as isize);
            assert_eq!(HT_BOTTOMRIGHT, HTBOTTOMRIGHT as isize);
        }
    }

    #[test]
    fn single_tab_drag_guards_ignore_sibling_focus_descendants_and_active_sizemove() {
        use super::{
            should_abort_drag_on_capture_changed, should_abort_drag_on_killfocus,
            should_expire_single_tab_drag,
        };
        use std::time::Duration;

        // WM_KILLFOCUS: never abort sibling windows, descendant child WebViews, pending drag start, or live move loop
        assert!(!should_abort_drag_on_killfocus(false, false, false, false));
        assert!(!should_abort_drag_on_killfocus(true, false, false, true));
        assert!(!should_abort_drag_on_killfocus(true, false, true, false));
        assert!(!should_abort_drag_on_killfocus(true, true, false, false));
        assert!(should_abort_drag_on_killfocus(true, false, false, false));

        // WM_CAPTURECHANGED: never abort during ReleaseCapture, pending drag start, live sizemove, or capture=NULL
        assert!(!should_abort_drag_on_capture_changed(
            false, false, false, false, true
        ));
        assert!(!should_abort_drag_on_capture_changed(
            true, true, false, false, true
        ));
        assert!(!should_abort_drag_on_capture_changed(
            true, false, false, true, true
        ));
        assert!(!should_abort_drag_on_capture_changed(
            true, false, true, false, true
        ));
        assert!(!should_abort_drag_on_capture_changed(
            true, false, false, false, false
        ));
        assert!(should_abort_drag_on_capture_changed(
            true, false, false, false, true
        ));

        // Timeout applies only before entering Win32 modal move loop; once entered_sizemove=true, long drags stay valid
        assert!(!should_expire_single_tab_drag(
            false,
            Duration::from_secs(5),
            Duration::from_secs(10)
        ));
        assert!(should_expire_single_tab_drag(
            false,
            Duration::from_secs(11),
            Duration::from_secs(10)
        ));
        assert!(!should_expire_single_tab_drag(
            true,
            Duration::from_secs(30),
            Duration::from_secs(10)
        ));
    }

    #[test]
    fn global_launcher_hotkey_id_and_wparam_match() {
        use super::{is_global_launcher_hotkey_wparam, GLOBAL_LAUNCHER_HOTKEY_ID};
        assert_eq!(GLOBAL_LAUNCHER_HOTKEY_ID, 0xAE74);
        assert!(is_global_launcher_hotkey_wparam(0xAE74));
        assert!(!is_global_launcher_hotkey_wparam(0xAE75));
        assert!(!is_global_launcher_hotkey_wparam(0));
    }
}
