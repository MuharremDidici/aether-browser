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
mod vault_hello;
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

    let data_dir = launch_opts
        .data_dir
        .clone()
        .unwrap_or_else(StorageManager::default_data_dir);
    let _ = std::fs::create_dir_all(&data_dir);
    let runtime =
        app_runtime::AppRuntime::initialize(data_dir, proxy.clone(), external_webview2_args);
    if !runtime.profile_locked {
        instance_bootstrap::show_fatal_error(
            "Aether Browser Profile In Use",
            &format_profile_locked_message(&runtime.data_dir),
        );
        return;
    }

    instance_bootstrap::start_single_instance_pipe_server(
        proxy.clone(),
        launch_opts.data_dir.as_deref(),
    );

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

    // Single event-driven background ticker for coalesced UI/session flushes, telemetry, and hibernation sweeps.
    let tick_proxy = proxy.clone();
    let tick_dirty = Arc::clone(&runtime.shared_coalesced_dirty);
    let tick_telem = Arc::clone(&runtime.shared_telemetry_active);
    let tick_bg_tabs = Arc::clone(&runtime.shared_has_background_tabs);
    let tick_wake = Arc::clone(&runtime.ticker_wake);
    std::thread::spawn(move || {
        let mut last_telemetry = Instant::now();
        let mut last_hibernation = Instant::now();
        let (lock, cvar) = &*tick_wake;
        loop {
            let is_dirty = {
                let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                *guard = false;
                let dirty = tick_dirty.load(Ordering::Acquire);
                let is_telem_active = tick_telem.load(Ordering::Acquire);
                let has_bg_tabs = tick_bg_tabs.load(Ordering::Acquire);
                let wait_dur = next_ticker_wait_duration(
                    dirty,
                    is_telem_active,
                    has_bg_tabs,
                    last_telemetry.elapsed(),
                );
                if wait_dur > Duration::ZERO {
                    let (mut g, _) = cvar
                        .wait_timeout(guard, wait_dur)
                        .unwrap_or_else(|e| e.into_inner());
                    *g = false;
                }
                dirty
            };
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

    let pending_events: RefCell<VecDeque<QueuedMainEvent>> = RefCell::new(VecDeque::new());
    event_loop.run(move |event, target, control_flow| {
        if let Ok(mut state) = mgr_rc.try_borrow_mut() {
            dispatch_event_with_guards(event, target, control_flow, &mut state);
            loop {
                let next = pending_events.borrow_mut().pop_front();
                let Some(queued) = next else {
                    break;
                };
                match queued {
                    QueuedMainEvent::User(ev) => {
                        dispatch_event_with_guards(
                            Event::UserEvent(*ev),
                            target,
                            control_flow,
                            &mut state,
                        );
                    }
                    QueuedMainEvent::Window { window_id, event } => {
                        let lost_focus_wid =
                            matches!(event, WindowEvent::Focused(false)).then_some(window_id);
                        clear_single_tab_drag_if_needed(&mut state, lost_focus_wid);
                        event_dispatch::handle_window_event(
                            window_id,
                            event,
                            control_flow,
                            &mut state,
                        );
                        if state.exit_armed {
                            *control_flow = ControlFlow::Exit;
                        }
                    }
                    QueuedMainEvent::ScaleFactorChanged {
                        window_id,
                        scale_factor,
                        new_inner_size,
                    } => {
                        event_dispatch::handle_scale_factor_changed(
                            window_id,
                            scale_factor,
                            new_inner_size,
                            &mut state,
                        );
                    }
                }
            }
        } else if is_queueable_reentrant_event(&event) {
            enqueue_reentrant_event(&mut pending_events.borrow_mut(), event);
        }
    });
}

#[derive(Debug)]
enum QueuedMainEvent {
    User(Box<UserEvent>),
    Window {
        window_id: tao::window::WindowId,
        event: WindowEvent<'static>,
    },
    ScaleFactorChanged {
        window_id: tao::window::WindowId,
        scale_factor: f64,
        new_inner_size: tao::dpi::PhysicalSize<u32>,
    },
}

fn enqueue_reentrant_event(queue: &mut VecDeque<QueuedMainEvent>, event: Event<'_, UserEvent>) {
    match event {
        Event::UserEvent(user_ev) => {
            queue.push_back(QueuedMainEvent::User(Box::new(user_ev)));
        }
        Event::WindowEvent {
            window_id, event, ..
        } => enqueue_reentrant_window_event(queue, window_id, event),
        _ => {}
    }
}

fn enqueue_reentrant_window_event(
    queue: &mut VecDeque<QueuedMainEvent>,
    window_id: tao::window::WindowId,
    event: WindowEvent<'_>,
) {
    match event {
        WindowEvent::ScaleFactorChanged {
            scale_factor,
            new_inner_size,
        } => {
            let new_size = *new_inner_size;
            queue.retain(|q| {
                !matches!(
                    q,
                    QueuedMainEvent::ScaleFactorChanged { window_id: wid, .. } if *wid == window_id
                )
            });
            queue.push_back(QueuedMainEvent::ScaleFactorChanged {
                window_id,
                scale_factor,
                new_inner_size: new_size,
            });
        }
        WindowEvent::Moved(pos) => {
            if let Some(static_we) = WindowEvent::Moved(pos).to_static() {
                queue.retain(|q| {
                    !matches!(
                        q,
                        QueuedMainEvent::Window {
                            window_id: wid,
                            event: WindowEvent::Moved(_),
                        } if *wid == window_id
                    )
                });
                queue.push_back(QueuedMainEvent::Window {
                    window_id,
                    event: static_we,
                });
            }
        }
        WindowEvent::Resized(size) => {
            if let Some(static_we) = WindowEvent::Resized(size).to_static() {
                queue.retain(|q| {
                    !matches!(
                        q,
                        QueuedMainEvent::Window {
                            window_id: wid,
                            event: WindowEvent::Resized(_),
                        } if *wid == window_id
                    )
                });
                queue.push_back(QueuedMainEvent::Window {
                    window_id,
                    event: static_we,
                });
            }
        }
        other => {
            if let Some(static_we) = other.to_static() {
                queue.push_back(QueuedMainEvent::Window {
                    window_id,
                    event: static_we,
                });
            }
        }
    }
}

fn format_profile_locked_message(data_dir: &std::path::Path) -> String {
    format!(
        "The profile directory \"{}\" is already locked by another running Aether Browser process. Close the other instance and try again.",
        data_dir.display()
    )
}

fn is_critical_window_event(event: &WindowEvent<'_>) -> bool {
    matches!(
        event,
        WindowEvent::Resized(_)
            | WindowEvent::Moved(_)
            | WindowEvent::ScaleFactorChanged { .. }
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

fn clear_single_tab_drag_if_needed(
    state: &mut window_manager::WindowManagerState,
    lost_focus_window_id: Option<tao::window::WindowId>,
) {
    if let Some(pending_hwnd) = window_subclass::consume_pending_single_tab_drag_clear_hwnd() {
        let target_wid = state
            .windows
            .iter()
            .find(|(_, bw)| window_subclass::is_window_hwnd(&bw.window, pending_hwnd))
            .map(|(&wid, _)| wid);
        if let Some(wid) = target_wid {
            if state
                .windows
                .get(&wid)
                .is_some_and(|bw| !window_subclass::is_window_in_native_drag(&bw.window))
            {
                state.clear_single_tab_drag_for_window(wid);
            }
        }
    }
    if let Some(wid) = lost_focus_window_id {
        if state
            .windows
            .get(&wid)
            .is_some_and(|bw| !window_subclass::is_window_in_native_drag(&bw.window))
        {
            state.clear_single_tab_drag_for_window(wid);
        }
    }
}

fn dispatch_event_with_guards(
    event: Event<'_, UserEvent>,
    target: &EventLoopWindowTarget<UserEvent>,
    control_flow: &mut ControlFlow,
    state: &mut window_manager::WindowManagerState,
) {
    let lost_focus_wid = match event {
        Event::WindowEvent {
            window_id,
            event: WindowEvent::Focused(false),
            ..
        } => Some(window_id),
        _ => None,
    };
    clear_single_tab_drag_if_needed(state, lost_focus_wid);
    event_dispatch::handle_event(event, target, control_flow, state);
}

fn adaptive_ticker_sleep_duration(
    dirty: bool,
    telemetry_active: bool,
    has_background_tabs: bool,
) -> Duration {
    if dirty {
        Duration::from_millis(120)
    } else if telemetry_active {
        Duration::from_millis(2_000)
    } else if has_background_tabs {
        Duration::from_millis(20_000)
    } else {
        Duration::from_millis(60_000)
    }
}

fn next_ticker_wait_duration(
    dirty: bool,
    telemetry_active: bool,
    has_background_tabs: bool,
    telemetry_elapsed: Duration,
) -> Duration {
    let base = adaptive_ticker_sleep_duration(dirty, telemetry_active, has_background_tabs);
    if !dirty && telemetry_active {
        base.saturating_sub(telemetry_elapsed)
    } else {
        base
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn ticker_sleep_duration(dirty: bool, telemetry_active: bool) -> Duration {
    adaptive_ticker_sleep_duration(dirty, telemetry_active, true)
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
        adaptive_ticker_sleep_duration, is_critical_window_event, is_queueable_reentrant_event,
        next_ticker_wait_duration, telemetry_tick_interval, ticker_sleep_duration,
    };
    use crate::events::UserEvent;
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};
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
            Duration::from_millis(2_000)
        );
        assert_eq!(
            ticker_sleep_duration(false, false),
            Duration::from_millis(20_000)
        );
    }

    #[test]
    fn adaptive_ticker_sleep_duration_eliminates_idle_cpu_wakeups() {
        assert_eq!(
            adaptive_ticker_sleep_duration(true, false, false),
            Duration::from_millis(120)
        );
        assert_eq!(
            adaptive_ticker_sleep_duration(true, true, true),
            Duration::from_millis(120)
        );
        assert_eq!(
            adaptive_ticker_sleep_duration(false, true, false),
            Duration::from_millis(2_000)
        );
        assert_eq!(
            adaptive_ticker_sleep_duration(false, false, true),
            Duration::from_millis(20_000)
        );
        assert_eq!(
            adaptive_ticker_sleep_duration(false, false, false),
            Duration::from_millis(60_000)
        );
        assert_eq!(
            next_ticker_wait_duration(false, true, false, Duration::from_millis(500)),
            Duration::from_millis(1_500)
        );
        assert_eq!(
            next_ticker_wait_duration(false, true, false, Duration::from_millis(2_500)),
            Duration::ZERO
        );
    }

    #[test]
    fn notify_ticker_wakes_sleeping_condvar_immediately() {
        let wake = Arc::new((Mutex::new(false), Condvar::new()));
        let wake_bg = Arc::clone(&wake);
        let ready = Arc::new((Mutex::new(false), Condvar::new()));
        let ready_bg = Arc::clone(&ready);

        let started = Instant::now();
        let handle = std::thread::spawn(move || {
            let (lock, cvar) = &*wake_bg;
            let guard = lock.lock().unwrap();
            {
                let (rlock, rcvar) = &*ready_bg;
                let mut r = rlock.lock().unwrap();
                *r = true;
                rcvar.notify_one();
            }
            let (mut g, timeout_res) = cvar
                .wait_timeout_while(guard, Duration::from_secs(60), |woken| !*woken)
                .unwrap();
            let was_woken = *g;
            *g = false;
            (was_woken, timeout_res.timed_out())
        });

        {
            let (rlock, rcvar) = &*ready;
            let guard = rlock.lock().unwrap();
            drop(rcvar.wait_while(guard, |r| !*r).unwrap());
        }
        crate::app_runtime::notify_ticker_pair(&wake);

        let (was_woken, timed_out) = handle.join().unwrap();
        assert!(was_woken);
        assert!(!timed_out);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn reentrant_queue_preserves_critical_window_and_user_events() {
        let user_ev: Event<'_, UserEvent> = Event::UserEvent(UserEvent::StartupInit);
        assert!(is_queueable_reentrant_event(&user_ev));

        for critical in [
            WindowEvent::Resized(PhysicalSize::new(800, 600)),
            WindowEvent::Moved(tao::dpi::PhysicalPosition::new(10, 20)),
            WindowEvent::CloseRequested,
            WindowEvent::Destroyed,
            WindowEvent::Focused(false),
        ] {
            assert!(is_critical_window_event(&critical));
        }

        let mut sf_size = PhysicalSize::new(1024, 768);
        assert!(is_critical_window_event(&WindowEvent::ScaleFactorChanged {
            scale_factor: 1.5,
            new_inner_size: &mut sf_size,
        }));

        let dev_id = unsafe { DeviceId::dummy() };
        assert!(!is_critical_window_event(&WindowEvent::CursorLeft {
            device_id: dev_id
        }));

        // Coalesce consecutive Moved/Resized/ScaleFactorChanged events per WindowId
        let wid = unsafe { tao::window::WindowId::dummy() };
        let mut q = std::collections::VecDeque::new();
        super::enqueue_reentrant_window_event(
            &mut q,
            wid,
            WindowEvent::Moved(tao::dpi::PhysicalPosition::new(10, 20)),
        );
        super::enqueue_reentrant_window_event(
            &mut q,
            wid,
            WindowEvent::Moved(tao::dpi::PhysicalPosition::new(30, 40)),
        );
        let mut sf1 = PhysicalSize::new(800, 600);
        super::enqueue_reentrant_window_event(
            &mut q,
            wid,
            WindowEvent::ScaleFactorChanged {
                scale_factor: 1.25,
                new_inner_size: &mut sf1,
            },
        );
        let mut sf2 = PhysicalSize::new(1200, 900);
        super::enqueue_reentrant_window_event(
            &mut q,
            wid,
            WindowEvent::ScaleFactorChanged {
                scale_factor: 1.5,
                new_inner_size: &mut sf2,
            },
        );
        assert_eq!(q.len(), 2);
        assert!(matches!(
            q[0],
            super::QueuedMainEvent::Window {
                event: WindowEvent::Moved(pos),
                ..
            } if pos.x == 30 && pos.y == 40
        ));
        assert!(matches!(
            q[1],
            super::QueuedMainEvent::ScaleFactorChanged {
                scale_factor,
                new_inner_size,
                ..
            } if (scale_factor - 1.5).abs() < f64::EPSILON
                && new_inner_size.width == 1200
                && new_inner_size.height == 900
        ));
        assert!(
            super::format_profile_locked_message(std::path::Path::new("C:\\Data"))
                .contains("C:\\Data")
        );
    }
}
