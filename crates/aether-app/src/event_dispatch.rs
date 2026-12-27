//! Central `tao` window & `UserEvent` dispatcher routing to `WindowManagerState`.

use crate::events::UserEvent;
use crate::user_event_dispatch::handle_user_event;
use crate::window_manager::{emit_to_chrome, WindowManagerState};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopWindowTarget};
use tao::window::WindowId;

pub fn handle_event(
    event: Event<'_, UserEvent>,
    target: &EventLoopWindowTarget<UserEvent>,
    control_flow: &mut ControlFlow,
    state: &mut WindowManagerState,
) {
    *control_flow = ControlFlow::Wait;

    match event {
        Event::WindowEvent {
            window_id, event, ..
        } => {
            handle_window_event(window_id, event, control_flow, state);
        }
        Event::UserEvent(user_event) => {
            handle_user_event(user_event, target, control_flow, state);
        }
        _ => {}
    }

    if state.exit_armed {
        *control_flow = ControlFlow::Exit;
    }
}

fn should_apply_resized_metrics(width: u32, height: u32, is_minimized: bool) -> bool {
    width > 0 && height > 0 && !is_minimized
}

fn is_fullscreen_active(f11_fullscreen: bool, html_fullscreen: bool) -> bool {
    f11_fullscreen || html_fullscreen
}

pub(crate) fn handle_window_event(
    window_id: WindowId,
    event: WindowEvent<'_>,
    control_flow: &mut ControlFlow,
    state: &mut WindowManagerState,
) {
    match event {
        WindowEvent::Resized(new_size) => {
            if let Some(bw) = state.windows.get_mut(&window_id) {
                let is_min = bw.window.is_minimized();
                if should_apply_resized_metrics(new_size.width, new_size.height, is_min) {
                    let scale = bw.window.scale_factor();
                    let was_minimized = bw.was_minimized;
                    if was_minimized {
                        bw.was_minimized = false;
                        if is_fullscreen_active(bw.engine.f11_fullscreen, bw.engine.html_fullscreen)
                        {
                            crate::window_subclass::sync_borderless_fullscreen_bounds(&bw.window);
                        }
                    }
                    bw.last_chrome_phys = (new_size.width, new_size.height);
                    bw.engine
                        .layout_webviews_with_metrics(&bw.window, new_size, scale);
                    if was_minimized {
                        bw.engine.on_window_focused();
                    }
                } else if is_min {
                    bw.was_minimized = true;
                }
                if let Some(st) = bw.engine.take_throttled_window_state_for_resize(&bw.window) {
                    emit_to_chrome(
                        &bw.chrome_webview,
                        "event:window-state-updated",
                        &serde_json::json!(st),
                    );
                }
            }
        }
        WindowEvent::ScaleFactorChanged {
            scale_factor,
            new_inner_size,
            ..
        } => {
            handle_scale_factor_changed(window_id, scale_factor, *new_inner_size, state);
        }
        WindowEvent::Moved(_) => {
            if let Some(bw) = state.windows.get(&window_id) {
                if is_fullscreen_active(bw.engine.f11_fullscreen, bw.engine.html_fullscreen) {
                    crate::window_subclass::refresh_fullscreen_bounds_if_monitor_changed(
                        &bw.window,
                    );
                }
                bw.engine.notify_visible_webviews_moved();
            }
        }
        WindowEvent::Focused(focused) => {
            if focused {
                state.focused_window_id = Some(window_id);
                state.window_z_order.retain(|&id| id != window_id);
                state.window_z_order.push(window_id);
                if let Some(bw) = state.windows.get(&window_id) {
                    bw.engine.mark_window_activated();
                    bw.engine.on_window_focused();
                    bw.engine.on_window_focus_biometric_touch();
                    let _ = state
                        .proxy
                        .send_event(UserEvent::RestoreWindowFocus(window_id));
                }
            } else if let Some(bw) = state.windows.get_mut(&window_id) {
                bw.engine.on_window_blur_biometric_lock(&bw.window);
            }
            if let Some(bw) = state.windows.get_mut(&window_id) {
                let st = bw.engine.window_state(&bw.window);
                bw.engine.record_immediate_window_state_emit(&st);
                emit_to_chrome(
                    &bw.chrome_webview,
                    "event:window-state-updated",
                    &serde_json::json!(st),
                );
            }
        }
        WindowEvent::CloseRequested => {
            state.close_browser_window(window_id);
            if state.windows.is_empty() {
                *control_flow = ControlFlow::Exit;
            }
        }
        WindowEvent::Destroyed => {
            if state.windows.contains_key(&window_id) {
                state.close_browser_window(window_id);
            }
            state.closing_windows.remove(&window_id);
            if state.windows.is_empty() {
                *control_flow = ControlFlow::Exit;
            }
        }
        _ => {}
    }
}

pub(crate) fn handle_scale_factor_changed(
    window_id: WindowId,
    scale_factor: f64,
    phys: tao::dpi::PhysicalSize<u32>,
    state: &mut WindowManagerState,
) {
    if let Some(bw) = state.windows.get_mut(&window_id) {
        bw.engine.on_scale_factor_changed_prepare();
        if is_fullscreen_active(bw.engine.f11_fullscreen, bw.engine.html_fullscreen) {
            crate::window_subclass::sync_borderless_fullscreen_bounds(&bw.window);
        }
        let target_phys = if phys.width > 0 && phys.height > 0 {
            phys
        } else {
            bw.window.inner_size()
        };
        if target_phys.width > 0 && target_phys.height > 0 {
            bw.last_chrome_phys = (target_phys.width, target_phys.height);
            bw.engine
                .layout_webviews_with_metrics(&bw.window, target_phys, scale_factor);
            bw.engine.apply_cutouts_to_visible(&bw.window);
        }
        bw.engine.notify_visible_webviews_moved();
        let st = bw.engine.window_state(&bw.window);
        bw.engine.record_immediate_window_state_emit(&st);
        emit_to_chrome(
            &bw.chrome_webview,
            "event:window-state-updated",
            &serde_json::json!(st),
        );
        // Reconcile after `tao` finishes Win32 `SetWindowPos` for Win11's `WM_DPICHANGED` suggested rect
        // and WebView2 finishes updating `RasterizationScale`.
        let _ = state
            .proxy
            .send_event(UserEvent::ChromeScaleChanged(window_id));
    }
}

#[cfg(test)]
mod tests {
    use super::{is_fullscreen_active, should_apply_resized_metrics};

    #[test]
    fn resize_and_fullscreen_guards_handle_minimized_and_zero_bounds() {
        assert!(!should_apply_resized_metrics(0, 800, false));
        assert!(!should_apply_resized_metrics(800, 0, false));
        assert!(!should_apply_resized_metrics(800, 600, true));
        assert!(should_apply_resized_metrics(800, 600, false));

        assert!(!is_fullscreen_active(false, false));
        assert!(is_fullscreen_active(true, false));
        assert!(is_fullscreen_active(false, true));
        assert!(is_fullscreen_active(true, true));
    }
}
