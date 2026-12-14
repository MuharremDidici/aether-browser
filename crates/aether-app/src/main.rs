#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_runtime;
mod assets;
mod browser;
mod compositor;
mod event_dispatch;
mod events;
mod installer;
mod instance_bootstrap;
mod limiter;
mod locale_strings;
mod translator;
mod updater;
mod user_event_dispatch;
mod user_event_ops;
mod webview2_hooks;
mod window_manager;
mod window_subclass;

use aether_core::storage::StorageManager;
use events::UserEvent;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopWindowTarget};

#[cfg(target_os = "windows")]
fn harden_process_dll_search_order() {
    const LOAD_LIBRARY_SEARCH_APPLICATION_DIR: u32 = 0x0000_0200;
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
    #[link(name = "kernel32")]
    extern "system" {
        fn SetDefaultDllDirectories(directory_flags: u32) -> i32;
    }
    unsafe {
        let _ = SetDefaultDllDirectories(
            LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
    }
}

fn main() {
    #[cfg(target_os = "windows")]
    harden_process_dll_search_order();

    let Some(launch_opts) = installer::handle_cli_action_if_needed() else {
        return;
    };

    if instance_bootstrap::try_forward_to_running_instance(
        &launch_opts.startup_urls,
        launch_opts.new_window,
        launch_opts.data_dir.as_deref(),
    ) {
        return;
    }

    let external_webview2_args =
        std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_some();
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    instance_bootstrap::start_single_instance_pipe_server(
        proxy.clone(),
        launch_opts.data_dir.as_deref(),
    );

    let data_dir = launch_opts
        .data_dir
        .unwrap_or_else(StorageManager::default_data_dir);
    let _ = std::fs::create_dir_all(&data_dir);
    let runtime =
        app_runtime::AppRuntime::initialize(data_dir, proxy.clone(), external_webview2_args);

    let mut mgr = window_manager::WindowManagerState::new(
        Arc::clone(&runtime),
        proxy.clone(),
        launch_opts.startup_urls,
    );
    if mgr
        .create_browser_window(&event_loop, false, None, None)
        .is_none()
    {
        return;
    }

    let mgr_rc = Rc::new(RefCell::new(mgr));
    window_manager::register_active_window_manager(Rc::clone(&mgr_rc));

    let _ = proxy.send_event(UserEvent::StartupInit);

    // Defer update artifact & orphan private profile process-table sweeps off the startup path.
    let cleanup_data_dir = runtime.data_dir.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        updater::cleanup_stale_update_artifacts(&cleanup_data_dir);
        limiter::sweep_orphan_private_profiles();
    });

    // Single background ticker for coalesced UI/session flushes, telemetry, and hibernation sweeps.
    let tick_proxy = proxy.clone();
    let tick_dirty = Arc::clone(&runtime.shared_coalesced_dirty);
    let tick_telem = Arc::clone(&runtime.shared_telemetry_active);
    std::thread::spawn(move || {
        let mut last_telemetry = Instant::now();
        let mut last_hibernation = Instant::now();
        loop {
            let is_dirty = tick_dirty.load(Ordering::Acquire);
            let is_telem_active = tick_telem.load(Ordering::Acquire);
            std::thread::sleep(ticker_sleep_duration(is_dirty, is_telem_active));
            if (is_dirty || tick_dirty.load(Ordering::Acquire))
                && tick_proxy.send_event(UserEvent::FlushCoalesced).is_err()
            {
                break;
            }
            let telem_interval = telemetry_tick_interval(tick_telem.load(Ordering::Acquire));
            if last_telemetry.elapsed() >= telem_interval {
                last_telemetry = Instant::now();
                if tick_proxy.send_event(UserEvent::TickTelemetry).is_err() {
                    break;
                }
            }
            if last_hibernation.elapsed() >= Duration::from_secs(20) {
                last_hibernation = Instant::now();
                if tick_proxy.send_event(UserEvent::TickHibernation).is_err() {
                    break;
                }
            }
        }
    });

    let pending_events: RefCell<VecDeque<Event<'static, UserEvent>>> =
        RefCell::new(VecDeque::new());
    event_loop.run(move |event, target, control_flow| {
        if let Ok(mut state) = mgr_rc.try_borrow_mut() {
            dispatch_event_with_guards(event, target, control_flow, &mut state);
            loop {
                let next = pending_events.borrow_mut().pop_front();
                let Some(queued) = next else {
                    break;
                };
                dispatch_event_with_guards(queued, target, control_flow, &mut state);
            }
        } else if is_queueable_reentrant_event(&event) {
            if let Some(static_ev) = event.to_static() {
                pending_events.borrow_mut().push_back(static_ev);
            }
        }
    });
}

fn is_critical_window_event(event: &WindowEvent<'_>) -> bool {
    matches!(
        event,
        WindowEvent::Resized(_)
            | WindowEvent::CloseRequested
            | WindowEvent::Destroyed
            | WindowEvent::Focused(_)
    )
}

fn is_queueable_reentrant_event<T>(event: &Event<'_, T>) -> bool {
    match event {
        Event::UserEvent(_) => true,
        Event::WindowEvent { event, .. } => is_critical_window_event(event),
        _ => false,
    }
}

fn dispatch_event_with_guards(
    event: Event<'_, UserEvent>,
    target: &EventLoopWindowTarget<UserEvent>,
    control_flow: &mut ControlFlow,
    state: &mut window_manager::WindowManagerState,
) {
    let lost_focus = matches!(
        event,
        Event::WindowEvent {
            event: WindowEvent::Focused(false),
            ..
        }
    );
    if window_subclass::consume_pending_single_tab_drag_clear() || lost_focus {
        state.clear_single_tab_drag();
    }
    event_dispatch::handle_event(event, target, control_flow, state);
}

fn ticker_sleep_duration(dirty: bool, _telemetry_active: bool) -> Duration {
    if dirty {
        Duration::from_millis(120)
    } else {
        Duration::from_millis(250)
    }
}

fn telemetry_tick_interval(active: bool) -> Duration {
    if active {
        Duration::from_secs(2)
    } else {
        Duration::from_secs(15)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        is_critical_window_event, is_queueable_reentrant_event, telemetry_tick_interval,
        ticker_sleep_duration,
    };
    use crate::events::UserEvent;
    use std::time::Duration;
    use tao::dpi::PhysicalSize;
    use tao::event::{DeviceId, Event, WindowEvent};

    #[test]
    fn telemetry_tick_interval_throttles_idle_polling_to_15s() {
        assert_eq!(telemetry_tick_interval(true), Duration::from_secs(2));
        assert_eq!(telemetry_tick_interval(false), Duration::from_secs(15));
        assert_eq!(
            ticker_sleep_duration(true, false),
            Duration::from_millis(120)
        );
        assert_eq!(
            ticker_sleep_duration(false, true),
            Duration::from_millis(250)
        );
        assert_eq!(
            ticker_sleep_duration(false, false),
            Duration::from_millis(250)
        );
    }

    #[test]
    fn reentrant_queue_preserves_critical_window_and_user_events() {
        let user_ev: Event<'_, UserEvent> = Event::UserEvent(UserEvent::StartupInit);
        assert!(is_queueable_reentrant_event(&user_ev));

        for critical in [
            WindowEvent::Resized(PhysicalSize::new(800, 600)),
            WindowEvent::CloseRequested,
            WindowEvent::Destroyed,
            WindowEvent::Focused(false),
        ] {
            assert!(is_critical_window_event(&critical));
        }

        let dev_id = unsafe { DeviceId::dummy() };
        assert!(!is_critical_window_event(&WindowEvent::CursorLeft {
            device_id: dev_id
        }));
    }
}
