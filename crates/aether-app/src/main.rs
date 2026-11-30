#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assets;
mod browser;
mod events;
mod translator;
mod webview2_hooks;

use browser::{BrowserEngine, IpcReply};
use events::UserEvent;
use std::thread;
use std::time::Duration;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon, WindowBuilder};
use wry::WebViewBuilder;

fn load_window_icon() -> Option<Icon> {
    const ICON_RGBA: &[u8] = include_bytes!("../../../assets/aether-icon-64.rgba");
    Icon::from_rgba(ICON_RGBA.to_vec(), 64, 64).ok()
}

fn resolve_ipc_in_chrome(chrome_webview: &wry::WebView, id: &str, ok: bool, payload: &serde_json::Value) {
    if id.is_empty() {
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

fn main() {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title("Aether Browser")
        .with_window_icon(load_window_icon())
        .with_decorations(false)
        .with_inner_size(LogicalSize::new(1400.0, 900.0))
        .with_min_inner_size(LogicalSize::new(920.0, 600.0))
        .build(&event_loop)
        .expect("Failed to create Aether native window");

    let ipc_proxy = proxy.clone();
    let chrome_webview = WebViewBuilder::new()
        .with_custom_protocol("aether".into(), |_webview_id, request| {
            assets::handle_aether_protocol(&request.uri().to_string())
        })
        .with_url("aether://localhost/index.html")
        .with_ipc_handler(move |request| {
            let _ = ipc_proxy.send_event(UserEvent::IpcRequest(request.body().to_string()));
        })
        .build(&window)
        .expect("Failed to create Aether Chrome UI WebView");

    // Hook global browser keyboard shortcuts on the Chrome UI WebView as well
    webview2_hooks::attach_accelerator_keys(&chrome_webview, proxy.clone());

    let mut engine = BrowserEngine::new(proxy.clone());
    engine.restore_or_create_initial_tab(&window);

    // Lightweight background ticker:
    // - 250ms coalesced event flush (only emits if dirty)
    // - 3s targeted sysinfo telemetry (skips when minimized)
    // - 30s automatic hibernation sweep
    let tick_proxy = proxy.clone();
    thread::spawn(move || {
        let mut ticks = 0u64;
        loop {
            thread::sleep(Duration::from_millis(250));
            ticks += 1;
            if tick_proxy.send_event(UserEvent::FlushCoalesced).is_err() {
                break;
            }
            if ticks % 12 == 0 && tick_proxy.send_event(UserEvent::TickTelemetry).is_err() {
                break;
            }
            if ticks % 120 == 0 && tick_proxy.send_event(UserEvent::TickHibernation).is_err() {
                break;
            }
        }
    });

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent { event, .. } => match event {
                WindowEvent::Resized(_) => {
                    engine.layout_webviews(&window);
                    let st = engine.window_state(&window);
                    let js = format!(
                        "window.__aetherEmit && window.__aetherEmit('event:window-state-updated', {});",
                        serde_json::to_string(&st).unwrap_or_else(|_| "{}".into())
                    );
                    let _ = chrome_webview.evaluate_script(&js);
                }
                WindowEvent::Focused(focused) => {
                    if focused {
                        engine.on_window_focused();
                    }
                    let st = engine.window_state(&window);
                    let js = format!(
                        "window.__aetherEmit && window.__aetherEmit('event:window-state-updated', {});",
                        serde_json::to_string(&st).unwrap_or_else(|_| "{}".into())
                    );
                    let _ = chrome_webview.evaluate_script(&js);
                }
                WindowEvent::CloseRequested => {
                    engine.persist_session();
                    engine.cleanup_private_profile();
                    *control_flow = ControlFlow::Exit;
                }
                _ => {}
            },
            Event::UserEvent(user_event) => match user_event {
                UserEvent::IpcRequest(raw) => {
                    if let Some(IpcReply::Immediate(id, ok, payload)) =
                        engine.handle_ipc_raw(&raw, &window)
                    {
                        resolve_ipc_in_chrome(&chrome_webview, &id, ok, &payload);
                    }
                }
                UserEvent::ResolveIpc { id, ok, payload } => {
                    resolve_ipc_in_chrome(&chrome_webview, &id, ok, &payload);
                }
                UserEvent::EmitEvent { channel, payload } => {
                    let ch_json = serde_json::to_string(&channel).unwrap_or_else(|_| "\"\"".into());
                    let payload_json =
                        serde_json::to_string(&payload).unwrap_or_else(|_| "null".into());
                    let js = format!(
                        "window.__aetherEmit && window.__aetherEmit({}, {});",
                        ch_json, payload_json
                    );
                    let _ = chrome_webview.evaluate_script(&js);
                }
                UserEvent::FocusChromeUi => {
                    webview2_hooks::focus_webview(&chrome_webview);
                }
                UserEvent::ShortcutTriggered(shortcut_id) => {
                    engine.handle_shortcut(&shortcut_id, &window);
                }
                UserEvent::OpenNewTab { url, source_tab_id } => {
                    engine.open_new_tab_from_link(url, &source_tab_id, &window);
                }
                UserEvent::TabTitleChanged { tab_id, title } => {
                    engine.on_tab_title_changed(&tab_id, title, &window);
                }
                UserEvent::TabNavigated { tab_id, url } => {
                    engine.on_tab_navigated(&tab_id, url);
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
                UserEvent::DownloadUpdated(item) => {
                    engine.on_download_updated(item);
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
                    ipc_id,
                } => {
                    engine.on_filter_lists_updated(rules, statuses, ipc_id);
                }
                UserEvent::NativeContextAction {
                    tab_id,
                    action,
                    payload,
                } => {
                    engine.on_native_context_action(tab_id, action, payload, &window);
                }
                UserEvent::OverlayBackdropReady(data_url) => {
                    engine.on_overlay_backdrop_ready(data_url, &window);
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
                UserEvent::FlushCoalesced => {
                    engine.flush_coalesced();
                }
                UserEvent::TickTelemetry => {
                    engine.collect_and_emit_metrics(&window);
                }
                UserEvent::TickHibernation => {
                    engine.sweep_idle_tabs(&window);
                }
            },
            _ => {}
        }
    });
}
