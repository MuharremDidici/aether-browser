use super::geometry::MaxButtonRect;
use tao::window::Window;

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

pub fn sync_global_launcher_hotkey(
    _window: &Window,
    _enabled: bool,
    _override_combo: Option<&str>,
) -> bool {
    false
}

pub fn unregister_global_launcher_hotkey() {}
