#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assets;
mod browser;
mod events;
mod installer;
mod limiter;
mod translator;
mod updater;
mod webview2_hooks;

use aether_core::models::{BrowserSettings, APP_VERSION};
use aether_core::storage::StorageManager;
use aether_tunnel::{
    TunnelManager, TunnelMode, TunnelRuntimeConfig, DEFAULT_PREFERRED_PROXY_PORT,
};
use browser::{BrowserEngine, IpcReply};
use events::UserEvent;
use sha2::{Digest, Sha256};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon, WindowBuilder};
use wry::{WebContext, WebViewBuilder};

fn arm_exit_watchdog() {
    static WATCHDOG_ARMED: AtomicBool = AtomicBool::new(false);
    if WATCHDOG_ARMED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = thread::Builder::new()
        .name("aether-exit-watchdog".into())
        .spawn(|| {
            thread::sleep(Duration::from_secs(2));
            std::process::exit(0);
        });
}

fn probe_tcp_loopback(port: u16) -> bool {
    if port == 0 {
        return false;
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(120)).is_ok()
}

fn discover_live_aether_proxy_port(data_dir: &Path) -> Option<u16> {
    let current_pid = std::process::id();
    let record = browser::read_active_proxy_record(data_dir);

    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());

    if let Some(rec) = record {
        if rec.pid != current_pid && rec.port > 0 {
            let pid_alive = sys.process(Pid::from_u32(rec.pid)).is_some();
            if pid_alive && probe_tcp_loopback(rec.port) {
                return Some(rec.port);
            }
            let _ = std::fs::remove_file(browser::active_proxy_record_path(data_dir));
        }
    }

    let another_running = sys.processes().iter().any(|(pid, proc_info)| {
        pid.as_u32() != current_pid
            && proc_info
                .name()
                .to_string_lossy()
                .to_ascii_lowercase()
                .starts_with("aether-browser")
    });

    if another_running && probe_tcp_loopback(DEFAULT_PREFERRED_PROXY_PORT) {
        return Some(DEFAULT_PREFERRED_PROXY_PORT);
    }

    None
}

fn chrome_args_fingerprint(chrome_args: &str) -> String {
    let digest = Sha256::digest(chrome_args.as_bytes());
    format!(
        "{:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3]
    )
}

fn resolve_chrome_webview_data_dir(chrome_args: &str) -> PathBuf {
    let suffix = chrome_args_fingerprint(chrome_args);
    let primary = StorageManager::default_data_dir().join(format!("webview-chrome-{suffix}"));
    if std::fs::create_dir_all(&primary).is_ok() {
        return primary;
    }
    let fallback = std::env::temp_dir().join(format!("aether-browser-webview-chrome-{suffix}"));
    let _ = std::fs::create_dir_all(&fallback);
    fallback
}

fn load_window_icon() -> Option<Icon> {
    const ICON_RGBA: &[u8] = include_bytes!("../../../assets/aether-icon-64.rgba");
    Icon::from_rgba(ICON_RGBA.to_vec(), 64, 64).ok()
}

fn show_fatal_error(title: &str, message: &str) {
    #[cfg(target_os = "windows")]
    {
        use windows::core::HSTRING;
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let title_h = HSTRING::from(title);
        let msg_h = HSTRING::from(message);
        unsafe {
            let _ = MessageBoxW(None, &msg_h, &title_h, MB_OK | MB_ICONERROR);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        eprintln!("{title}: {message}");
    }
}

fn resolve_ipc_in_chrome(
    chrome_webview: &wry::WebView,
    id: &str,
    ok: bool,
    payload: &serde_json::Value,
) {
    if id.is_empty() {
        return;
    }
    let msg_json = webview2_hooks::format_ipc_response_json(id, ok, payload);
    if webview2_hooks::post_chrome_json(chrome_webview, &msg_json) {
        return;
    }
    let id_json = serde_json::to_string(id).unwrap_or_else(|_| "\"\"".into());
    let payload_json = serde_json::to_string(payload).unwrap_or_else(|_| "null".into());
    let js = format!(
        "window.__aetherResolve && window.__aetherResolve({}, {}, {});",
        id_json, ok, payload_json
    );
    let _ = chrome_webview.evaluate_script(&js);
}

fn emit_to_chrome(chrome_webview: &wry::WebView, channel: &str, payload: &serde_json::Value) {
    if webview2_hooks::post_chrome_event(chrome_webview, channel, payload) {
        return;
    }
    let ch_json = serde_json::to_string(channel).unwrap_or_else(|_| "\"\"".into());
    let payload_json = serde_json::to_string(payload).unwrap_or_else(|_| "null".into());
    let js = format!(
        "window.__aetherEmit && window.__aetherEmit({}, {});",
        ch_json, payload_json
    );
    let _ = chrome_webview.evaluate_script(&js);
}

fn load_startup_settings() -> (PathBuf, BrowserSettings) {
    let data_dir = StorageManager::default_data_dir();
    let settings_path = data_dir.join("settings.json");
    let settings: BrowserSettings = std::fs::read_to_string(&settings_path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    (data_dir, settings)
}

fn apply_webview2_browser_args(args: &str, external_override: bool) {
    if external_override {
        return;
    }
    if args.is_empty() {
        std::env::remove_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS");
    } else {
        std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", args);
    }
}

fn main() {
    let external_webview2_args = std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_some();
    let Some(launch_opts) = installer::handle_cli_action_if_needed() else {
        return;
    };
    let startup_urls = launch_opts.startup_urls;
    let is_secondary_window = launch_opts.new_window;
    let parent_tunnel_port: Option<u16> = if is_secondary_window {
        let raw = std::env::var(browser::PARENT_TUNNEL_PORT_ENV).ok();
        std::env::remove_var(browser::PARENT_TUNNEL_PORT_ENV);
        raw.and_then(|s| s.trim().parse::<u16>().ok())
            .filter(|p| *p > 0)
    } else {
        std::env::remove_var(browser::PARENT_TUNNEL_PORT_ENV);
        None
    };
    let detached_payload: Option<browser::DetachedWindowPayload> = if is_secondary_window {
        let raw = std::env::var(browser::LAUNCH_PAYLOAD_ENV).ok();
        std::env::remove_var(browser::LAUNCH_PAYLOAD_ENV);
        raw.and_then(|s| serde_json::from_str::<browser::DetachedWindowPayload>(&s).ok())
    } else {
        None
    };

    // Clean up any leftover self-update scripts / .old binaries from a prior update
    updater::cleanup_stale_update_artifacts();

    // Sweep any stale ephemeral private profile dirs left behind by a prior crash
    let _ = limiter::sweep_orphan_private_profiles();

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let (data_dir, startup_settings) = load_startup_settings();
    let shared_existing_port = parent_tunnel_port.or_else(|| discover_live_aether_proxy_port(&data_dir));
    let effective_secondary = is_secondary_window || shared_existing_port.is_some();

    let clean_tunnel_cfg = startup_settings.tunnel.clone().sanitized();
    let initial_tunnel_mode = if clean_tunnel_cfg.auto_connect_on_start {
        TunnelMode::parse_str(&clean_tunnel_cfg.mode).unwrap_or(TunnelMode::Off)
    } else {
        TunnelMode::Off
    };
    let runtime_tunnel_cfg = TunnelRuntimeConfig {
        mode: initial_tunnel_mode.as_str().to_string(),
        auto_connect_on_start: clean_tunnel_cfg.auto_connect_on_start,
        dpi_split_sni: clean_tunnel_cfg.dpi_split_sni,
        dpi_chunk_size: clean_tunnel_cfg.dpi_chunk_size,
        block_lan_in_tor: clean_tunnel_cfg.block_lan_in_tor,
    };
    let preferred_port = if shared_existing_port.is_none() {
        Some(DEFAULT_PREFERRED_PROXY_PORT)
    } else {
        None
    };
    let tunnel_proxy = proxy.clone();
    let tunnel_manager = TunnelManager::start_with_preferred_port(
        &data_dir,
        initial_tunnel_mode,
        runtime_tunnel_cfg,
        startup_settings.shield.doh_provider.clone(),
        startup_settings.shield.doh_custom_url.clone(),
        Arc::new(move |status| {
            let _ = tunnel_proxy.send_event(UserEvent::TunnelStatusChanged(status));
        }),
        preferred_port,
    )
    .ok()
    .map(Arc::new);
    let tunnel_proxy_port = tunnel_manager
        .as_ref()
        .map(|mgr| mgr.proxy_port())
        .unwrap_or(0);
    let effective_tab_proxy_port = shared_existing_port.unwrap_or(tunnel_proxy_port);

    if let Some(shared_port) = shared_existing_port {
        if let Some(ref mgr) = tunnel_manager {
            let adopt_dir = data_dir.clone();
            mgr.adopt_port_when_free(
                shared_port,
                Arc::new(move |adopted_port| {
                    browser::write_active_proxy_record(
                        &adopt_dir,
                        std::process::id(),
                        adopted_port,
                    );
                }),
            );
        }
    } else if tunnel_proxy_port > 0 {
        browser::write_active_proxy_record(&data_dir, std::process::id(), tunnel_proxy_port);
    }

    // Chrome UI (`aether://localhost`) must never be routed through the tunnel proxy and uses a
    // flag-fingerprinted profile directory so stale/other instances never trigger ERROR_INVALID_STATE.
    let chrome_args = webview2_hooks::build_chromium_hardening_args(
        &startup_settings.shield,
        startup_settings.eco.hardware_acceleration,
        0,
    );
    apply_webview2_browser_args(&chrome_args, external_webview2_args);

    let window = match WindowBuilder::new()
        .with_title("Aether Browser")
        .with_window_icon(load_window_icon())
        .with_decorations(false)
        .with_inner_size(LogicalSize::new(1400.0, 900.0))
        .with_min_inner_size(LogicalSize::new(760.0, 520.0))
        .build(&event_loop)
    {
        Ok(w) => w,
        Err(e) => {
            show_fatal_error(
                "Aether Browser Startup Error",
                &format!("Failed to create native window: {e}"),
            );
            return;
        }
    };

    if let Some(ref payload) = detached_payload {
        if let (Some(sx), Some(sy)) = (payload.screen_x, payload.screen_y) {
            browser::position_window_at_point(&window, sx, sy, payload.width, payload.height);
        } else {
            if let Ok(pos) = window.outer_position() {
                window.set_outer_position(tao::dpi::PhysicalPosition::new(
                    pos.x.saturating_add(32),
                    pos.y.saturating_add(32),
                ));
            }
            browser::clamp_window_to_monitor(&window, false);
        }
    } else if is_secondary_window {
        if let Ok(pos) = window.outer_position() {
            window.set_outer_position(tao::dpi::PhysicalPosition::new(
                pos.x.saturating_add(32),
                pos.y.saturating_add(32),
            ));
        }
        browser::clamp_window_to_monitor(&window, false);
    } else {
        browser::clamp_window_to_monitor(&window, false);
    }
    let initial_phys = window.inner_size();

    let ipc_proxy = proxy.clone();
    let chrome_data_dir = resolve_chrome_webview_data_dir(&chrome_args);
    let mut chrome_web_context = WebContext::new(Some(chrome_data_dir));
    let chrome_webview = match WebViewBuilder::with_web_context(&mut chrome_web_context)
        .with_custom_protocol("aether".into(), |_webview_id, request| {
            assets::handle_aether_protocol(&request.uri().to_string())
        })
        .with_url("aether://localhost/index.html")
        .with_navigation_handler(|uri| assets::is_allowed_chrome_uri(&uri))
        .with_ipc_handler(move |request| {
            let origin_uri = request.uri().to_string();
            if assets::is_allowed_chrome_uri(&origin_uri) {
                let _ = ipc_proxy.send_event(UserEvent::IpcRequest(request.body().to_string()));
            }
        })
        .with_bounds(wry::Rect {
            position: wry::dpi::PhysicalPosition::new(0, 0).into(),
            size: wry::dpi::PhysicalSize::new(
                initial_phys.width.max(1),
                initial_phys.height.max(1),
            )
            .into(),
        })
        .build_as_child(&window)
    {
        Ok(wv) => wv,
        Err(e) => {
            show_fatal_error(
                "Aether Browser Startup Error",
                &format!(
                    "Failed to initialize Microsoft Edge WebView2 runtime.\n\
                     Please ensure WebView2 Runtime is installed.\n\nDetails: {e}"
                ),
            );
            return;
        }
    };

    webview2_hooks::sync_webview_to_client_rect(
        &chrome_webview,
        initial_phys.width,
        initial_phys.height,
    );

    // Hook global browser keyboard shortcuts on the Chrome UI WebView as well
    webview2_hooks::attach_accelerator_keys(&chrome_webview, proxy.clone());

    // Now that the Chrome UI WebView has been created without a proxy, apply the Aether Tunnel
    // loopback proxy flags for all content tab WebView2 environments created next.
    let tab_args = webview2_hooks::build_chromium_hardening_args(
        &startup_settings.shield,
        startup_settings.eco.hardware_acceleration,
        effective_tab_proxy_port,
    );
    apply_webview2_browser_args(&tab_args, external_webview2_args);

    let mut engine = BrowserEngine::new_with_mode(
        proxy.clone(),
        effective_secondary,
        tunnel_manager.clone(),
    );
    engine.set_effective_proxy_port(effective_tab_proxy_port);
    let initial_theme = engine.effective_theme_for_workspace(&engine.active_workspace_id);
    webview2_hooks::set_preferred_color_scheme(&chrome_webview, &initial_theme);
    let mut pending_startup_urls = Some(startup_urls);
    let mut pending_detached_payload = detached_payload;
    let _ = proxy.send_event(UserEvent::StartupInit);

    if !effective_secondary && engine.auto_check_updates_enabled() {
        let upd_proxy = proxy.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(8));
            let res = updater::check_for_updates(APP_VERSION);
            if res.status == "available" {
                let _ = upd_proxy.send_event(UserEvent::AppUpdateStateChanged(res));
            }
        });
    }

    // Idle/minimized-aware background ticker:
    // - Active: 250ms coalesced event flush (only when dirty!), 1.75s targeted telemetry when
    //   `aether://performance` or Eco popover is active (6s when idle/hidden), 15s suspend/hibernation sweep
    // - Minimized: deep 1s sleep, skips UI flush & telemetry, keeps 30s hibernation + vault auto-lock sweep
    let is_minimized = Arc::new(AtomicBool::new(window.is_minimized()));
    let ticker_minimized = is_minimized.clone();
    let coalesced_dirty = engine.coalesced_dirty_flag();
    let telemetry_active = engine.telemetry_active_flag();
    let tick_proxy = proxy.clone();
    thread::spawn(move || {
        let mut active_ticks = 0u64;
        let mut ticks_since_telemetry = 0u64;
        let mut idle_secs = 0u64;
        loop {
            if ticker_minimized.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_secs(1));
                idle_secs += 1;
                if idle_secs.is_multiple_of(2)
                    && coalesced_dirty.load(Ordering::Acquire)
                    && tick_proxy.send_event(UserEvent::FlushCoalesced).is_err()
                {
                    break;
                }
                if idle_secs.is_multiple_of(30)
                    && tick_proxy.send_event(UserEvent::TickHibernation).is_err()
                {
                    break;
                }
                continue;
            }
            idle_secs = 0;
            thread::sleep(Duration::from_millis(250));
            active_ticks += 1;
            ticks_since_telemetry += 1;
            if coalesced_dirty.load(Ordering::Acquire)
                && tick_proxy.send_event(UserEvent::FlushCoalesced).is_err()
            {
                break;
            }
            let telemetry_interval_ticks: u64 = if telemetry_active.load(Ordering::Relaxed) {
                7 // 1.75s when Performance / Eco telemetry view is active
            } else {
                24 // 6.0s when idle/hidden
            };
            if ticks_since_telemetry >= telemetry_interval_ticks {
                ticks_since_telemetry = 0;
                if tick_proxy.send_event(UserEvent::TickTelemetry).is_err() {
                    break;
                }
            }
            if active_ticks.is_multiple_of(60)
                && tick_proxy.send_event(UserEvent::TickHibernation).is_err()
            {
                break;
            }
        }
    });

    let mut last_chrome_phys: (u32, u32) = (initial_phys.width, initial_phys.height);
    let mut was_minimized = window.is_minimized();

    event_loop.run(move |event, _, control_flow| {
        let _keep_chrome_ctx = &chrome_web_context;
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent { event, .. } => match event {
                WindowEvent::Resized(new_size) => {
                    let minimized = window.is_minimized();
                    is_minimized.store(minimized, Ordering::Relaxed);
                    if minimized || new_size.width == 0 || new_size.height == 0 {
                        was_minimized = true;
                    } else {
                        webview2_hooks::sync_webview_to_client_rect(
                            &chrome_webview,
                            new_size.width,
                            new_size.height,
                        );
                        last_chrome_phys = (new_size.width, new_size.height);
                        engine.layout_webviews(&window);
                        if was_minimized {
                            was_minimized = false;
                            webview2_hooks::notify_parent_position_changed(&chrome_webview);
                            engine.notify_visible_webviews_moved();
                        }
                    }
                    let st = engine.window_state(&window);
                    emit_to_chrome(
                        &chrome_webview,
                        "event:window-state-updated",
                        &serde_json::to_value(&st).unwrap_or_default(),
                    );
                }
                WindowEvent::ScaleFactorChanged { new_inner_size, .. } => {
                    if !window.is_minimized()
                        && new_inner_size.width > 0
                        && new_inner_size.height > 0
                    {
                        webview2_hooks::sync_webview_to_client_rect(
                            &chrome_webview,
                            new_inner_size.width,
                            new_inner_size.height,
                        );
                        last_chrome_phys = (new_inner_size.width, new_inner_size.height);
                        engine.layout_webviews(&window);
                    }
                    let st = engine.window_state(&window);
                    emit_to_chrome(
                        &chrome_webview,
                        "event:window-state-updated",
                        &serde_json::to_value(&st).unwrap_or_default(),
                    );
                }
                WindowEvent::Moved(_) => {
                    if !window.is_minimized() {
                        webview2_hooks::notify_parent_position_changed(&chrome_webview);
                        engine.notify_tabs_position_changed();
                    }
                }
                WindowEvent::Focused(focused) => {
                    let minimized = window.is_minimized();
                    is_minimized.store(minimized, Ordering::Relaxed);
                    if focused {
                        engine.on_window_focused();
                        let phys = window.inner_size();
                        if !minimized && phys.width > 0 && phys.height > 0 {
                            was_minimized = false;
                            engine.layout_webviews(&window);
                            engine.notify_visible_webviews_moved();
                        }
                    }
                    let st = engine.window_state(&window);
                    emit_to_chrome(
                        &chrome_webview,
                        "event:window-state-updated",
                        &serde_json::to_value(&st).unwrap_or_default(),
                    );
                }
                WindowEvent::CloseRequested => {
                    engine.shutdown_cleanly();
                    arm_exit_watchdog();
                    *control_flow = ControlFlow::Exit;
                }
                WindowEvent::Destroyed => {
                    engine.shutdown_cleanly();
                }
                _ => {}
            },
            Event::UserEvent(user_event) => match user_event {
                UserEvent::StartupInit => {
                    if let Some(urls) = pending_startup_urls.take() {
                        if effective_secondary {
                            engine.init_detached_window_tab(&window, pending_detached_payload.take());
                        } else {
                            engine.restore_or_create_initial_tab(&window);
                        }
                        engine.open_startup_urls(&window, &urls);
                        engine.refresh_chrome_process_pids(&chrome_webview);
                        engine.layout_webviews(&window);
                    }
                }
                UserEvent::RequestExit => {
                    engine.shutdown_cleanly();
                    arm_exit_watchdog();
                    *control_flow = ControlFlow::Exit;
                }
                UserEvent::IpcRequest(raw) => {
                    if let Some(IpcReply::Immediate(id, ok, payload)) =
                        engine.handle_ipc_raw(&raw, &window)
                    {
                        resolve_ipc_in_chrome(&chrome_webview, &id, ok, &payload);
                    }
                    if !window.is_minimized() {
                        let phys = window.inner_size();
                        if phys.width > 0
                            && phys.height > 0
                            && (phys.width, phys.height) != last_chrome_phys
                        {
                            webview2_hooks::sync_webview_to_client_rect(
                                &chrome_webview,
                                phys.width,
                                phys.height,
                            );
                            last_chrome_phys = (phys.width, phys.height);
                            engine.layout_webviews(&window);
                        }
                    }
                }
                UserEvent::ResolveIpc { id, ok, payload } => {
                    resolve_ipc_in_chrome(&chrome_webview, &id, ok, &payload);
                }
                UserEvent::EmitEvent { channel, payload } => {
                    emit_to_chrome(&chrome_webview, &channel, &payload);
                }
                UserEvent::FocusChromeUi => {
                    webview2_hooks::focus_webview(&chrome_webview);
                }
                UserEvent::ShortcutTriggered(shortcut_id) => {
                    engine.handle_shortcut(&shortcut_id, &window);
                }
                UserEvent::OpenNewTab {
                    url,
                    source_tab_id,
                    activate,
                } => {
                    engine.open_new_tab_from_link(url, &source_tab_id, activate, &window);
                }
                UserEvent::TabTitleChanged { tab_id, title } => {
                    engine.on_tab_title_changed(&tab_id, title, &window);
                }
                UserEvent::TabNavigated { tab_id, url } => {
                    engine.on_tab_navigated(&tab_id, url, &window);
                }
                UserEvent::TabLoadingChanged { tab_id, loading } => {
                    engine.on_tab_loading_changed(&tab_id, loading);
                }
                UserEvent::TabHistoryChanged {
                    tab_id,
                    can_go_back,
                    can_go_forward,
                } => {
                    engine.on_tab_history_changed(&tab_id, can_go_back, can_go_forward);
                }
                UserEvent::TabFaviconChanged { tab_id, favicon } => {
                    engine.on_tab_favicon_changed(&tab_id, favicon);
                }
                UserEvent::TabAudibleChanged { tab_id, is_audible } => {
                    engine.on_tab_audible_changed(&tab_id, is_audible);
                }
                UserEvent::HtmlFullScreenChanged {
                    tab_id,
                    is_fullscreen,
                } => {
                    engine.on_html_fullscreen_changed(&tab_id, is_fullscreen, &window);
                }
                UserEvent::FindInPageResult {
                    tab_id,
                    active_match_ordinal,
                    matches,
                } => {
                    engine.on_find_result(tab_id, active_match_ordinal, matches);
                }
                UserEvent::DownloadUpdated {
                    item,
                    tab_id,
                    is_private,
                } => {
                    engine.on_download_updated(item, &tab_id, is_private);
                }
                UserEvent::StatusBarTextChanged(text) => {
                    engine.on_status_bar_text(text);
                }
                UserEvent::TranslateDomExtracted {
                    tab_id,
                    target_lang,
                    ipc_id,
                    texts,
                } => {
                    engine.on_translate_dom_extracted(tab_id, target_lang, ipc_id, texts);
                }
                UserEvent::TranslateDomExtractFailed { tab_id, ipc_id } => {
                    engine.on_translate_dom_extract_failed(tab_id, ipc_id);
                }
                UserEvent::TranslateBatchReady {
                    tab_id,
                    target_lang,
                    ipc_id,
                    translated,
                } => {
                    engine.on_translate_batch_ready(tab_id, target_lang, ipc_id, translated);
                }
                UserEvent::ShieldStatsChanged => {
                    engine.on_shield_stats_changed();
                }
                UserEvent::ShieldBlockedRequest {
                    tab_id,
                    url,
                    resource_type,
                    category,
                    rule_matched,
                    timestamp,
                } => {
                    engine.on_shield_blocked_request(
                        tab_id,
                        url,
                        resource_type,
                        category,
                        rule_matched,
                        timestamp,
                    );
                }
                UserEvent::FilterListsUpdated {
                    rules,
                    statuses,
                    any_changed,
                    ipc_id,
                } => {
                    engine.on_filter_lists_updated(rules, statuses, any_changed, ipc_id);
                }
                UserEvent::NativeContextAction {
                    tab_id,
                    action,
                    payload,
                } => {
                    engine.on_native_context_action(tab_id, action, payload, &window);
                }
                UserEvent::TabWebViewFocused(tab_id) => {
                    engine.on_tab_webview_focused(tab_id, &window);
                }
                UserEvent::SelectionToolbarAction {
                    tab_id,
                    action,
                    text,
                } => {
                    engine.on_selection_toolbar_action(tab_id, action, text, &window);
                }
                UserEvent::SelectionTranslationReady { tab_id, translated } => {
                    engine.on_selection_translation_ready(&tab_id, &translated);
                }
                UserEvent::PasswordFormSubmitted {
                    tab_id,
                    origin,
                    title,
                    username,
                    password,
                } => {
                    engine.on_password_form_submitted(tab_id, origin, title, username, password);
                }
                UserEvent::PasswordFormDetected {
                    tab_id,
                    origin,
                    focused,
                } => {
                    engine.on_password_form_detected(tab_id, origin, focused);
                }
                UserEvent::FlushCoalesced => {
                    engine.flush_coalesced();
                }
                UserEvent::TickTelemetry => {
                    engine.refresh_chrome_process_pids(&chrome_webview);
                    engine.request_background_metrics(&window);
                }
                UserEvent::TickHibernation => {
                    engine.sweep_idle_tabs(&window);
                }
                UserEvent::MetricsReady(metrics) => {
                    engine.on_metrics_ready(metrics, &window);
                }
                UserEvent::SaveImageFinished {
                    ipc_id,
                    tab_id,
                    url,
                    result,
                } => {
                    engine.on_save_image_finished(ipc_id, tab_id, url, result);
                }
                UserEvent::AiPageContextReady {
                    ipc_id,
                    messages,
                    page_title,
                    page_url,
                    page_text,
                    summarize_lang,
                } => {
                    engine.on_ai_page_context_ready(
                        ipc_id,
                        messages,
                        page_title,
                        page_url,
                        page_text,
                        summarize_lang,
                    );
                }
                UserEvent::PermissionPromptRequested {
                    request_id,
                    tab_id,
                    origin,
                    permission,
                } => {
                    engine.on_permission_prompt_requested(
                        &request_id,
                        &tab_id,
                        &origin,
                        &permission,
                    );
                }
                UserEvent::AppUpdateStateChanged(state) => {
                    engine.on_app_update_state_changed(state);
                }
                UserEvent::TunnelStatusChanged(status) => {
                    engine.on_tunnel_status_changed(status);
                }
                UserEvent::ThemeChanged(theme) => {
                    webview2_hooks::set_preferred_color_scheme(&chrome_webview, &theme);
                }
                UserEvent::TabSuspendCompleted { tab_id, succeeded } => {
                    engine.on_tab_suspend_completed(tab_id, succeeded);
                }
                UserEvent::TabCertificateUpdated {
                    tab_id,
                    url,
                    certificate,
                } => {
                    engine.on_tab_certificate_updated(tab_id, url, certificate);
                }
                UserEvent::TabNavigationError {
                    tab_id,
                    url,
                    kind,
                    code,
                } => {
                    engine.on_tab_navigation_error(tab_id, url, kind, code, &window);
                }
                UserEvent::TabMediaStateChanged { tab_id, is_pip } => {
                    engine.on_tab_media_state_changed(&tab_id, is_pip);
                }
                UserEvent::TabScrollYChanged { tab_id, scroll_y } => {
                    engine.on_tab_scroll_y_changed(&tab_id, scroll_y);
                }
                UserEvent::ImporterFinished {
                    ipc_id,
                    browser_id,
                    result,
                } => {
                    engine.on_importer_finished(ipc_id, browser_id, result);
                }
                UserEvent::QuitApp => {
                    engine.shutdown_cleanly();
                    arm_exit_watchdog();
                    *control_flow = ControlFlow::Exit;
                }
            },
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chrome_webview_data_dir_is_writable_and_outside_exe_dir() {
        let dir = resolve_chrome_webview_data_dir("--enable-features=EncryptedClientHello");
        assert!(dir.is_dir(), "chrome webview data dir must exist");
        let name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        assert!(
            name.starts_with("webview-chrome-") || name.starts_with("aether-browser-webview-chrome-"),
            "unexpected chrome webview dir name: {name}"
        );
        let dir_other = resolve_chrome_webview_data_dir("--disable-gpu");
        assert_ne!(dir, dir_other);
        if let Ok(Some(exe_dir)) =
            std::env::current_exe().map(|p| p.parent().map(|d| d.to_path_buf()))
        {
            assert_ne!(dir, exe_dir);
        }
        let probe = dir.join(".write_probe");
        assert!(std::fs::write(&probe, b"ok").is_ok());
        let _ = std::fs::remove_file(&probe);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir_other);
    }

    #[test]
    fn active_proxy_record_roundtrip_and_ownership_guard() {
        let dir = std::env::temp_dir().join(format!("aether-proxy-rec-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        browser::write_active_proxy_record(&dir, 12345, 47189);
        let rec = browser::read_active_proxy_record(&dir).expect("expected active proxy record");
        assert_eq!(rec.pid, 12345);
        assert_eq!(rec.port, 47189);

        // Wrong PID must NOT clear another instance's record
        browser::clear_active_proxy_file_if_owned(&dir, 99999);
        assert!(browser::read_active_proxy_record(&dir).is_some());

        // Owning PID cleanly removes the record
        browser::clear_active_proxy_file_if_owned(&dir, 12345);
        assert!(browser::read_active_proxy_record(&dir).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
