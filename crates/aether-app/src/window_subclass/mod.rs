//! Win32 frameless resize borders (`WM_NCHITTEST` + `HTMAXBUTTON`), `WM_MOVING`/`WM_EXITSIZEMOVE`
//! single-tab drag subclassing, borderless fullscreen DWM/Taskbar/bounds enforcement,
//! and `ReleaseCapture + SendMessageW(WM_NCLBUTTONDOWN)` native drag.

mod geometry;
mod state;
#[cfg(not(target_os = "windows"))]
mod stub;
#[cfg(target_os = "windows")]
mod win_chrome;
#[cfg(target_os = "windows")]
mod win_fullscreen;
#[cfg(target_os = "windows")]
mod win_subclass;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub use geometry::{
    clamp_windowpos_to_fullscreen_rect, compute_fullscreen_minmaxinfo, hit_test_frameless_client,
    hit_test_max_button_rect, should_bypass_nccalcsize_for_fullscreen,
    should_clamp_windowpos_for_monitor, strip_fullscreen_window_style, FullscreenMonitorRect,
    FULLSCREEN_STRIP_STYLE_MASK, FULLSCREEN_SWP_NOMOVE, FULLSCREEN_SWP_NOSIZE,
    GLOBAL_LAUNCHER_HOTKEY_ID,
};
#[cfg(test)]
pub(crate) use geometry::{
    is_global_launcher_hotkey_wparam, should_abort_drag_on_capture_changed,
    should_abort_drag_on_killfocus, should_allow_max_button_hit_test,
    should_expire_single_tab_drag,
};
pub use geometry::{parse_max_button_rect, MaxButtonRect};
pub use state::{
    consume_pending_single_tab_drag_clear_hwnd, register_active_window_manager,
    reset_pending_single_tab_drag_clear,
};

#[cfg(not(target_os = "windows"))]
pub use stub::{
    clear_window_subclass_state, exit_borderless_fullscreen_win32, get_fullscreen_monitor_size,
    install_frameless_subclasses, is_window_fullscreen, is_window_hwnd, is_window_in_native_drag,
    prepare_borderless_fullscreen, refresh_fullscreen_bounds_if_monitor_changed,
    set_window_max_button_rect, start_native_window_drag, subclass_tab_webview_child,
    sync_borderless_fullscreen_bounds, sync_global_launcher_hotkey,
    unregister_global_launcher_hotkey,
};
#[cfg(target_os = "windows")]
pub use win_chrome::{
    clear_window_subclass_state, set_window_max_button_rect, sync_global_launcher_hotkey,
    unregister_global_launcher_hotkey,
};
#[cfg(target_os = "windows")]
pub use win_fullscreen::{
    exit_borderless_fullscreen_win32, get_fullscreen_monitor_size, is_window_fullscreen,
    prepare_borderless_fullscreen, refresh_fullscreen_bounds_if_monitor_changed,
    sync_borderless_fullscreen_bounds,
};
#[cfg(target_os = "windows")]
pub use win_subclass::{
    install_frameless_subclasses, is_window_hwnd, is_window_in_native_drag,
    start_native_window_drag, subclass_tab_webview_child,
};
