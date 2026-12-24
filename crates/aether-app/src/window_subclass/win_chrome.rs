use super::geometry::{MaxButtonRect, GLOBAL_LAUNCHER_HOTKEY_ID};
use super::state::{
    ACTIVE_WIN_MGR, FULLSCREEN_STATE, GLOBAL_EVENT_PROXY, GLOBAL_HOTKEY_OWNER_HWND,
    IN_SIZEMOVE_HWNDS, MAX_BUTTON_RECTS, WINDOW_BG_BRUSHES,
};
use crate::compositor;
use crate::events::UserEvent;
use std::cell::Cell;
use tao::platform::windows::WindowExtWindows;
use tao::window::{Window, WindowId};
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, HBRUSH};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    MOD_SHIFT, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::IsWindow;

thread_local! {
    static GLOBAL_HOTKEY_REGISTERED_SPEC: Cell<Option<(u32, u32)>> = const { Cell::new(None) };
}

/// Parses `shortcutOverrides["tools.globalLauncher"]` into a Win32 `(HOT_KEY_MODIFIERS, vk)` pair.
///
/// - `None` (unset override): defaults to `Ctrl+Shift+Space`.
/// - `Some("")` / whitespace (explicitly cleared) or unparseable / bare non-function key: returns `None`
///   so any active global hotkey is unregistered rather than falling back silently.
pub(crate) fn parse_global_launcher_hotkey_binding(
    override_combo: Option<&str>,
) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let Some(raw) = override_combo else {
        return Some((MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, VK_SPACE.0 as u32));
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let combo = crate::webview2_hooks::accelerators::parse_key_combo(trimmed)?;
    let is_function_key = (0x70..=0x87).contains(&combo.vk);
    if !combo.ctrl && !combo.alt && !combo.shift && !is_function_key {
        return None;
    }
    let mut mods = MOD_NOREPEAT;
    if combo.ctrl {
        mods |= MOD_CONTROL;
    }
    if combo.shift {
        mods |= MOD_SHIFT;
    }
    if combo.alt {
        mods |= MOD_ALT;
    }
    Some((mods, combo.vk))
}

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
        GLOBAL_HOTKEY_REGISTERED_SPEC.with(|slot| slot.set(None));
    }
}

/// Registers or unregisters the opt-in Win32 global launcher hotkey, dynamically binding
/// `shortcutOverrides['tools.globalLauncher']` (defaulting to `Ctrl+Shift+Space` when unset,
/// and unregistering when disabled, cleared, or unparseable).
/// Gracefully ignores conflicts when another application already owns the system hotkey.
pub fn sync_global_launcher_hotkey(
    window: &Window,
    enabled: bool,
    override_combo: Option<&str>,
) -> bool {
    let raw = window.hwnd();
    if raw == 0 {
        return false;
    }
    let prev_owner = GLOBAL_HOTKEY_OWNER_HWND.with(|slot| slot.get());
    let prev_spec = GLOBAL_HOTKEY_REGISTERED_SPEC.with(|slot| slot.get());
    let desired = if enabled {
        parse_global_launcher_hotkey_binding(override_combo)
    } else {
        None
    };
    let Some((mods, vk)) = desired else {
        if prev_owner != 0 {
            unregister_hotkey_for_owner_hwnd(prev_owner);
        }
        return false;
    };
    let desired_spec = (mods.0, vk);

    if prev_owner == raw && prev_spec == Some(desired_spec) {
        return true;
    }
    if prev_owner != 0 {
        // SAFETY: `IsWindow` safely checks whether the previously recorded `HWND` is still live.
        let still_alive = unsafe { IsWindow(Some(HWND(prev_owner as *mut _))).as_bool() };
        if still_alive && prev_spec == Some(desired_spec) {
            return true;
        }
        unregister_hotkey_for_owner_hwnd(prev_owner);
    }
    let hwnd = HWND(raw as *mut _);
    // SAFETY: `hwnd` is a live window owned by this thread; registers the global hotkey ID.
    let registered =
        unsafe { RegisterHotKey(Some(hwnd), GLOBAL_LAUNCHER_HOTKEY_ID, mods, vk).is_ok() };
    if registered {
        GLOBAL_HOTKEY_OWNER_HWND.with(|slot| slot.set(raw));
        GLOBAL_HOTKEY_REGISTERED_SPEC.with(|slot| slot.set(Some(desired_spec)));
    } else {
        GLOBAL_HOTKEY_REGISTERED_SPEC.with(|slot| slot.set(None));
        eprintln!(
            "[aether] global launcher hotkey '{}' unavailable (likely held by another app)",
            override_combo.unwrap_or("Ctrl+Shift+Space")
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

#[cfg(test)]
mod tests {
    use super::parse_global_launcher_hotkey_binding;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_SPACE,
    };

    #[test]
    fn parse_global_launcher_hotkey_handles_default_custom_cleared_and_invalid() {
        // Unset override defaults to Ctrl+Shift+Space
        assert_eq!(
            parse_global_launcher_hotkey_binding(None),
            Some((MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, VK_SPACE.0 as u32))
        );
        // Explicitly cleared returns None (unregisters)
        assert_eq!(parse_global_launcher_hotkey_binding(Some("")), None);
        assert_eq!(parse_global_launcher_hotkey_binding(Some("   ")), None);
        // Unparseable or bare unmodified non-function key returns None
        assert_eq!(parse_global_launcher_hotkey_binding(Some("BadKey+")), None);
        assert_eq!(parse_global_launcher_hotkey_binding(Some("A")), None);
        // Custom valid modifier combos and function keys parse accurately
        assert_eq!(
            parse_global_launcher_hotkey_binding(Some("Ctrl+Alt+K")),
            Some((MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, b'K' as u32))
        );
        assert_eq!(
            parse_global_launcher_hotkey_binding(Some("Alt+Space")),
            Some((MOD_ALT | MOD_NOREPEAT, VK_SPACE.0 as u32))
        );
        assert_eq!(
            parse_global_launcher_hotkey_binding(Some("F9")),
            Some((MOD_NOREPEAT, 0x78))
        );
    }
}
