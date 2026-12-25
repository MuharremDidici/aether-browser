//! `UserEvent` dispatcher for shield/vault updates, telemetry ticks, tab drag/reparent, and exit.

use crate::browser::{self, DetachedWindowPayload};
use crate::events::UserEvent;
use crate::webview2_hooks;
use crate::window_manager::WindowManagerState;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tao::event_loop::{ControlFlow, EventLoopWindowTarget};

fn should_broadcast_to_sibling(
    source_window_id: Option<tao::window::WindowId>,
    candidate_window_id: tao::window::WindowId,
) -> bool {
    Some(candidate_window_id) != source_window_id
}

fn is_exempt_from_ipc_timeout(channel: &str) -> bool {
    matches!(
        channel,
        "extensions:install-unpacked"
            | "extensions:install-archive"
            | "vault:unlock-hello"
            | "vault:hello-enable"
            | "workspace:unlock"
            | "voice:start"
            | "voice:model-download"
            | "pilot:run-start"
            | "folders:refresh-live"
            | "sync:byoc-pick-folder"
            | "sync:export-bundle"
            | "sync:import-bundle"
    ) || channel.starts_with("dialog:")
        || channel.starts_with("importer:")
        || channel.starts_with("ai:")
        || channel.starts_with("translate:")
        || channel.starts_with("updater:")
}

fn should_clear_drop_preview(active: bool, window_count: usize) -> bool {
    !active || window_count <= 1
}

fn handle_shield_and_filter_event(
    event: UserEvent,
    state: &mut WindowManagerState,
) -> Option<UserEvent> {
    match event {
        UserEvent::ShieldStatsChanged => {
            for bw in state.windows.values_mut() {
                bw.engine.on_shield_stats_changed();
            }
        }
        UserEvent::ShieldBlockedRequest {
            tab_id,
            url,
            resource_type,
            category,
            rule_matched,
            timestamp,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.on_shield_blocked_request(
                    tab_id,
                    url,
                    resource_type,
                    category,
                    rule_matched,
                    timestamp,
                );
            }
        }
        UserEvent::FilterListsUpdated {
            cosmetic_js,
            total_rules,
            lists,
            stats,
            ipc_id,
        } => {
            let target_wid = ipc_id
                .as_deref()
                .and_then(|id| state.ipc_owners.get(id).map(|(w, _, _)| *w))
                .or(state.focused_window_id)
                .or_else(|| state.windows.keys().next().copied());
            for (wid, bw) in &mut state.windows {
                if let Some(ref js) = cosmetic_js {
                    bw.engine.refresh_tab_shields_with_js(js);
                }
                bw.engine.on_filter_lists_applied_ui(&stats);
                if Some(*wid) == target_wid {
                    if let Some(ref id) = ipc_id {
                        let _ = state.proxy.send_event(UserEvent::ResolveIpc {
                            id: id.clone(),
                            ok: true,
                            payload: serde_json::json!({
                                "ok": true,
                                "totalRules": total_rules,
                                "lists": lists,
                            }),
                        });
                    }
                }
            }
        }
        other => return Some(other),
    }
    None
}

fn handle_tab_content_and_vault_event(
    event: UserEvent,
    state: &mut WindowManagerState,
) -> Option<UserEvent> {
    match event {
        UserEvent::NativeContextAction {
            tab_id,
            action,
            payload,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine
                    .on_native_context_action(tab_id, action, payload, &bw.window);
            }
        }
        UserEvent::SelectionToolbarAction {
            tab_id,
            action,
            text,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine
                    .on_selection_toolbar_action(tab_id, action, text, &bw.window);
            }
        }
        UserEvent::SelectionTranslateRequested {
            tab_id,
            request_id,
            text,
            source_lang,
            target_lang,
            origin,
            truncated,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.on_selection_translate_requested(
                    tab_id,
                    request_id,
                    text,
                    source_lang,
                    target_lang,
                    origin,
                    truncated,
                );
            }
        }
        UserEvent::SelectionTranslationResult {
            tab_id,
            request_id,
            result,
            target_lang,
            truncated,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.on_selection_translation_result(
                    &tab_id,
                    &request_id,
                    &result,
                    &target_lang,
                    truncated,
                );
            }
        }
        UserEvent::PasswordFormSubmitted {
            tab_id,
            origin,
            title,
            username,
            password,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine
                    .on_password_form_submitted(tab_id, origin, title, username, password);
            }
        }
        UserEvent::PasswordFormDetected {
            tab_id,
            origin,
            focused,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.on_password_form_detected(tab_id, origin, focused);
            }
        }
        UserEvent::PermissionPromptRequested {
            request_id,
            tab_id,
            origin,
            permission,
            protocol_scheme,
            target_app_name,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.on_permission_prompt_requested(
                    &request_id,
                    &tab_id,
                    &origin,
                    &permission,
                    protocol_scheme.as_deref(),
                    target_app_name.as_deref(),
                );
            }
        }
        UserEvent::InlineAutofillRequested {
            window_id,
            tab_id,
            origin,
            kind,
            anchor_rect,
        } => {
            let target_wid = state
                .windows
                .get(&window_id)
                .filter(|bw| bw.engine.has_tab(&tab_id))
                .map(|_| window_id)
                .or_else(|| {
                    state
                        .windows
                        .iter()
                        .find(|(_, bw)| bw.engine.has_tab(&tab_id))
                        .map(|(&wid, _)| wid)
                });
            if let Some(bw) = target_wid.and_then(|wid| state.windows.get_mut(&wid)) {
                bw.engine
                    .on_inline_autofill_requested(&tab_id, &origin, &kind, anchor_rect);
            }
        }
        other => return Some(other),
    }
    None
}

fn handle_tab_state_and_media_event(
    event: UserEvent,
    state: &mut WindowManagerState,
) -> Option<UserEvent> {
    match event {
        UserEvent::TabSuspendCompleted { tab_id, succeeded } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.on_tab_suspend_completed(tab_id, succeeded);
            }
        }
        UserEvent::TabCertificateUpdated {
            tab_id,
            url,
            certificate,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine
                    .on_tab_certificate_updated(tab_id, url, certificate);
            }
        }
        UserEvent::TabNavigationError {
            tab_id,
            url,
            kind,
            code,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine
                    .on_tab_navigation_error(tab_id, url, kind, code, &bw.window);
            }
        }
        UserEvent::TabMediaStateChanged { tab_id, is_pip } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.on_tab_media_state_changed(&tab_id, is_pip);
            }
        }
        UserEvent::ZapperElementSelected {
            tab_id,
            selector,
            stopped,
        } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine
                    .on_zapper_element_selected(&tab_id, selector, stopped);
            }
        }
        UserEvent::TabWindowCloseRequested(tab_id) => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.close_tab(&tab_id, &bw.window);
            }
        }
        UserEvent::TabProcessFailed { tab_id, code } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.on_tab_process_failed(&tab_id, &code, &bw.window);
            }
        }
        UserEvent::TabScrollYChanged { tab_id, scroll_y } => {
            if let Some(bw) = state
                .windows
                .values_mut()
                .find(|bw| bw.engine.has_tab(&tab_id))
            {
                bw.engine.on_tab_scroll_y_changed(&tab_id, scroll_y);
            }
        }
        UserEvent::TabThumbnailCaptured {
            window_id,
            tab_id,
            png_bytes,
        } => {
            if let Some(bw) = state.windows.get_mut(&window_id) {
                bw.engine.on_tab_thumbnail_captured(&tab_id, png_bytes);
            }
        }
        other => return Some(other),
    }
    None
}

fn handle_tick_metrics_and_runtime_event(
    event: UserEvent,
    state: &mut WindowManagerState,
) -> Option<UserEvent> {
    match event {
        UserEvent::FlushCoalesced => {
            let mut expired = Vec::new();
            state.ipc_owners.retain(|id, (wid, ts, ch)| {
                if !is_exempt_from_ipc_timeout(ch) && ts.elapsed() >= Duration::from_secs(120) {
                    expired.push((id.clone(), *wid));
                    false
                } else {
                    true
                }
            });
            for (id, wid) in expired {
                if let Some(bw) = state.windows.get(&wid) {
                    crate::window_manager::resolve_ipc_in_chrome(
                        &bw.chrome_webview,
                        &id,
                        false,
                        &serde_json::json!("Request timed out"),
                    );
                }
            }
            for bw in state.windows.values_mut() {
                bw.engine.flush_coalesced();
            }
            let any_dirty = state
                .windows
                .values()
                .any(|bw| bw.engine.is_coalesced_dirty());
            let any_bg_tabs = state
                .windows
                .values()
                .any(|bw| bw.engine.has_background_tabs());
            let any_telem_active = state
                .windows
                .values()
                .any(|bw| bw.engine.is_telemetry_active());
            state
                .runtime
                .shared_coalesced_dirty
                .store(any_dirty, Ordering::Release);
            state
                .runtime
                .shared_has_background_tabs
                .store(any_bg_tabs, Ordering::Release);
            state
                .runtime
                .shared_telemetry_active
                .store(any_telem_active, Ordering::Release);
        }
        UserEvent::TickTelemetry => {
            let auto_sync_wid = state
                .focused_window_id
                .filter(|wid| {
                    state
                        .windows
                        .get(wid)
                        .is_some_and(|bw| !bw.engine.is_private_window_context())
                })
                .or_else(|| {
                    state
                        .windows
                        .iter()
                        .find(|(_, bw)| {
                            !bw.engine.is_secondary_window && !bw.engine.is_private_window_context()
                        })
                        .map(|(&wid, _)| wid)
                });
            for (&wid, bw) in &mut state.windows {
                bw.engine.refresh_from_sync_if_dirty();
                bw.engine.request_background_metrics(&bw.window);
                if Some(wid) == auto_sync_wid {
                    bw.engine.maybe_tick_auto_sync();
                }
            }
            let any_telem_active = state
                .windows
                .values()
                .any(|bw| bw.engine.is_telemetry_active());
            state
                .runtime
                .shared_telemetry_active
                .store(any_telem_active, Ordering::Release);
        }
        UserEvent::TickHibernation => {
            let primary_non_private_wid = state
                .windows
                .iter()
                .find(|(_, bw)| {
                    !bw.engine.is_secondary_window && !bw.engine.is_private_window_context()
                })
                .map(|(&wid, _)| wid)
                .or_else(|| {
                    state
                        .focused_window_id
                        .filter(|wid| {
                            state
                                .windows
                                .get(wid)
                                .is_some_and(|bw| !bw.engine.is_private_window_context())
                        })
                });
            let all_tab_webviews: Vec<&crate::browser::TabWebView> = state
                .windows
                .values()
                .flat_map(|bw| bw.engine.tab_webviews_iter())
                .collect();
            let _ = crate::webview2_hooks::security_cert::sweep_expired_cert_bypasses(
                all_tab_webviews,
            );
            for (&wid, bw) in &mut state.windows {
                bw.engine.refresh_from_sync_if_dirty();
                bw.engine.sweep_idle_tabs(&bw.window);
                bw.engine.check_biometric_auto_lock(&bw.window);
                if Some(wid) == primary_non_private_wid {
                    bw.engine.maybe_tick_auto_sync();
                    bw.engine.sweep_expired_today_tabs(&bw.window);
                    if bw.engine.pilot_posture() == aether_pilot::PilotPosture::Pilot {
                        bw.engine.tick_scheduled_pilot_tasks(&bw.window);
                    }
                }
            }
            let any_bg_tabs = state
                .windows
                .values()
                .any(|bw| bw.engine.has_background_tabs());
            state
                .runtime
                .shared_has_background_tabs
                .store(any_bg_tabs, Ordering::Release);
        }
        UserEvent::MetricsReady { window_id, metrics } => {
            if let Some(bw) = state.windows.get_mut(&window_id) {
                bw.engine.on_metrics_ready(metrics, &bw.window);
            }
        }
        UserEvent::AppUpdateStateChanged(upd) => {
            for bw in state.windows.values_mut() {
                bw.engine.on_app_update_state_changed(upd.clone());
            }
        }
        UserEvent::TunnelStatusChanged(status) => {
            let port = status.proxy_port;
            let mode = status.mode;
            for bw in state.windows.values_mut() {
                bw.engine.set_effective_proxy_port(port);
                bw.engine.on_tunnel_status_changed(status.clone());
                bw.engine
                    .reconcile_tunnel_tab_migration(mode, port, &bw.window);
            }
        }
        UserEvent::ThemeChanged { window_id, theme } => {
            let mica_enabled = state
                .runtime
                .storage
                .lock()
                .ok()
                .is_some_and(|s| s.settings_ref().mica_backdrop);
            if let Some(bw) = state.windows.get(&window_id) {
                webview2_hooks::set_preferred_color_scheme(&bw.chrome_webview, &theme);
                crate::compositor::apply_window_mica_policy(
                    &bw.window,
                    &*bw.chrome_webview,
                    &theme,
                    mica_enabled,
                );
            }
        }
        UserEvent::ExtensionInstalled {
            window_id,
            ipc_id,
            extension,
            manifest,
            include_canceled,
        } => {
            let target_wid = window_id
                .filter(|wid| state.windows.contains_key(wid))
                .or(state.focused_window_id)
                .or_else(|| state.windows.keys().next().copied());
            if let Some(bw) = target_wid.and_then(|wid| state.windows.get_mut(&wid)) {
                bw.engine
                    .on_extension_installed(ipc_id, extension, manifest, include_canceled);
            }
        }
        other => return Some(other),
    }
    None
}

fn handle_async_job_event(event: UserEvent, state: &mut WindowManagerState) -> Option<UserEvent> {
    match event {
        UserEvent::SaveImageFinished {
            ipc_id,
            tab_id,
            url,
            result,
        } => {
            let target_wid = state
                .ipc_owners
                .get(&ipc_id)
                .map(|(w, _, _)| *w)
                .filter(|wid| state.windows.contains_key(wid))
                .or_else(|| {
                    state
                        .windows
                        .iter()
                        .find(|(_, bw)| bw.engine.has_tab(&tab_id))
                        .map(|(wid, _)| *wid)
                });
            if let Some(bw) = target_wid.and_then(|wid| state.windows.get_mut(&wid)) {
                bw.engine
                    .on_save_image_finished(ipc_id, tab_id, url, result);
            }
        }
        UserEvent::AiPageContextReady {
            ipc_id,
            request_id,
            cancel_flag,
            messages,
            page_title,
            page_url,
            page_text,
            summarize_lang,
            is_private,
            draft_config,
        } => {
            if let Some(wid) = state.ipc_owners.get(&ipc_id).map(|(w, _, _)| *w) {
                if let Some(bw) = state.windows.get(&wid) {
                    bw.engine
                        .on_ai_page_context_ready(browser::AiPageContextRequest {
                            ipc_id,
                            request_id,
                            cancel_flag,
                            messages,
                            page_title,
                            page_url,
                            page_text,
                            summarize_lang,
                            tab_is_private: is_private,
                            draft_config,
                        });
                }
            }
        }
        UserEvent::ImporterFinished {
            ipc_id,
            browser_id,
            result,
        } => {
            if let Some(wid) = state.ipc_owners.get(&ipc_id).map(|(w, _, _)| *w) {
                if let Some(bw) = state.windows.get_mut(&wid) {
                    bw.engine.on_importer_finished(ipc_id, browser_id, result);
                }
            }
        }
        UserEvent::DownloadSaveAsChosen { request_id, chosen } => {
            webview2_hooks::complete_save_as_download(&request_id, chosen);
        }
        other => return Some(other),
    }
    None
}

fn handle_detach_tab_to_window(
    source_window_id: tao::window::WindowId,
    tab_id: String,
    screen_pos: (Option<i32>, Option<i32>),
    size: (Option<u32>, Option<u32>),
    target: &EventLoopWindowTarget<UserEvent>,
    state: &mut WindowManagerState,
) {
    let (screen_x, screen_y) = screen_pos;
    let (width, height) = size;
    state.update_drop_preview(None);
    let cursor = browser::get_cursor_screen_pos().or(screen_x.zip(screen_y));
    if let Some((target_wid, ratio)) =
        cursor.and_then(|(cx, cy)| state.find_redock_target_window(source_window_id, cx, cy))
    {
        if let Some(live) = state
            .windows
            .get_mut(&source_window_id)
            .and_then(|bw| bw.engine.extract_tab_for_reparent(&tab_id, &bw.window))
        {
            if let Some(tbw) = state.windows.get_mut(&target_wid) {
                match tbw.engine.adopt_redocked_live_tab(live, ratio, &tbw.window) {
                    Ok(()) => {
                        tbw.window.set_focus();
                        tbw.engine.on_window_focused();
                    }
                    Err((err, returned_live)) => {
                        eprintln!("[aether-tab-transfer] redock rejected: {err}");
                        if let Some(sbw) = state.windows.get_mut(&source_window_id) {
                            sbw.engine
                                .adopt_detached_live_tab(*returned_live, &sbw.window);
                        }
                    }
                }
            } else if let Some(sbw) = state.windows.get_mut(&source_window_id) {
                sbw.engine.adopt_detached_live_tab(live, &sbw.window);
            }
            return;
        }
    }
    let Some(live) = state
        .windows
        .get_mut(&source_window_id)
        .and_then(|bw| bw.engine.extract_tab_for_reparent(&tab_id, &bw.window))
    else {
        return;
    };
    let payload = DetachedWindowPayload {
        url: Some(live.tab.url.clone()),
        title: Some(live.tab.title.clone()),
        workspace_id: Some(live.tab.workspace_id.clone()),
        is_private: Some(live.tab.is_private),
        is_muted: Some(live.tab.is_muted),
        zoom_factor: Some(live.tab.zoom_factor),
        scroll_y: live.tab.scroll_y,
        screen_x: cursor.map(|(x, _)| x).or(screen_x),
        screen_y: cursor.map(|(_, y)| y).or(screen_y),
        width,
        height,
        ..Default::default()
    };
    if let Err(Some(returned_live)) =
        state.create_browser_window_with_fallback(target, true, Some(&payload), Some(live))
    {
        if let Some(sbw) = state.windows.get_mut(&source_window_id) {
            sbw.engine
                .adopt_detached_live_tab(*returned_live, &sbw.window);
        }
    }
}

fn handle_drag_broadcast_and_exit_event(
    event: UserEvent,
    target: &EventLoopWindowTarget<UserEvent>,
    control_flow: &mut ControlFlow,
    state: &mut WindowManagerState,
) {
    match event {
        UserEvent::RequestExit(window_id) => {
            state.close_browser_window(window_id);
            if state.windows.is_empty() {
                *control_flow = ControlFlow::Exit;
            }
        }
        UserEvent::QuitApp => {
            crate::browser::cancel_all_pilot_runs();
            state.quit_all_windows();
            *control_flow = ControlFlow::Exit;
        }
        UserEvent::DetachTabToWindow {
            source_window_id,
            tab_id,
            screen_x,
            screen_y,
            width,
            height,
        } => handle_detach_tab_to_window(
            source_window_id,
            tab_id,
            (screen_x, screen_y),
            (width, height),
            target,
            state,
        ),
        UserEvent::DragTabHover {
            source_window_id,
            active,
        } => {
            if should_clear_drop_preview(active, state.windows.len()) {
                state.update_drop_preview(None);
            } else {
                let target_win = browser::get_cursor_screen_pos()
                    .and_then(|(cx, cy)| state.find_redock_target_window(source_window_id, cx, cy));
                state.update_drop_preview(target_win);
            }
        }
        UserEvent::SettingsUpdatedBroadcast {
            source_window_id,
            settings,
        } => {
            browser::mark_sync_dirty();
            for (&wid, bw) in &mut state.windows {
                if should_broadcast_to_sibling(source_window_id, wid) {
                    bw.engine
                        .on_settings_synced_from_sibling(&settings, &bw.window);
                }
            }
        }
        UserEvent::WorkspacesUpdatedBroadcast {
            source_window_id,
            workspaces,
            deleted_workspace_id,
        } => {
            browser::mark_sync_dirty();
            for (&wid, bw) in &mut state.windows {
                if should_broadcast_to_sibling(source_window_id, wid) {
                    bw.engine.on_workspaces_synced_from_sibling(
                        &workspaces,
                        deleted_workspace_id.as_deref(),
                        &bw.window,
                    );
                }
            }
        }
        UserEvent::TabGroupsUpdatedBroadcast {
            source_window_id,
            tab_groups,
            deleted_group_id,
        } => {
            for (&wid, bw) in &mut state.windows {
                if should_broadcast_to_sibling(source_window_id, wid) {
                    bw.engine.on_tab_groups_synced_from_sibling(
                        &tab_groups,
                        deleted_group_id.as_deref(),
                    );
                }
            }
        }
        UserEvent::ClearBrowsingDataBroadcast {
            source_window_id,
            target_partition,
            wipe,
            cleared_downloads,
            download_cutoff,
        } => {
            for (&wid, bw) in &mut state.windows {
                if should_broadcast_to_sibling(source_window_id, wid) {
                    bw.engine.on_clear_browsing_data_from_sibling(
                        target_partition.as_deref(),
                        &wipe,
                        cleared_downloads,
                        download_cutoff,
                    );
                }
            }
        }
        UserEvent::BroadcastEvent {
            source_window_id,
            channel,
            payload,
        } => {
            for (&wid, bw) in &state.windows {
                if should_broadcast_to_sibling(source_window_id, wid) {
                    bw.engine.emit(&channel, payload.clone());
                }
            }
        }
        UserEvent::ExtensionsUpdatedBroadcast {
            source_window_id,
            manifest,
            action,
            ext_id,
            enabled,
        } => {
            let payload = serde_json::json!(&manifest);
            for (&wid, bw) in &mut state.windows {
                if should_broadcast_to_sibling(source_window_id, wid) {
                    bw.engine.on_extensions_updated_from_sibling(
                        &manifest,
                        &action,
                        ext_id.as_deref(),
                        enabled,
                    );
                    bw.engine.emit("event:extensions-updated", payload.clone());
                }
            }
        }
        UserEvent::PilotStateReloadBroadcast {
            source_window_id,
            kind,
        } => {
            for (&wid, bw) in &mut state.windows {
                if should_broadcast_to_sibling(source_window_id, wid) {
                    bw.engine.reload_pilot_state_from_sibling(&kind);
                }
            }
        }
        UserEvent::LiveFoldersUpdated {
            items_by_folder,
            polled_at_by_folder,
            ipc_id,
        } => {
            if let Ok(mut cache) = state.runtime.live_folder_items.lock() {
                for (fid, items) in items_by_folder {
                    cache.insert(fid, items);
                }
            }
            if let Ok(mut folders) = state.runtime.tab_folders.lock() {
                for f in folders.iter_mut() {
                    if let Some(&ts) = polled_at_by_folder.get(&f.id) {
                        if let Some(ref mut cfg) = f.live_config {
                            cfg.last_polled_at = ts;
                        }
                    }
                }
            }
            let payload = state.runtime.folders_with_live_items_json();
            for bw in state.windows.values() {
                bw.engine.emit("event:folders-updated", payload.clone());
            }
            if let Some(id) = ipc_id {
                let _ = state.proxy.send_event(UserEvent::ResolveIpc {
                    id,
                    ok: true,
                    payload,
                });
            }
        }
        UserEvent::VoiceEvent { channel, payload } => {
            for bw in state.windows.values() {
                bw.engine.emit(&channel, payload.clone());
            }
        }
        UserEvent::ExtensionRegisteredInProfile {
            ext_id,
            profile_key,
            chromium_id,
        } => {
            let changed_manifest =
                state
                    .runtime
                    .record_extension_chromium_id(&ext_id, &profile_key, &chromium_id);
            let current_manifest = changed_manifest
                .clone()
                .unwrap_or_else(|| state.runtime.get_extensions());
            if let Some(ext) = current_manifest.get(&ext_id) {
                if !ext.enabled {
                    for bw in state.windows.values() {
                        bw.engine
                            .toggle_extension_on_profile(ext, &profile_key, false);
                    }
                }
            }
            if let Some(manifest) = changed_manifest {
                let payload = serde_json::json!(manifest);
                for bw in state.windows.values() {
                    bw.engine.emit("event:extensions-updated", payload.clone());
                }
            }
        }
        _ => {}
    }
}

pub(crate) fn handle_user_event_ops(
    event: UserEvent,
    target: &EventLoopWindowTarget<UserEvent>,
    control_flow: &mut ControlFlow,
    state: &mut WindowManagerState,
) {
    let Some(event) = handle_shield_and_filter_event(event, state) else {
        return;
    };
    let Some(event) = handle_tab_content_and_vault_event(event, state) else {
        return;
    };
    let Some(event) = handle_tab_state_and_media_event(event, state) else {
        return;
    };
    let Some(event) = handle_tick_metrics_and_runtime_event(event, state) else {
        return;
    };
    let Some(event) = handle_async_job_event(event, state) else {
        return;
    };
    handle_drag_broadcast_and_exit_event(event, target, control_flow, state);
}

#[cfg(test)]
mod tests {
    use super::{should_broadcast_to_sibling, should_clear_drop_preview};

    #[test]
    fn sibling_broadcast_and_drop_preview_helpers_behave_accurately() {
        // SAFETY: `WindowId::dummy` produces a synthetic ID used solely for pure equality checks in unit tests.
        let w1 = unsafe { tao::window::WindowId::dummy() };
        assert!(!should_broadcast_to_sibling(Some(w1), w1));
        assert!(should_broadcast_to_sibling(None, w1));

        assert!(should_clear_drop_preview(false, 3));
        assert!(should_clear_drop_preview(true, 1));
        assert!(should_clear_drop_preview(true, 0));
        assert!(!should_clear_drop_preview(true, 2));
    }
}
