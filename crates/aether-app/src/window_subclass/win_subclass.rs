use super::geometry::{
    clamp_windowpos_to_fullscreen_rect, compute_fullscreen_minmaxinfo,
    is_global_launcher_hotkey_wparam, should_abort_drag_on_capture_changed,
    should_abort_drag_on_killfocus, should_allow_max_button_hit_test,
    should_bypass_nccalcsize_for_fullscreen, should_clamp_windowpos_for_monitor,
    should_expire_single_tab_drag, MaxButtonRect, FULLSCREEN_SWP_NOMOVE, FULLSCREEN_SWP_NOSIZE,
};
use super::state::{
    reset_pending_single_tab_drag_clear, ACTIVE_WIN_MGR, CANCELLED_SIZEMOVE_HWNDS,
    FULLSCREEN_STATE, GLOBAL_HOTKEY_OWNER_HWND, IN_SIZEMOVE_HWNDS, MAX_BUTTON_RECTS,
    PENDING_CLEAR_SINGLE_TAB_DRAG_HWND, PENDING_DRAG_START_HWND, STARTING_NATIVE_DRAG,
};
use super::win_chrome::{
    clear_cached_bg_brush, dispatch_global_launcher_hotkey, get_or_create_bg_brush,
    unregister_hotkey_for_owner_hwnd,
};
use super::win_fullscreen::{get_fullscreen_rect, is_hwnd_fullscreen, query_monitor_rect_for_rect};
use crate::browser;
use crate::compositor;
use crate::events::UserEvent;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tao::dpi::PhysicalPosition;
use tao::platform::windows::WindowExtWindows;
use tao::window::Window;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{FillRect, ScreenToClient, HDC};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
    VK_ESCAPE,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetClientRect, GetWindow, IsChild, IsIconic, IsWindow, IsWindowVisible, IsZoomed,
    PostMessageW, SetForegroundWindow, ShowWindow, GA_ROOT, GW_CHILD, HTCAPTION, HTMAXBUTTON,
    HTTRANSPARENT, MINMAXINFO, SC_MAXIMIZE, SC_RESTORE, SW_RESTORE, SW_SHOW, WINDOWPOS,
    WM_CANCELMODE, WM_CAPTURECHANGED, WM_ENTERSIZEMOVE, WM_ERASEBKGND, WM_EXITSIZEMOVE,
    WM_GETMINMAXINFO, WM_HOTKEY, WM_KILLFOCUS, WM_MOVING, WM_NCCALCSIZE, WM_NCDESTROY,
    WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE,
    WM_NCMOUSEMOVE, WM_SETFOCUS, WM_SYSCOMMAND, WM_WINDOWPOSCHANGING,
};

const PARENT_SUBCLASS_ID: usize = 0xAE74_0001;
const CHILD_SUBCLASS_ID: usize = 0xAE74_0002;

/// Tracks non-client `HTMAXBUTTON` hover/press state per top-level HWND so HTML `WindowControls`
/// stays visually synchronized while Windows 11 Snap Layouts flyouts remain 100% native.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct MaxButtonNcState {
    hovered: bool,
    pressed: bool,
    tracking_nc_leave: bool,
    last_emitted: (bool, bool),
}

impl MaxButtonNcState {
    fn take_emit_if_changed(&mut self) -> Option<(bool, bool)> {
        let next = (self.hovered, self.pressed);
        if next != self.last_emitted {
            self.last_emitted = next;
            Some(next)
        } else {
            None
        }
    }

    fn on_nc_mouse_move(&mut self, over_max: bool) -> (bool, Option<(bool, bool)>) {
        if over_max {
            let need_track = !self.tracking_nc_leave;
            if need_track {
                self.tracking_nc_leave = true;
            }
            self.hovered = true;
            (need_track, self.take_emit_if_changed())
        } else {
            self.hovered = false;
            self.pressed = false;
            (false, self.take_emit_if_changed())
        }
    }

    fn on_nc_mouse_leave(&mut self) -> Option<(bool, bool)> {
        self.tracking_nc_leave = false;
        self.hovered = false;
        self.pressed = false;
        self.take_emit_if_changed()
    }

    fn on_nc_lbutton_down(&mut self, over_max: bool) -> (bool, bool, Option<(bool, bool)>) {
        if over_max {
            let need_track = !self.tracking_nc_leave;
            if need_track {
                self.tracking_nc_leave = true;
            }
            self.hovered = true;
            self.pressed = true;
            (true, need_track, self.take_emit_if_changed())
        } else {
            self.pressed = false;
            (false, false, self.take_emit_if_changed())
        }
    }

    fn on_nc_lbutton_up(&mut self, over_max: bool) -> (bool, bool, Option<(bool, bool)>) {
        let was_pressed = self.pressed;
        self.pressed = false;
        if over_max {
            if was_pressed {
                // Toggling maximize/restore moves the button out from under the cursor immediately.
                self.hovered = false;
                self.tracking_nc_leave = false;
            } else {
                self.hovered = true;
            }
            (was_pressed, true, self.take_emit_if_changed())
        } else {
            self.hovered = false;
            (false, false, self.take_emit_if_changed())
        }
    }

    fn on_reset(&mut self) -> Option<(bool, bool)> {
        self.hovered = false;
        self.pressed = false;
        self.tracking_nc_leave = false;
        self.take_emit_if_changed()
    }
}

#[inline]
const fn maximize_toggle_syscommand(is_zoomed: bool) -> u32 {
    if is_zoomed {
        SC_RESTORE
    } else {
        SC_MAXIMIZE
    }
}

thread_local! {
    static MAX_BUTTON_NC_STATES: RefCell<HashMap<isize, MaxButtonNcState>> =
        RefCell::new(HashMap::new());
}

fn emit_max_button_hover_state(raw_hwnd: isize, hovered: bool, pressed: bool) {
    ACTIVE_WIN_MGR.with(|slot| {
        if let Some(ref arc) = *slot.borrow() {
            if let Ok(mgr) = arc.try_borrow() {
                if let Some((&window_id, _)) = mgr
                    .windows
                    .iter()
                    .find(|(_, bw)| bw.window.hwnd() == raw_hwnd)
                {
                    let _ = mgr.proxy.send_event(UserEvent::EmitEvent {
                        window_id,
                        channel: "event:max-button-hover".to_string(),
                        payload: serde_json::json!({
                            "hovered": hovered,
                            "pressed": pressed,
                        }),
                    });
                }
            }
        }
    });
}

fn arm_nonclient_mouse_leave_tracking(hwnd: HWND) {
    let mut tme = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE | TME_NONCLIENT,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    // SAFETY: `tme.cbSize` is initialized to the exact struct size and `hwnd` is live.
    unsafe {
        let _ = TrackMouseEvent(&mut tme);
    }
}

fn reset_max_button_nc_state_for_hwnd(raw_hwnd: isize) {
    let emit = MAX_BUTTON_NC_STATES.with(|map| {
        map.borrow_mut()
            .get_mut(&raw_hwnd)
            .and_then(MaxButtonNcState::on_reset)
    });
    if let Some((hovered, pressed)) = emit {
        emit_max_button_hover_state(raw_hwnd, hovered, pressed);
    }
}

fn lparam_screen_pt(lparam: LPARAM) -> (i32, i32) {
    let raw = lparam.0 as u32;
    (
        (raw & 0xFFFF) as i16 as i32,
        ((raw >> 16) & 0xFFFF) as i16 as i32,
    )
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

fn window_hit_test_flags(raw_hwnd: isize) -> (bool, Option<MaxButtonRect>) {
    if is_hwnd_fullscreen(raw_hwnd) {
        return (true, None);
    }
    let max_btn_rect = MAX_BUTTON_RECTS.with(|map| map.borrow().get(&raw_hwnd).copied().flatten());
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
            if should_bypass_nccalcsize_for_fullscreen(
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
        WM_NCMOUSEMOVE => {
            let raw_hwnd = hwnd.0 as isize;
            let over_max = wparam.0 == HTMAXBUTTON as usize;
            let (need_track, emit) = MAX_BUTTON_NC_STATES.with(|map| {
                let mut guard = map.borrow_mut();
                if !over_max && !guard.contains_key(&raw_hwnd) {
                    return (false, None);
                }
                guard
                    .entry(raw_hwnd)
                    .or_default()
                    .on_nc_mouse_move(over_max)
            });
            if need_track {
                arm_nonclient_mouse_leave_tracking(hwnd);
            }
            if let Some((hovered, pressed)) = emit {
                emit_max_button_hover_state(raw_hwnd, hovered, pressed);
            }
            // Fall through to DefSubclassProc so Windows 11 Snap Layouts flyout triggers natively.
        }
        WM_NCMOUSELEAVE => {
            let raw_hwnd = hwnd.0 as isize;
            let emit = MAX_BUTTON_NC_STATES.with(|map| {
                map.borrow_mut()
                    .get_mut(&raw_hwnd)
                    .and_then(MaxButtonNcState::on_nc_mouse_leave)
            });
            if let Some((hovered, pressed)) = emit {
                emit_max_button_hover_state(raw_hwnd, hovered, pressed);
            }
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
            let raw_hwnd = hwnd.0 as isize;
            let over_max = wparam.0 == HTMAXBUTTON as usize;
            let (consume, need_track, emit) = MAX_BUTTON_NC_STATES.with(|map| {
                let mut guard = map.borrow_mut();
                if !over_max && !guard.contains_key(&raw_hwnd) {
                    return (false, false, None);
                }
                guard
                    .entry(raw_hwnd)
                    .or_default()
                    .on_nc_lbutton_down(over_max)
            });
            if need_track {
                arm_nonclient_mouse_leave_tracking(hwnd);
            }
            if let Some((hovered, pressed)) = emit {
                emit_max_button_hover_state(raw_hwnd, hovered, pressed);
            }
            if consume {
                // Return 0 to prevent DefWindowProc from entering a classic caption modal loop
                // on a frameless window while preserving WM_NCLBUTTONUP delivery.
                return LRESULT(0);
            }
        }
        WM_NCLBUTTONUP => {
            let raw_hwnd = hwnd.0 as isize;
            let over_max = wparam.0 == HTMAXBUTTON as usize;
            let (toggle_maximize, consume, emit) = MAX_BUTTON_NC_STATES.with(|map| {
                let mut guard = map.borrow_mut();
                if !over_max && !guard.contains_key(&raw_hwnd) {
                    return (false, false, None);
                }
                guard
                    .entry(raw_hwnd)
                    .or_default()
                    .on_nc_lbutton_up(over_max)
            });
            if let Some((hovered, pressed)) = emit {
                emit_max_button_hover_state(raw_hwnd, hovered, pressed);
            }
            if toggle_maximize {
                let cmd = maximize_toggle_syscommand(IsZoomed(hwnd).as_bool());
                let _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(cmd as usize), LPARAM(0));
            }
            if consume {
                return LRESULT(0);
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
            reset_max_button_nc_state_for_hwnd(raw_hwnd);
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
            if !focus_to_descendant {
                reset_max_button_nc_state_for_hwnd(raw_hwnd);
            }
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
            if lost_to_unrelated {
                reset_max_button_nc_state_for_hwnd(raw_hwnd);
            }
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
            let cancelled = CANCELLED_SIZEMOVE_HWNDS.with(|set| set.borrow().contains(&raw_hwnd));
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
                                } else if let Some((cx, cy)) = browser::get_cursor_screen_pos() {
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
                            } else if let Some(drag) =
                                mgr.take_single_tab_drag_for_window(wid, Duration::from_secs(10))
                            {
                                mgr.complete_single_tab_drop(drag.window_id, &drag.tab_id);
                            }
                        }
                    }
                }
            });
        }
        WM_HOTKEY => {
            if is_global_launcher_hotkey_wparam(wparam.0) {
                let raw = hwnd.0 as isize;
                // SAFETY: `hwnd` is the live subclassed window receiving `WM_HOTKEY`.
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
            MAX_BUTTON_NC_STATES.with(|map| {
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
                && should_bypass_nccalcsize_for_fullscreen(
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

#[cfg(test)]
mod tests {
    use super::{maximize_toggle_syscommand, MaxButtonNcState};
    use windows::Win32::UI::WindowsAndMessaging::{SC_MAXIMIZE, SC_RESTORE};

    #[test]
    fn htmaxbutton_nc_state_tracks_hover_dedup_press_click_and_leave() {
        let mut st = MaxButtonNcState::default();

        // First hover over HTMAXBUTTON arms TME_NONCLIENT|TME_LEAVE and emits once
        assert_eq!(st.on_nc_mouse_move(true), (true, Some((true, false))));
        // Subsequent moves inside HTMAXBUTTON do not re-arm tracking or spam IPC
        assert_eq!(st.on_nc_mouse_move(true), (false, None));

        // Left button down over HTMAXBUTTON consumes message and sets pressed=true
        assert_eq!(
            st.on_nc_lbutton_down(true),
            (true, false, Some((true, true)))
        );

        // Matching left button up over HTMAXBUTTON triggers maximize toggle, clears hover/press, consumes
        assert_eq!(
            st.on_nc_lbutton_up(true),
            (true, true, Some((false, false)))
        );

        // Stray button up without prior button down does NOT toggle maximize
        assert_eq!(
            st.on_nc_lbutton_up(true),
            (false, true, Some((true, false)))
        );

        // Moving onto another NC area (e.g. HTCAPTION) clears hover immediately
        assert_eq!(st.on_nc_mouse_move(false), (false, Some((false, false))));
        assert_eq!(st.on_nc_mouse_move(false), (false, None));

        // Hover -> press -> leave (e.g. moving into Snap Layouts flyout or client area) resets cleanly
        assert_eq!(st.on_nc_mouse_move(true), (true, Some((true, false))));
        assert_eq!(
            st.on_nc_lbutton_down(true),
            (true, false, Some((true, true)))
        );
        assert_eq!(st.on_nc_mouse_leave(), Some((false, false)));
        assert_eq!(st.on_nc_mouse_leave(), None);
        // After leave, button up over HTMAXBUTTON cannot fire stale click
        assert_eq!(
            st.on_nc_lbutton_up(true),
            (false, true, Some((true, false)))
        );

        // Focus loss / cancel mode resets cleanly
        assert_eq!(st.on_reset(), Some((false, false)));
        assert_eq!(st.on_reset(), None);

        // Maximize vs Restore syscommand mapping
        assert_eq!(maximize_toggle_syscommand(false), SC_MAXIMIZE);
        assert_eq!(maximize_toggle_syscommand(true), SC_RESTORE);
    }
}
