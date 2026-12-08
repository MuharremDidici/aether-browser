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
use tao::event::Event;
use tao::event_loop::EventLoopBuilder;

fn main() {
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

    let external_webview2_args = std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_some();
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
    let runtime = app_runtime::AppRuntime::initialize(data_dir, proxy.clone(), external_webview2_args);

    let mut mgr = window_manager::WindowManagerState::new(
        Arc::clone(&runtime),
        proxy.clone(),
        launch_opts.startup_urls,
    );
    if mgr.create_browser_window(&event_loop, false, None, None).is_none() {
        return;
    }

    let mgr_rc = Rc::new(RefCell::new(mgr));
    window_manager::register_active_window_manager(Rc::clone(&mgr_rc));

    let _ = proxy.send_event(UserEvent::StartupInit);

    // Defer update artifact & orphan private profile process-table sweeps off the startup path.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(3));
        updater::cleanup_stale_update_artifacts();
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
            std::thread::sleep(Duration::from_millis(120));
            if tick_dirty.load(Ordering::Acquire) && tick_proxy.send_event(UserEvent::FlushCoalesced).is_err() {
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

    let pending_user_events: RefCell<VecDeque<UserEvent>> = RefCell::new(VecDeque::new());
    event_loop.run(move |event, target, control_flow| {
        if let Ok(mut state) = mgr_rc.try_borrow_mut() {
            event_dispatch::handle_event(event, target, control_flow, &mut state);
            loop {
                let next = pending_user_events.borrow_mut().pop_front();
                let Some(queued) = next else {
                    break;
                };
                event_dispatch::handle_event(
                    Event::UserEvent(queued),
                    target,
                    control_flow,
                    &mut state,
                );
            }
        } else if let Event::UserEvent(user_event) = event {
            pending_user_events.borrow_mut().push_back(user_event);
        }
    });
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
    use super::telemetry_tick_interval;
    use std::time::Duration;

    #[test]
    fn telemetry_tick_interval_throttles_idle_polling_to_15s() {
        assert_eq!(telemetry_tick_interval(true), Duration::from_secs(2));
        assert_eq!(telemetry_tick_interval(false), Duration::from_secs(15));
    }
}
