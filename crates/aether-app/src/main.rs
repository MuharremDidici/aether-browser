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
mod mcp_bridge;
mod translator;
mod updater;
mod updater_signing;
mod user_event_dispatch;
mod user_event_ops;
mod vault_hello;
mod voice_local;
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
    // SAFETY: `SetDefaultDllDirectories` is a kernel32 FFI taking a plain bitmask of
    // `LOAD_LIBRARY_SEARCH_*` flags at process startup with no pointer arguments.
    unsafe {
        let _ = SetDefaultDllDirectories(
            LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
    }
}

fn main() {
    #[cfg(target_os = "windows")]
    harden_process_dll_search_order();
    #[cfg(not(debug_assertions))]
    std::env::remove_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS");

    let Some(launch_opts) = installer::handle_cli_action_if_needed() else {
        return;
    };
    let cli_overrides = parse_cli_launch_overrides(std::env::args());
    let base_data_dir = resolve_base_data_dir(
        cli_overrides.user_data_dir.as_deref(),
        launch_opts.data_dir.as_deref(),
    );
    let data_dir = resolve_profile_data_dir(&base_data_dir, &cli_overrides.profile_id);
    let custom_pipe_dir =
        resolve_custom_pipe_dir(&cli_overrides, launch_opts.data_dir.as_deref(), &data_dir);

    let forward_urls = build_forward_startup_urls(&launch_opts.startup_urls, &cli_overrides);
    let pwa_payload = build_pwa_window_payload(&cli_overrides);

    if instance_bootstrap::try_forward_to_running_instance(
        &forward_urls,
        launch_opts.new_window || is_pwa_launch(&cli_overrides),
        custom_pipe_dir.as_deref(),
        cli_overrides.pwa_id.as_deref(),
        cli_overrides.workspace_id.as_deref(),
    ) {
        return;
    }

    #[cfg(debug_assertions)]
    let external_webview2_args =
        std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_some();
    #[cfg(not(debug_assertions))]
    let external_webview2_args = false;
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let _ = std::fs::create_dir_all(&data_dir);
    let runtime = app_runtime::AppRuntime::initialize_for_profile(
        base_data_dir,
        data_dir,
        cli_overrides.profile_id.clone(),
        proxy.clone(),
        external_webview2_args,
    );
    if !runtime.profile_locked {
        instance_bootstrap::show_fatal_error(
            "Aether Browser Profile In Use",
            &format_profile_locked_message(&runtime.data_dir),
        );
        return;
    }

    instance_bootstrap::start_single_instance_pipe_server(
        proxy.clone(),
        custom_pipe_dir.as_deref(),
    );

    let initial_ai_posture = runtime
        .storage
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .settings_ref()
        .ai_posture;
    if initial_ai_posture != aether_core::models::AiPosture::Pure {
        runtime.sync_mcp_bridge_for_posture(initial_ai_posture, &proxy);
    }

    let has_pwa_payload = pwa_payload.is_some();
    let (initial_startup_urls, extra_pwa_urls) = if has_pwa_payload {
        let app_url_norm = cli_overrides
            .app_url
            .as_deref()
            .map(|u| u.trim_end_matches('/'));
        let extras: Vec<String> = launch_opts
            .startup_urls
            .into_iter()
            .filter(|u| app_url_norm != Some(u.trim_end_matches('/')))
            .collect();
        (Vec::new(), extras)
    } else {
        (launch_opts.startup_urls, Vec::new())
    };
    let mut mgr = window_manager::WindowManagerState::new(
        Arc::clone(&runtime),
        proxy.clone(),
        initial_startup_urls,
    );
    let Some(initial_win_id) =
        mgr.create_browser_window(&event_loop, false, pwa_payload.as_ref(), None)
    else {
        return;
    };
    if has_pwa_payload && !extra_pwa_urls.is_empty() {
        if let Some(bw) = mgr.windows.get_mut(&initial_win_id) {
            bw.engine.open_startup_urls(&bw.window, &extra_pwa_urls);
        }
    }

    let mgr_rc = Rc::new(RefCell::new(mgr));
    window_manager::register_active_window_manager(Rc::clone(&mgr_rc));

    if !has_pwa_payload {
        let _ = proxy.send_event(UserEvent::StartupInit);
    }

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
                    let deadline = Instant::now() + wait_dur;
                    let (mut g, _) = cvar
                        .wait_timeout_while(guard, wait_dur, |woken| {
                            !*woken && Instant::now() < deadline
                        })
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

#[derive(Debug, Clone, PartialEq, Eq)]
struct CliLaunchOverrides {
    profile_id: String,
    user_data_dir: Option<std::path::PathBuf>,
    app_url: Option<String>,
    pwa_id: Option<String>,
    workspace_id: Option<String>,
}

fn sanitize_cli_launch_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || trimmed.starts_with('-') {
        return None;
    }
    trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .then(|| trimmed.to_string())
}

fn validate_cli_app_url(raw: &str) -> Option<String> {
    aether_core::pwa::validate_public_pwa_url(raw)
        .ok()
        .map(|u| u.to_string())
}

fn is_pwa_launch(cli: &CliLaunchOverrides) -> bool {
    cli.app_url.is_some() || cli.pwa_id.is_some()
}

fn build_pwa_window_payload(cli: &CliLaunchOverrides) -> Option<browser::DetachedWindowPayload> {
    if cli.app_url.is_none() && cli.pwa_id.is_none() {
        return None;
    }
    Some(browser::DetachedWindowPayload {
        url: cli.app_url.clone(),
        workspace_id: cli.workspace_id.clone(),
        pwa_id: cli.pwa_id.clone(),
        is_private: Some(false),
        ..Default::default()
    })
}

fn build_forward_startup_urls(startup_urls: &[String], cli: &CliLaunchOverrides) -> Vec<String> {
    let mut urls = Vec::with_capacity(startup_urls.len() + usize::from(cli.app_url.is_some()));
    if let Some(ref app_url) = cli.app_url {
        urls.push(app_url.clone());
    }
    let app_norm = cli.app_url.as_deref().map(|u| u.trim_end_matches('/'));
    for url in startup_urls {
        if app_norm != Some(url.trim_end_matches('/')) {
            urls.push(url.clone());
        }
    }
    urls
}

fn parse_cli_launch_overrides<I, S>(args: I) -> CliLaunchOverrides
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let raw_vec: Vec<String> = args
        .into_iter()
        .skip(1)
        .map(|s| s.as_ref().trim().to_string())
        .collect();
    let mut profile_id = "default".to_string();
    let mut user_data_dir: Option<std::path::PathBuf> = None;
    let mut app_url: Option<String> = None;
    let mut pwa_id: Option<String> = None;
    let mut workspace_id: Option<String> = None;

    let mut i = 0usize;
    while i < raw_vec.len() {
        let arg = raw_vec[i].as_str();
        let lower = arg.to_ascii_lowercase();
        if let Some((_, val)) = arg.split_once('=') {
            let key = lower.split_once('=').map(|(k, _)| k).unwrap_or("");
            let trimmed = val.trim();
            match key {
                "--profile" if !trimmed.is_empty() => {
                    profile_id = app_runtime::sanitize_profile_id(trimmed);
                }
                "--user-data-dir" if !trimmed.is_empty() && !trimmed.starts_with("--") => {
                    user_data_dir = Some(std::path::PathBuf::from(trimmed));
                }
                "--app" if !trimmed.is_empty() && !trimmed.starts_with("--") => {
                    app_url = validate_cli_app_url(trimmed);
                }
                "--pwa" if !trimmed.is_empty() && !trimmed.starts_with("--") => {
                    pwa_id = sanitize_cli_launch_id(trimmed);
                }
                "--workspace" if !trimmed.is_empty() && !trimmed.starts_with("--") => {
                    workspace_id = sanitize_cli_launch_id(trimmed);
                }
                _ => {}
            }
        } else if lower == "--profile" {
            if let Some(next) = raw_vec.get(i + 1).map(|s| s.trim()) {
                if !next.is_empty() && !next.starts_with("--") {
                    profile_id = app_runtime::sanitize_profile_id(next);
                    i += 1;
                }
            }
        } else if lower == "--user-data-dir" {
            if let Some(next) = raw_vec.get(i + 1).map(|s| s.trim()) {
                if !next.is_empty() && !next.starts_with("--") {
                    user_data_dir = Some(std::path::PathBuf::from(next));
                    i += 1;
                }
            }
        } else if lower == "--app" {
            if let Some(next) = raw_vec.get(i + 1).map(|s| s.trim()) {
                if !next.is_empty() && !next.starts_with("--") {
                    app_url = validate_cli_app_url(next);
                    i += 1;
                }
            }
        } else if lower == "--pwa" {
            if let Some(next) = raw_vec.get(i + 1).map(|s| s.trim()) {
                if !next.is_empty() && !next.starts_with("--") {
                    pwa_id = sanitize_cli_launch_id(next);
                    i += 1;
                }
            }
        } else if lower == "--workspace" {
            if let Some(next) = raw_vec.get(i + 1).map(|s| s.trim()) {
                if !next.is_empty() && !next.starts_with("--") {
                    workspace_id = sanitize_cli_launch_id(next);
                    i += 1;
                }
            }
        }
        i += 1;
    }

    CliLaunchOverrides {
        profile_id,
        user_data_dir,
        app_url,
        pwa_id,
        workspace_id,
    }
}

fn resolve_base_data_dir(
    user_data_dir: Option<&std::path::Path>,
    installer_data_dir: Option<&std::path::Path>,
) -> std::path::PathBuf {
    user_data_dir
        .or(installer_data_dir)
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(StorageManager::default_data_dir)
}

fn resolve_profile_data_dir(
    base_data_dir: &std::path::Path,
    profile_id: &str,
) -> std::path::PathBuf {
    let clean = app_runtime::sanitize_profile_id(profile_id);
    if clean == "default" {
        base_data_dir.to_path_buf()
    } else {
        base_data_dir.join("profiles").join(clean)
    }
}

fn resolve_custom_pipe_dir(
    cli: &CliLaunchOverrides,
    installer_data_dir: Option<&std::path::Path>,
    effective_data_dir: &std::path::Path,
) -> Option<std::path::PathBuf> {
    if cli.user_data_dir.is_some() || cli.profile_id != "default" || installer_data_dir.is_some() {
        Some(effective_data_dir.to_path_buf())
    } else {
        None
    }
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

        // SAFETY: `DeviceId::dummy` is only used inside this unit test to construct a synthetic event.
        let dev_id = unsafe { DeviceId::dummy() };
        assert!(!is_critical_window_event(&WindowEvent::CursorLeft {
            device_id: dev_id
        }));

        // Coalesce consecutive Moved/Resized/ScaleFactorChanged events per WindowId
        // SAFETY: `WindowId::dummy` is only used inside this unit test as an opaque map/queue key.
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

    #[test]
    fn cli_profile_and_user_data_dir_overrides_resolve_cleanly() {
        let def = super::parse_cli_launch_overrides(["aether-browser.exe"]);
        assert_eq!(def.profile_id, "default");
        assert_eq!(def.user_data_dir, None);
        assert_eq!(def.app_url, None);
        assert_eq!(def.pwa_id, None);
        assert_eq!(def.workspace_id, None);

        let parsed = super::parse_cli_launch_overrides([
            "aether-browser.exe",
            "--profile=Work_01",
            "--user-data-dir=C:\\AetherRoot",
            "--unknown-legacy-flag",
        ]);
        assert_eq!(parsed.profile_id, "Work_01");
        assert_eq!(
            parsed.user_data_dir,
            Some(std::path::PathBuf::from("C:\\AetherRoot"))
        );
        assert!(!super::is_pwa_launch(&parsed));
        assert!(super::build_pwa_window_payload(&parsed).is_none());

        let base = super::resolve_base_data_dir(
            parsed.user_data_dir.as_deref(),
            Some(std::path::Path::new("C:\\FallbackDir")),
        );
        assert_eq!(base, std::path::PathBuf::from("C:\\AetherRoot"));
        assert_eq!(
            super::resolve_profile_data_dir(&base, "default"),
            std::path::PathBuf::from("C:\\AetherRoot")
        );
        assert_eq!(
            super::resolve_profile_data_dir(&base, &parsed.profile_id),
            std::path::PathBuf::from("C:\\AetherRoot")
                .join("profiles")
                .join("Work_01")
        );
        assert_eq!(
            super::resolve_profile_data_dir(&base, "../bad!"),
            std::path::PathBuf::from("C:\\AetherRoot")
                .join("profiles")
                .join("bad")
        );
    }

    #[test]
    fn parse_cli_launch_overrides_supports_pwa_flags_and_rejects_unsafe_values() {
        let eq_form = super::parse_cli_launch_overrides([
            "aether-browser.exe",
            "--pwa=pwa-0123abcd",
            "--app=https://linear.app/team",
            "--workspace=ws-work",
        ]);
        assert_eq!(eq_form.pwa_id.as_deref(), Some("pwa-0123abcd"));
        assert_eq!(eq_form.app_url.as_deref(), Some("https://linear.app/team"));
        assert_eq!(eq_form.workspace_id.as_deref(), Some("ws-work"));
        assert!(super::is_pwa_launch(&eq_form));
        let payload = super::build_pwa_window_payload(&eq_form).unwrap();
        assert_eq!(payload.url.as_deref(), Some("https://linear.app/team"));
        assert_eq!(payload.workspace_id.as_deref(), Some("ws-work"));
        assert_eq!(payload.is_private, Some(false));
        assert_eq!(
            super::build_forward_startup_urls(
                &[
                    "https://linear.app/team/".to_string(),
                    "https://docs.example/".to_string(),
                ],
                &eq_form
            ),
            vec![
                "https://linear.app/team".to_string(),
                "https://docs.example/".to_string(),
            ]
        );

        let space_form = super::parse_cli_launch_overrides([
            "aether-browser.exe",
            "--pwa",
            "pwa-fedcba98",
            "--app",
            "https://example.com/app",
            "--workspace",
            "ws_personal.1",
        ]);
        assert_eq!(space_form.pwa_id.as_deref(), Some("pwa-fedcba98"));
        assert_eq!(
            space_form.app_url.as_deref(),
            Some("https://example.com/app")
        );
        assert_eq!(space_form.workspace_id.as_deref(), Some("ws_personal.1"));

        let unsafe_flags = super::parse_cli_launch_overrides([
            "aether-browser.exe",
            "--app=javascript:alert(1)",
            "--pwa=--inject",
            "--workspace=bad space",
        ]);
        assert_eq!(unsafe_flags.app_url, None);
        assert_eq!(unsafe_flags.pwa_id, None);
        assert_eq!(unsafe_flags.workspace_id, None);

        let ssrf_flag = super::parse_cli_launch_overrides([
            "aether-browser.exe",
            "--app",
            "http://127.0.0.1:8080/internal",
        ]);
        assert_eq!(ssrf_flag.app_url, None);
    }
}
