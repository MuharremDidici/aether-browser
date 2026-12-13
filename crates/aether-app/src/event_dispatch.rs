//! Central `tao` window & `UserEvent` dispatcher routing to `WindowManagerState`.

use crate::events::UserEvent;
use crate::user_event_dispatch::handle_user_event;
use crate::webview2_hooks;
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
        Event::WindowEvent { window_id, event, .. } => {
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

fn handle_window_event(
    window_id: WindowId,
    event: WindowEvent<'_>,
    control_flow: &mut ControlFlow,
    state: &mut WindowManagerState,
) {
    match event {
        WindowEvent::Resized(new_size) => {
            if let Some(bw) = state.windows.get_mut(&window_id) {
                let is_min = bw.window.is_minimized();
                if new_size.width > 0 && new_size.height > 0 && !is_min {
                    let scale = bw.window.scale_factor();
                    let was_minimized = bw.was_minimized;
                    if was_minimized {
                        bw.was_minimized = false;
                        if bw.engine.f11_fullscreen || bw.engine.html_fullscreen {
                            crate::window_subclass::sync_borderless_fullscreen_bounds(&bw.window);
                        }
                    }
                    if bw.last_chrome_phys != (new_size.width, new_size.height) {
                        webview2_hooks::sync_webview_to_client_rect(
                            &bw.chrome_webview,
                            new_size.width,
                            new_size.height,
                        );
                        bw.last_chrome_phys = (new_size.width, new_size.height);
                    }
                    bw.engine
                        .layout_webviews_with_metrics(&bw.window, new_size, scale);
                    if was_minimized {
                        bw.engine.on_window_focused();
                    }
                } else if is_min {
                    bw.was_minimized = true;
                }
                let st = bw.engine.window_state(&bw.window);
                emit_to_chrome(
                    &bw.chrome_webview,
                    "event:window-state-updated",
                    &serde_json::json!(st),
                );
            }
        }
        WindowEvent::ScaleFactorChanged {
            scale_factor,
            new_inner_size,
            ..
        } => {
            if let Some(bw) = state.windows.get_mut(&window_id) {
                if bw.engine.f11_fullscreen || bw.engine.html_fullscreen {
                    crate::window_subclass::sync_borderless_fullscreen_bounds(&bw.window);
                }
                let phys = *new_inner_size;
                if phys.width > 0 && phys.height > 0 {
                    webview2_hooks::sync_webview_to_client_rect(
                        &bw.chrome_webview,
                        phys.width,
                        phys.height,
                    );
                    bw.last_chrome_phys = (phys.width, phys.height);
                    bw.engine
                        .layout_webviews_with_metrics(&bw.window, phys, scale_factor);
                }
                let st = bw.engine.window_state(&bw.window);
                emit_to_chrome(
                    &bw.chrome_webview,
                    "event:window-state-updated",
                    &serde_json::json!(st),
                );
            }
        }
        WindowEvent::Moved(_) => {
            if let Some(bw) = state.windows.get(&window_id) {
                if bw.engine.f11_fullscreen || bw.engine.html_fullscreen {
                    crate::window_subclass::refresh_fullscreen_bounds_if_monitor_changed(&bw.window);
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
                    let _ = state.proxy.send_event(UserEvent::RestoreWindowFocus(window_id));
                }
            }
            if let Some(bw) = state.windows.get(&window_id) {
                let st = bw.engine.window_state(&bw.window);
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
