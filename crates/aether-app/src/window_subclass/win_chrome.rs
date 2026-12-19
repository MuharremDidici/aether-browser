use super::geometry::{MaxButtonRect, GLOBAL_LAUNCHER_HOTKEY_ID};
use super::state::{
    ACTIVE_WIN_MGR, FULLSCREEN_STATE, GLOBAL_EVENT_PROXY, GLOBAL_HOTKEY_OWNER_HWND,
    IN_SIZEMOVE_HWNDS, MAX_BUTTON_RECTS, WINDOW_BG_BRUSHES,
};
use crate::compositor;
use crate::events::UserEvent;
use tao::platform::windows::WindowExtWindows;
use tao::window::{Window, WindowId};
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, HBRUSH};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::IsWindow;

pub fn set_window_max_button_rect(window: &Window, rect: Option<MaxButtonRect>) {
    let raw = window.hwnd();
    MAX_BUTTON_RECTS.with(|map| {
        map.borrow_mut().insert(raw, rect);
    });
}

pub(super) fn get_or_create_bg_brush(raw: isize, colorref: u32) -> HBRUSH {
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

pub(super) fn clear_cached_bg_brush(raw: isize) {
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

pub(super) fn unregister_hotkey_for_owner_hwnd(raw: isize) {
    if raw != 0 {
        // SAFETY: Calls `UnregisterHotKey` for the hotkey ID owned by `raw` on the UI thread.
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
        // SAFETY: `IsWindow` safely checks whether the previously recorded `HWND` is still live.
        let still_alive = unsafe { IsWindow(Some(HWND(prev_owner as *mut _))).as_bool() };
        if still_alive {
            return true;
        }
        unregister_hotkey_for_owner_hwnd(prev_owner);
    }
    let hwnd = HWND(raw as *mut _);
    // SAFETY: `hwnd` is a live window owned by this thread; registers the global hotkey ID.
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

pub(super) fn dispatch_global_launcher_hotkey(raw_hwnd: isize) {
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
