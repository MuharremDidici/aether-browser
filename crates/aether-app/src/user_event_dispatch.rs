//! `UserEvent` dispatcher for lifecycle, IPC, chrome/tab navigation, and translation events.

use crate::browser::{parse_ipc_message, IpcMessage, IpcReply};
use crate::events::UserEvent;
use crate::user_event_ops::handle_user_event_ops;
use crate::webview2_hooks;
use crate::window_manager::{
    emit_to_chrome, resolve_ipc_in_chrome, start_native_window_drag, SingleTabDragState,
    WindowManagerState,
};
use std::time::Instant;
use tao::event_loop::{ControlFlow, EventLoopWindowTarget};
use tao::window::WindowId;

fn is_ready_hint_channel(channel: &str) -> bool {
    matches!(channel, "app:get-snapshot" | "chrome:ready")
}

fn cascade_window_position(
    screen_x: Option<i32>,
    screen_y: Option<i32>,
    source_outer: Option<(i32, i32)>,
) -> (Option<i32>, Option<i32>) {
    if (screen_x.is_none() || screen_y.is_none()) && source_outer.is_some() {
        if let Some((x, y)) = source_outer {
            return (Some(x + 28), Some(y + 28));
        }
    }
    (screen_x, screen_y)
}

fn find_ipc_or_tab_window(
    state: &WindowManagerState,
    ipc_id: &str,
    tab_id: &str,
) -> Option<WindowId> {
    state
        .ipc_owners
        .get(ipc_id)
        .map(|(w, _, _)| *w)
        .filter(|wid| state.windows.contains_key(wid))
        .or_else(|| {
            state
                .windows
                .iter()
                .find(|(_, bw)| bw.engine.has_tab(tab_id))
                .map(|(wid, _)| *wid)
        })
}

fn emit_tunnel_startup_error_if_present(window_id: WindowId, state: &WindowManagerState) {
    let Some(err) = state.runtime.tunnel_startup_error() else {
        return;
    };
    let Some(bw) = state.windows.get(&window_id) else {
        return;
    };
    let settings = bw.engine.storage_lock().settings();
    let mode = aether_tunnel::TunnelMode::parse_str(&settings.tunnel.mode)
        .unwrap_or(aether_tunnel::TunnelMode::Off);
    let status = aether_tunnel::TunnelStatus {
        mode,
        state: aether_tunnel::TunnelConnectionState::Error,
        proxy_port: 0,
        tor_bootstrap_percent: 0,
        tor_status_text: format!("Tunnel error: {err}"),
        active_connections: 0,
        bytes_proxied: 0,
        doh_provider: settings.shield.doh_provider,
        last_error: Some(err.clone()),
        doh_enabled: settings.shield.doh_enabled,
        doh_custom_url: settings.shield.doh_custom_url,
        doh_queries_total: 0,
        doh_cache_hits: 0,
        doh_last_latency_ms: None,
        blocked_leaks: 0,
        tor_circuit_generation: 0,
        tor_engine: String::new(),
        dpi_active: false,
        tor_exit_country: settings.tunnel.tor_exit_country,
        custom_proxy_display: String::new(),
    };
    emit_to_chrome(
        &bw.chrome_webview,
        "event:tunnel-status-changed",
        &serde_json::json!(status),
    );
}

fn handle_ipc_request(window_id: WindowId, raw: &str, state: &mut WindowManagerState) {
    let Some(msg) = parse_ipc_message(raw) else {
        return;
    };
    handle_parsed_ipc_message(window_id, msg, state);
}

fn handle_parsed_ipc_message(
    window_id: WindowId,
    mut msg: IpcMessage,
    state: &mut WindowManagerState,
) {
    if msg.channel == "security:panic-burn" {
        state.execute_panic_burn(window_id, &msg.id);
        return;
    }
    let is_ready_hint = is_ready_hint_channel(&msg.channel);
    let reply = if let Some(bw) = state.windows.get_mut(&window_id) {
        bw.engine.handle_ipc_message(&mut msg, &bw.window)
    } else {
        crate::browser::zeroize_sensitive_ipc_args(&mut msg.args);
        None
    };
    if is_ready_hint {
        if let Some(bw) = state.windows.get_mut(&window_id) {
            if !bw.initial_shown {
                bw.engine.layout_webviews(&bw.window);
            }
        }
        state.reveal_window_if_hidden(window_id);
        emit_tunnel_startup_error_if_present(window_id, state);
    }
    if let Some(rep) = reply {
        match rep {
            IpcReply::Immediate(id, ok, payload) => {
                if let Some(bw) = state.windows.get(&window_id) {
                    resolve_ipc_in_chrome(&bw.chrome_webview, &id, ok, &payload);
                }
            }
            IpcReply::Deferred => {
                if !msg.id.is_empty() {
                    state
                        .ipc_owners
                        .insert(msg.id, (window_id, Instant::now(), msg.channel));
                }
            }
        }
    }
}

fn handle_external_launch(
    urls: Vec<String>,
    new_window: bool,
    focus: bool,
    pwa_id: Option<String>,
    workspace_id: Option<String>,
    target: &EventLoopWindowTarget<UserEvent>,
    state: &mut WindowManagerState,
) {
    if new_window || pwa_id.is_some() || state.windows.is_empty() {
        let payload = crate::browser::DetachedWindowPayload {
            url: urls.first().cloned(),
            pwa_id,
            workspace_id,
            ..Default::default()
        };
        if let Some(wid) =
            state.create_browser_window(target, !state.windows.is_empty(), Some(&payload), None)
        {
            if urls.len() > 1 {
                if let Some(bw) = state.windows.get_mut(&wid) {
                    bw.engine.open_startup_urls(&bw.window, &urls[1..]);
                }
            }
            if focus {
                if let Some(bw) = state.windows.get(&wid) {
                    bw.window.set_focus();
                }
            }
        }
        return;
    }
    let target_wid = state
        .windows
        .iter()
        .find(|(_, bw)| !bw.engine.is_secondary_window)
        .map(|(&wid, _)| wid)
        .or(state.focused_window_id)
        .or_else(|| state.windows.keys().next().copied());
    if let Some(bw) = target_wid.and_then(|wid| state.windows.get_mut(&wid)) {
        if !urls.is_empty() {
            bw.engine.open_startup_urls(&bw.window, &urls);
        }
        if focus {
            if bw.window.is_minimized() {
                bw.window.set_minimized(false);
            }
            bw.window.set_focus();
            bw.engine.on_window_focused();
        }
    }
}

fn handle_start_window_drag(
    window_id: WindowId,
    tab_id: Option<String>,
    state: &mut WindowManagerState,
) {
    if !crate::browser::is_primary_mouse_button_down() || !state.windows.contains_key(&window_id) {
        state.clear_single_tab_drag();
        return;
    }
    if let Some(tid) = tab_id {
        crate::window_subclass::reset_pending_single_tab_drag_clear();
        state.active_single_tab_drag = Some(SingleTabDragState {
            window_id,
            tab_id: tid,
            started_at: Instant::now(),
            entered_sizemove: false,
        });
    } else {
        state.clear_single_tab_drag();
    }
    if let Some(bw) = state.windows.get(&window_id) {
        start_native_window_drag(&bw.window);
        if state.active_single_tab_drag.is_some() {
            crate::window_subclass::reset_pending_single_tab_drag_clear();
        }
    }
}

fn handle_window_and_chrome_event(
    event: UserEvent,
    target: &EventLoopWindowTarget<UserEvent>,
    state: &mut WindowManagerState,
) -> Option<UserEvent> {
    match event {
        UserEvent::StartupInit => {
            let urls = std::mem::take(&mut state.startup_urls);
            if let Some(bw) = state.windows.values_mut().next() {
                let restore = bw
                    .engine
                    .storage_lock()
                    .settings_ref()
                    .restore_session_on_startup;
                if urls.is_empty() || restore {
                    bw.engine.restore_or_create_initial_tab(&bw.window);
                }
                if !urls.is_empty() {
                    bw.engine.open_startup_urls(&bw.window, &urls);
                }
            }
        }
        UserEvent::IpcRequest { window_id, raw } => handle_ipc_request(window_id, &raw, state),
        UserEvent::ResolveIpc { id, ok, payload } => {
            if let Some((wid, _, _)) = state.ipc_owners.remove(&id) {
                if let Some(bw) = state.windows.get(&wid) {
                    resolve_ipc_in_chrome(&bw.chrome_webview, &id, ok, &payload);
                }
            }
        }
        UserEvent::WorkspaceUnlockCompleted {
            ipc_id,
            workspace_id,
            result,
        } => {
            let target_wid = state.ipc_owners.remove(&ipc_id).map(|(w, _, _)| w);
            if let Some(wid) = target_wid {
                if let Some(bw) = state.windows.get_mut(&wid) {
                    match bw
                        .engine
                        .finish_workspace_unlock(&workspace_id, result, &bw.window)
                    {
                        Ok(payload) => {
                            resolve_ipc_in_chrome(&bw.chrome_webview, &ipc_id, true, &payload)
                        }
                        Err(err) => resolve_ipc_in_chrome(
                            &bw.chrome_webview,
                            &ipc_id,
                            false,
                            &serde_json::json!(err),
                        ),
                    }
                }
            }
        }
        UserEvent::EmitEvent {
            window_id,
            channel,
            payload,
        } => {
            if let Some(bw) = state.windows.get(&window_id) {
                emit_to_chrome(&bw.chrome_webview, &channel, &payload);
            }
        }
        UserEvent::ChromeWebViewFocused(window_id) => {
            if let Some(bw) = state.windows.get(&window_id) {
                bw.engine.on_chrome_webview_focused();
            }
        }
        UserEvent::ChromeScaleChanged(window_id) => {
            if let Some(bw) = state.windows.get_mut(&window_id) {
                bw.engine.on_chrome_scale_changed(&bw.window);
                let phys = bw.window.inner_size();
                if phys.width > 0 && phys.height > 0 {
                    bw.last_chrome_phys = (phys.width, phys.height);
                }
                let st = bw.engine.window_state(&bw.window);
                bw.engine.record_immediate_window_state_emit(&st);
                emit_to_chrome(
                    &bw.chrome_webview,
                    "event:window-state-updated",
                    &serde_json::json!(st),
                );
            }
        }
        UserEvent::RestoreWindowFocus(window_id) => {
            if let Some(bw) = state.windows.get(&window_id) {
                bw.engine.restore_window_focus(&bw.window);
            }
        }
        UserEvent::ChromeProcessFailed { window_id, code } => {
            eprintln!("[aether] chrome webview process failed ({code}); rebuilding");
            state.rebuild_chrome_webview_on_crash(window_id);
        }
        UserEvent::ShowWindowFallback(window_id) => {
            if let Some(bw) = state.windows.get_mut(&window_id) {
                if !bw.initial_shown {
                    bw.engine.layout_webviews(&bw.window);
                }
            }
            state.reveal_window_if_hidden(window_id);
        }
        UserEvent::CreateWindow {
            mut payload,
            source_window_id,
        } => {
            let src_pos = source_window_id
                .and_then(|wid| state.windows.get(&wid))
                .and_then(|src| src.window.outer_position().ok())
                .map(|pos| (pos.x, pos.y));
            let (sx, sy) = cascade_window_position(payload.screen_x, payload.screen_y, src_pos);
            payload.screen_x = sx;
            payload.screen_y = sy;
            let _ = state.create_browser_window(target, true, Some(&payload), None);
        }
        UserEvent::ExternalLaunch {
            urls,
            new_window,
            focus,
            pwa_id,
            workspace_id,
        } => handle_external_launch(urls, new_window, focus, pwa_id, workspace_id, target, state),
        UserEvent::StartWindowDrag { window_id, tab_id } => {
            handle_start_window_drag(window_id, tab_id, state);
        }
        UserEvent::ShortcutTriggered {
            window_id,
            shortcut_id,
        } => {
            let target_wid = window_id
                .filter(|wid| state.windows.contains_key(wid))
                .or(state.focused_window_id)
                .or_else(|| state.windows.keys().next().copied());
            if let Some(bw) = target_wid.and_then(|wid| state.windows.get_mut(&wid)) {
                bw.engine.handle_shortcut(&shortcut_id, &bw.window);
            }
        }
        UserEvent::OpenCommandPalette { window_id } => {
            let target_wid = window_id
                .filter(|wid| state.windows.contains_key(wid))
                .or(state.focused_window_id)
                .or_else(|| state.window_z_order.last().copied())
                .or_else(|| state.windows.keys().next().copied());
            if let Some(bw) = target_wid.and_then(|wid| state.windows.get_mut(&wid)) {
                if bw.window.is_minimized() {
                    bw.window.set_minimized(false);
                }
                if !bw.window.is_visible() {
                    bw.window.set_visible(true);
                }
                bw.window.set_focus();
                bw.engine.focus_chrome_ui();
                emit_to_chrome(
                    &bw.chrome_webview,
                    "event:open-command-palette",
                    &serde_json::json!({ "source": "global-hotkey" }),
                );
            }
        }
        UserEvent::McpBridgeRequest(req) => {
            let target_wid = state
                .focused_window_id
                .filter(|wid| state.windows.contains_key(wid))
                .or_else(|| {
                    state
                        .window_z_order
                        .iter()
                        .rev()
                        .find(|wid| state.windows.contains_key(wid))
                        .copied()
                })
                .or_else(|| state.windows.keys().next().copied());
            let Some(bw) = target_wid.and_then(|wid| state.windows.get_mut(&wid)) else {
                let _ = req
                    .responder
                    .send(crate::mcp_bridge::McpBridgeResponse::err(
                        req.id,
                        crate::mcp_bridge::BRIDGE_ERR_INTERNAL,
                        "No browser window available",
                        None,
                    ));
                return None;
            };
            let (tx, rx) = std::sync::mpsc::channel::<
                Result<serde_json::Value, (i64, String, Option<serde_json::Value>)>,
            >();
            let req_id = req.id;
            let bridge_responder = req.responder;
            let req_id_err = req_id.clone();
            let responder_err = bridge_responder.clone();
            let deadline = Instant::now() + std::time::Duration::from_secs(75);
            if let Err(err) = crate::browser::bg_pool::shared_mcp_waiter_pool().submit(move || {
                let remaining = deadline.saturating_duration_since(Instant::now());
                let resp = match rx.recv_timeout(remaining) {
                    Ok(Ok(val)) => crate::mcp_bridge::McpBridgeResponse::ok(req_id, val),
                    Ok(Err((code, msg, data))) => {
                        crate::mcp_bridge::McpBridgeResponse::err(req_id, code, msg, data)
                    }
                    Err(_) => crate::mcp_bridge::McpBridgeResponse::err(
                        req_id,
                        crate::mcp_bridge::BRIDGE_ERR_INTERNAL,
                        "Timed out waiting for MCP command handler",
                        None,
                    ),
                };
                let _ = bridge_responder.send(resp);
            }) {
                eprintln!("[aether-mcp] failed to schedule response waiter: {err}");
                let _ = responder_err.send(crate::mcp_bridge::McpBridgeResponse::err(
                    req_id_err,
                    crate::mcp_bridge::BRIDGE_ERR_INTERNAL,
                    format!("MCP response handler unavailable: {err}"),
                    None,
                ));
                return None;
            }
            bw.engine
                .handle_mcp_bridge_command(&req.method, &req.params, tx, &bw.window);
        }
        UserEvent::PilotToolRequest(req) => {
            let target_wid = req
                .window_id
                .filter(|wid| state.windows.contains_key(wid))
                .or_else(|| {
                    state
                        .focused_window_id
                        .filter(|wid| state.windows.contains_key(wid))
                })
                .or_else(|| {
                    state
                        .window_z_order
                        .iter()
                        .rev()
                        .find(|wid| state.windows.contains_key(wid))
                        .copied()
                })
                .or_else(|| state.windows.keys().next().copied());
            let Some(bw) = target_wid.and_then(|wid| state.windows.get_mut(&wid)) else {
                let _ = req.responder.send(Err((
                    -32603,
                    "No browser window available".to_string(),
                    None,
                )));
                return None;
            };
            bw.engine.handle_pilot_tool_dispatch(req, &bw.window);
        }
        UserEvent::WorkTabExtractTrigger {
            window_id,
            tab_id,
            token,
        } => {
            if let Some(bw) = window_id
                .filter(|wid| state.windows.contains_key(wid))
                .and_then(|wid| state.windows.get_mut(&wid))
            {
                bw.engine.on_work_tab_load_ready(&tab_id, Some(&token));
            }
        }
        UserEvent::WorkTabDomExtracted {
            tab_id,
            request_id,
            texts,
            links,
        } => {
            let target_wid = find_ipc_or_tab_window(state, &request_id, &tab_id)
                .or_else(|| state.windows.keys().next().copied());
            if let Some(bw) = target_wid.and_then(|wid| state.windows.get_mut(&wid)) {
                let joined = texts.join("\n");
                bw.engine
                    .on_work_tab_extracted_with_links(&request_id, &tab_id, &joined, links);
            }
        }
        UserEvent::WorkExpeditionFinished {
            window_id,
            expedition_id,
            ok,
            canvas,
            summary,
            error,
        } => {
            if let Some(bw) = window_id
                .filter(|wid| state.windows.contains_key(wid))
                .and_then(|wid| state.windows.get_mut(&wid))
            {
                bw.engine
                    .on_work_expedition_finished(expedition_id, ok, canvas, summary, error);
            }
        }
        UserEvent::PilotRejectRunCheckpoints { window_id, run_id } => {
            if let Some(wid) = window_id.filter(|w| state.windows.contains_key(w)) {
                if let Some(bw) = state.windows.get_mut(&wid) {
                    bw.engine.reject_checkpoints_for_run(run_id.as_deref());
                }
            } else {
                for bw in state.windows.values_mut() {
                    bw.engine.reject_checkpoints_for_run(run_id.as_deref());
                }
            }
        }
        UserEvent::ExtensionToggleCommitted {
            source_window_id,
            ipc_id,
            extension,
            manifest,
            enabled,
        } => {
            if let Some(wid) = source_window_id.filter(|w| state.windows.contains_key(w)) {
                if let Some(bw) = state.windows.get_mut(&wid) {
                    bw.engine
                        .on_extension_toggle_committed(ipc_id, extension, manifest, enabled);
                }
            } else if let Some(bw) = state.windows.values_mut().next() {
                bw.engine
                    .on_extension_toggle_committed(ipc_id, extension, manifest, enabled);
            } else {
                let _ = state.proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: serde_json::json!(manifest),
                });
            }
        }
        UserEvent::ExtensionRemoveCommitted {
            source_window_id,
            ipc_id,
            extension,
            manifest,
        } => {
            if let Some(wid) = source_window_id.filter(|w| state.windows.contains_key(w)) {
                if let Some(bw) = state.windows.get_mut(&wid) {
                    bw.engine
                        .on_extension_remove_committed(ipc_id, extension, manifest);
                }
            } else if let Some(bw) = state.windows.values_mut().next() {
                bw.engine
                    .on_extension_remove_committed(ipc_id, extension, manifest);
            } else {
                let _ = state.proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: serde_json::json!(manifest),
                });
            }
        }
        other => return Some(other),
    }
    None
}

fn handle_tab_navigation_event(
    event: UserEvent,
    state: &mut WindowManagerState,
) -> Option<UserEvent> {
    match event {
        UserEvent::TabWebViewFocused(tab_id) => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.on_tab_webview_focused(tab_id, &bw.window);
            }
        }
        UserEvent::OpenNewTab {
            url,
            source_tab_id,
            activate,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&source_tab_id))
            {
                bw.engine
                    .open_new_tab_from_link(url, &source_tab_id, activate, &bw.window);
            }
        }
        UserEvent::OpenOAuthPopup {
            request_id,
            source_tab_id,
            url,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&source_tab_id))
            {
                bw.engine
                    .open_oauth_popup_tab(&request_id, &source_tab_id, &url, &bw.window);
            } else {
                webview2_hooks::complete_oauth_popup(&request_id, None);
            }
        }
        UserEvent::TabTitleChanged { tab_id, title } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.on_tab_title_changed(&tab_id, title, &bw.window);
            }
        }
        UserEvent::TabNavigated { tab_id, url } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.on_tab_navigated(&tab_id, url, &bw.window);
                bw.engine.purge_due_bounce_origins(
                    crate::webview2_hooks::navigation_gate::DEFAULT_BOUNCE_PURGE_MIN_AGE_MS,
                );
            }
        }
        UserEvent::TabLoadingChanged { tab_id, loading } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine
                    .on_tab_loading_changed(&tab_id, loading, &bw.window);
            }
        }
        UserEvent::TabHistoryChanged {
            tab_id,
            can_go_back,
            can_go_forward,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine
                    .on_tab_history_changed(&tab_id, can_go_back, can_go_forward);
            }
        }
        other => return Some(other),
    }
    None
}

fn handle_tab_ui_and_zoom_event(
    event: UserEvent,
    state: &mut WindowManagerState,
) -> Option<UserEvent> {
    match event {
        UserEvent::TabFaviconChanged { tab_id, favicon } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.on_tab_favicon_changed(&tab_id, favicon);
            }
        }
        UserEvent::TabAudibleChanged { tab_id, is_audible } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.on_tab_audible_changed(&tab_id, is_audible);
            }
        }
        UserEvent::HtmlFullScreenChanged {
            tab_id,
            is_fullscreen,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine
                    .on_html_fullscreen_changed(tab_id, is_fullscreen, &bw.window);
            }
        }
        UserEvent::FindInPageResult {
            tab_id,
            active_match_ordinal,
            matches,
        } => {
            if let Some(bw) = state.windows.values().find(|bw| bw.engine.has_tab(&tab_id)) {
                bw.engine
                    .on_find_result(tab_id, active_match_ordinal, matches);
            }
        }
        UserEvent::StatusBarTextChanged { tab_id, text } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.on_status_bar_text(&tab_id, text);
            }
        }
        UserEvent::TabZoomChanged {
            tab_id,
            zoom_factor,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.on_tab_zoom_changed(tab_id, zoom_factor);
            }
        }
        other => return Some(other),
    }
    None
}

fn handle_download_translation_and_vault_event(
    event: UserEvent,
    state: &mut WindowManagerState,
) -> Option<UserEvent> {
    match event {
        UserEvent::DownloadUpdated {
            item,
            tab_id,
            is_private,
        } => {
            let target_wid = state
                .windows
                .iter()
                .find(|(_, bw)| !tab_id.is_empty() && bw.engine.has_tab(&tab_id))
                .map(|(wid, _)| *wid)
                .or(state.focused_window_id)
                .or_else(|| state.windows.keys().next().copied());
            if let Some(bw) = target_wid.and_then(|wid| state.windows.get_mut(&wid)) {
                bw.engine.on_download_updated(item, &tab_id, is_private);
            }
        }
        UserEvent::ForgetfulOriginBurnCompleted {
            burn_id,
            partition,
            origin,
            ok,
        } => {
            let target_wid = (!burn_id.is_empty())
                .then(|| {
                    state
                        .windows
                        .iter()
                        .find(|(_, bw)| bw.engine.has_pending_burn(&burn_id))
                        .map(|(&w, _)| w)
                })
                .flatten()
                .or_else(|| {
                    state
                        .focused_window_id
                        .filter(|w| state.windows.contains_key(w))
                })
                .or_else(|| state.windows.keys().next().copied());
            if let Some(bw) = target_wid.and_then(|w| state.windows.get_mut(&w)) {
                bw.engine
                    .on_forgetful_origin_burn_completed(burn_id, partition, origin, ok);
            }
        }
        UserEvent::TranslateDomExtracted {
            tab_id,
            target_lang,
            ipc_id,
            texts,
        } => {
            if let Some(bw) = find_ipc_or_tab_window(state, &ipc_id, &tab_id)
                .and_then(|wid| state.windows.get_mut(&wid))
            {
                bw.engine
                    .on_translate_dom_extracted(tab_id, target_lang, ipc_id, texts);
            }
        }
        UserEvent::TranslateDomExtractFailed { tab_id, ipc_id } => {
            if let Some(bw) = find_ipc_or_tab_window(state, &ipc_id, &tab_id)
                .and_then(|wid| state.windows.get_mut(&wid))
            {
                bw.engine.on_translate_dom_extract_failed(tab_id, ipc_id);
            }
        }
        UserEvent::TranslateBatchReady {
            tab_id,
            target_lang,
            ipc_id,
            translated,
        } => {
            if let Some(bw) = find_ipc_or_tab_window(state, &ipc_id, &tab_id)
                .and_then(|wid| state.windows.get_mut(&wid))
            {
                bw.engine
                    .on_translate_batch_ready(tab_id, target_lang, ipc_id, translated);
            }
        }
        UserEvent::PageTranslateExtracted {
            tab_id,
            job_id,
            nav_epoch,
            payload,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine
                    .on_page_translate_extracted(tab_id, job_id, nav_epoch, payload);
            }
        }
        UserEvent::PageTranslateChunkReady {
            tab_id,
            job_id,
            nav_epoch,
            items,
            lang_counts,
            provider,
            translated_count,
            failed_count,
            first_error,
            is_incremental,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.on_page_translate_chunk_ready(
                    tab_id,
                    job_id,
                    nav_epoch,
                    items,
                    lang_counts,
                    provider,
                    translated_count,
                    failed_count,
                    first_error,
                    is_incremental,
                );
            }
        }
        UserEvent::PageTranslateJobFinished {
            tab_id,
            job_id,
            nav_epoch,
            skipped_count,
            is_incremental,
            same_language_detected,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.on_page_translate_job_finished(
                    tab_id,
                    job_id,
                    nav_epoch,
                    skipped_count,
                    is_incremental,
                    same_language_detected,
                );
            }
        }
        UserEvent::PageTranslatePostSettleScan {
            tab_id,
            job_id,
            nav_epoch,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine
                    .on_page_translate_post_settle_scan(tab_id, job_id, nav_epoch);
            }
        }
        UserEvent::VaultStatusUpdated(status) => {
            let payload = serde_json::json!(status);
            for bw in state.windows.values_mut() {
                emit_to_chrome(&bw.chrome_webview, "event:vault-status", &payload);
                bw.engine.emit_autofill_state_for_active_tab(false);
            }
        }
        other => return Some(other),
    }
    None
}

pub(crate) fn handle_user_event(
    event: UserEvent,
    target: &EventLoopWindowTarget<UserEvent>,
    control_flow: &mut ControlFlow,
    state: &mut WindowManagerState,
) {
    let Some(event) = handle_window_and_chrome_event(event, target, state) else {
        return;
    };
    let Some(event) = handle_tab_navigation_event(event, state) else {
        return;
    };
    let Some(event) = handle_tab_ui_and_zoom_event(event, state) else {
        return;
    };
    let Some(event) = handle_download_translation_and_vault_event(event, state) else {
        return;
    };
    handle_user_event_ops(event, target, control_flow, state);
}

#[cfg(test)]
mod tests {
    use super::{cascade_window_position, is_ready_hint_channel};
    use crate::browser::parse_ipc_message;

    #[test]
    fn ready_hint_single_parse_ipc_and_window_cascade_helpers_work() {
        assert!(is_ready_hint_channel("app:get-snapshot"));
        assert!(is_ready_hint_channel("chrome:ready"));
        assert!(!is_ready_hint_channel("tabs:list"));

        let parsed = parse_ipc_message(r#"{"id":"req-9","channel":"ai:chat","args":[]}"#)
            .expect("valid IPC JSON parses once");
        assert_eq!(parsed.id, "req-9");
        assert_eq!(parsed.channel, "ai:chat");
        assert!(parse_ipc_message("not-json").is_none());
        assert!(parse_ipc_message(r#"{"channel":"x"}"#).is_none());

        assert_eq!(
            cascade_window_position(None, None, Some((100, 200))),
            (Some(128), Some(228))
        );
        assert_eq!(
            cascade_window_position(Some(400), Some(500), Some((100, 200))),
            (Some(400), Some(500))
        );
    }
}
