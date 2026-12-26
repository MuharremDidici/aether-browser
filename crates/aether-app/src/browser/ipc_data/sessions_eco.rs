//! Session snapshots, crash recovery, performance/memory trimming, eco mode, and resource limiter IPC.

use super::super::ipc_router::{arg_str, merge_json_object_patch, require_bool};
use super::super::{BrowserEngine, IpcMessage, IpcReply};
use crate::events::UserEvent;
use crate::limiter;
use crate::webview2_hooks;
use aether_core::models::{
    now_millis, ClosedTabEntry, EcoMode, EcoPolicy, ProcessMetric, ResourceLimiterConfig, SavedTab,
    SessionData, SplitViewState, Tab, TabGroup, Workspace, INTERNAL_PROTOCOL,
};
use aether_core::telemetry::ProcessRole;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::time::Instant;
use tao::window::Window;
use uuid::Uuid;

/// Selects ONLY background/suspended tab renderer PIDs for safe memory trimming,
/// strictly excluding the host process (`host_pid`), Chrome UI processes, GPU/Browser/
/// Utility/Plugin processes, and any renderer serving an active or visible split-view tab.
pub(super) fn select_safe_trim_pids(
    roles: &HashMap<u32, ProcessRole>,
    tab_map: &HashMap<u32, (String, String)>,
    metrics_processes: &[ProcessMetric],
    visible_tab_ids: &[String],
    active_tab_id: Option<&str>,
    chrome_process_pids: &[(u32, String)],
    host_pid: u32,
) -> Vec<u32> {
    let is_visible_tab = |tid: &str| -> bool {
        active_tab_id == Some(tid) || visible_tab_ids.iter().any(|v| v == tid)
    };

    let mut excluded: HashSet<u32> = HashSet::new();
    excluded.insert(0);
    excluded.insert(host_pid);
    for &(pid, _) in chrome_process_pids {
        if pid > 0 {
            excluded.insert(pid);
        }
    }
    for (&pid, &role) in roles {
        if role != ProcessRole::Renderer {
            excluded.insert(pid);
        }
    }
    for (&pid, (tid, _)) in tab_map {
        if is_visible_tab(tid) {
            excluded.insert(pid);
        }
    }
    for proc_m in metrics_processes {
        if proc_m.proc_type != "Renderer" {
            excluded.insert(proc_m.pid);
        }
        if proc_m.tab_id.as_deref().is_some_and(is_visible_tab) {
            excluded.insert(proc_m.pid);
        }
    }

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (&pid, (tid, _)) in tab_map {
        if !tid.is_empty()
            && roles.get(&pid) == Some(&ProcessRole::Renderer)
            && !excluded.contains(&pid)
            && seen.insert(pid)
        {
            out.push(pid);
        }
    }
    for proc_m in metrics_processes {
        if proc_m.proc_type == "Renderer"
            && proc_m.tab_id.as_deref().is_some_and(|tid| !tid.is_empty())
            && !excluded.contains(&proc_m.pid)
            && seen.insert(proc_m.pid)
        {
            out.push(proc_m.pid);
        }
    }
    out
}

pub fn parse_limiter_update(
    current: &ResourceLimiterConfig,
    patch: Option<&Value>,
) -> Result<ResourceLimiterConfig, String> {
    let mut cur = serde_json::to_value(current).unwrap_or(json!({}));
    merge_json_object_patch(&mut cur, patch, "ResourceLimiterConfig")?;
    serde_json::from_value::<ResourceLimiterConfig>(cur)
        .map(|c| c.clamped())
        .map_err(|e| format!("Invalid ResourceLimiterConfig payload: {e}"))
}

pub fn resolve_session_save_tabs(
    tabs: &[Tab],
    active_workspace_id: &str,
    is_private_workspace: bool,
    fallback_arg: Option<&Value>,
) -> Vec<SavedTab> {
    if is_private_workspace {
        return Vec::new();
    }
    let mut saved_tabs: Vec<SavedTab> = tabs
        .iter()
        .filter(|t| {
            t.workspace_id == active_workspace_id
                && !t.is_private
                && !t.url.starts_with(INTERNAL_PROTOCOL)
        })
        .map(|t| SavedTab {
            id: t.id.clone(),
            url: t.url.clone(),
            title: t.title.clone(),
            favicon: t.favicon.clone(),
            is_pinned: t.is_pinned,
            is_muted: t.is_muted,
            group_id: t.group_id.clone(),
            workspace_id: t.workspace_id.clone(),
            zoom_factor: t.zoom_factor,
            scroll_y: t.scroll_y,
            island_id: t.island_id.clone(),
            pin_tier: t.pin_tier.clone(),
            essential_container_id: t.essential_container_id.clone(),
            folder_id: t.folder_id.clone(),
            last_touched_at: if t.last_touched_at > 0 {
                t.last_touched_at
            } else {
                now_millis()
            },
        })
        .collect();

    if saved_tabs.is_empty() {
        if let Some(arr) = fallback_arg.and_then(|v| v.as_array()) {
            for item in arr {
                if item.get("isPrivate").and_then(|v| v.as_bool()) == Some(true) {
                    continue;
                }
                let url = item
                    .get("url")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .unwrap_or("");
                if url.is_empty() || url.starts_with(INTERNAL_PROTOCOL) {
                    continue;
                }
                let title = item
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or(url)
                    .to_string();
                saved_tabs.push(SavedTab {
                    id: Uuid::new_v4().to_string(),
                    url: url.to_string(),
                    title,
                    favicon: String::new(),
                    is_pinned: false,
                    is_muted: false,
                    group_id: None,
                    workspace_id: active_workspace_id.to_string(),
                    zoom_factor: 1.0,
                    scroll_y: None,
                    island_id: None,
                    pin_tier: "none".into(),
                    essential_container_id: None,
                    folder_id: None,
                    last_touched_at: now_millis(),
                });
            }
        }
    }

    saved_tabs
}

impl BrowserEngine {
    pub(super) fn handle_ipc_perf_deferred(
        &mut self,
        msg: &IpcMessage,
        window: &Window,
    ) -> Option<IpcReply> {
        match msg.channel.as_str() {
            "perf:trim-memory" => Some(self.handle_perf_trim_memory_deferred(msg, window)),
            _ => None,
        }
    }

    fn handle_perf_trim_memory_deferred(&mut self, msg: &IpcMessage, window: &Window) -> IpcReply {
        let visible = self.visible_tab_ids();
        for (tid, wv) in &self.tab_state.tab_webviews {
            let tab_meta = self.tabs.iter().find(|t| &t.id == tid);
            let is_suspended = tab_meta.map(|t| t.is_suspended).unwrap_or(false);
            let is_protected = tab_meta.map(|t| t.is_audible || t.is_pip).unwrap_or(false)
                || self
                    .tab_state
                    .tab_media_states
                    .get(tid)
                    .map(|m| m.is_pip)
                    .unwrap_or(false);
            if !visible.contains(tid) && !is_protected {
                if webview2_hooks::set_memory_usage_target_low(wv, true) {
                    super::super::tab_suspension::record_low_memory_for_hidden_tab(
                        &mut self.tab_state.tab_visual_state,
                        tid,
                        true,
                        || {
                            let _ = wv.set_visible(false);
                        },
                    );
                }
                if !is_suspended {
                    webview2_hooks::cdp::collect_garbage_cdp(wv);
                }
            }
        }
        if let Some(chrome_wv) = self.chrome.chrome_webview.clone() {
            self.refresh_chrome_process_pids(&*chrome_wv);
        }
        self.request_background_metrics(window);
        let (roles, tab_map) = self.collect_webview_roles();
        let pids = select_safe_trim_pids(
            &roles,
            &tab_map,
            &self.telemetry.latest_metrics.processes,
            &visible,
            self.tab_state.active_tab_id.as_deref(),
            &self.telemetry.chrome_process_pids,
            std::process::id(),
        );
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        if let Err(err) = super::super::bg_pool::shared_bg_io_pool().submit(move || {
            let (trimmed_count, freed_kb) = if pids.is_empty() {
                (0, 0)
            } else {
                limiter::trim_process_memory_with_delta(&pids)
            };
            let _ = proxy.send_event(UserEvent::ResolveIpc {
                id: ipc_id,
                ok: true,
                payload: json!({
                    "ok": true,
                    "trimmedProcesses": trimmed_count,
                    "freedMB": freed_kb / 1024,
                    "freedKB": freed_kb,
                }),
            });
        }) {
            eprintln!("[aether] failed to submit perf:trim-memory job: {err}");
            return IpcReply::Immediate(
                msg.id.clone(),
                false,
                json!(format!("Background pool unavailable: {err}")),
            );
        }
        IpcReply::Deferred
    }

    pub(super) fn handle_ipc_perf_and_eco(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "perf:get-metrics" => {
                if let Some(chrome_wv) = self.chrome.chrome_webview.clone() {
                    self.refresh_chrome_process_pids(&*chrome_wv);
                }
                self.request_background_metrics(window);
                Ok(json!(self.telemetry.latest_metrics))
            }
            "perf:set-eco-mode" => self.handle_perf_set_eco_mode(args, window),
            "perf:update-eco-policy" => self.handle_perf_update_eco_policy(args, window),
            "perf:update-limiter" => self.handle_perf_update_limiter(args, window),
            "perf:kill-tab" => Ok(json!(self.kill_tab_process(&arg_str(args, 0), window))),
            "perf:set-telemetry-active" => {
                let active = match args.first() {
                    Some(Value::Object(obj)) => match obj.get("active").and_then(|a| a.as_bool()) {
                        Some(v) => v,
                        None => return Some(Err("Expected boolean field 'active'".to_string())),
                    },
                    Some(_) => match require_bool(args, 0, "active") {
                        Ok(v) => v,
                        Err(e) => return Some(Err(e)),
                    },
                    None => false,
                };
                self.telemetry.renderer_active = active;
                self.sync_telemetry_active();
                if active {
                    if let Some(chrome_wv) = self.chrome.chrome_webview.clone() {
                        self.refresh_chrome_process_pids(&*chrome_wv);
                    }
                    self.request_background_metrics(window);
                }
                Ok(json!(true))
            }
            _ => return None,
        };
        Some(res)
    }

    fn handle_perf_set_eco_mode(
        &mut self,
        args: &[Value],
        window: &Window,
    ) -> Result<Value, String> {
        let raw_mode = args
            .first()
            .ok_or_else(|| "Invalid EcoMode payload: missing mode".to_string())?;
        let mode: EcoMode = serde_json::from_value(raw_mode.clone())
            .map_err(|e| format!("Invalid EcoMode payload: {e}"))?;
        let policy = self.hibernation_lock().set_eco_mode(mode);
        self.security
            .block_heavy_media
            .store(policy.block_heavy_media, Ordering::Relaxed);
        let mut s = self.storage_lock().settings();
        s.eco = policy.clone();
        self.save_and_emit_settings(s);
        self.apply_memory_target_all();
        self.apply_eco_throttle_all();
        let active_effective =
            self.effective_theme_for_workspace(&self.tab_state.active_workspace_id);
        let (mica_enabled, theme_modifiers) = {
            let storage = self.storage_lock();
            let cfg = storage.settings_ref();
            (
                cfg.mica_backdrop,
                crate::compositor::theme_modifiers_from_settings(
                    cfg,
                    self.is_private_window_context(),
                ),
            )
        };
        if let Some(ref chrome_wv) = self.chrome.chrome_webview {
            crate::compositor::apply_window_mica_policy_with_modifiers(
                window,
                &**chrome_wv,
                &active_effective,
                theme_modifiers,
                mica_enabled,
            );
        } else {
            crate::compositor::apply_dwm_window_theme_with_live_modifiers(
                window,
                &active_effective,
                Some(theme_modifiers),
            );
        }
        self.layout_webviews(window);
        self.sweep_delayed_suspends();
        Ok(json!(policy))
    }

    fn handle_perf_update_eco_policy(
        &mut self,
        args: &[Value],
        window: &Window,
    ) -> Result<Value, String> {
        let mut cur = serde_json::to_value(self.hibernation_lock().policy()).unwrap_or(json!({}));
        merge_json_object_patch(&mut cur, args.first(), "EcoPolicy")?;
        let next = serde_json::from_value::<EcoPolicy>(cur)
            .map_err(|e| format!("Invalid EcoPolicy payload: {e}"))?;
        let prev_reduce_motion = self.hibernation_lock().policy().reduce_motion;
        let policy = self.hibernation_lock().update_policy(next);
        self.security
            .block_heavy_media
            .store(policy.block_heavy_media, Ordering::Relaxed);
        let mut s = self.storage_lock().settings();
        s.eco = policy.clone();
        self.save_and_emit_settings(s);
        self.apply_memory_target_all();
        self.apply_eco_throttle_all();
        if prev_reduce_motion != policy.reduce_motion {
            let active_effective =
                self.effective_theme_for_workspace(&self.tab_state.active_workspace_id);
            let (mica_enabled, theme_modifiers) = {
                let storage = self.storage_lock();
                let cfg = storage.settings_ref();
                (
                    cfg.mica_backdrop,
                    crate::compositor::theme_modifiers_from_settings(
                        cfg,
                        self.is_private_window_context(),
                    ),
                )
            };
            if let Some(ref chrome_wv) = self.chrome.chrome_webview {
                crate::compositor::apply_window_mica_policy_with_modifiers(
                    window,
                    &**chrome_wv,
                    &active_effective,
                    theme_modifiers,
                    mica_enabled,
                );
            } else {
                crate::compositor::apply_dwm_window_theme_with_live_modifiers(
                    window,
                    &active_effective,
                    Some(theme_modifiers),
                );
            }
            self.layout_webviews(window);
        }
        Ok(json!(policy))
    }

    fn handle_perf_update_limiter(
        &mut self,
        args: &[Value],
        window: &Window,
    ) -> Result<Value, String> {
        let next = {
            let storage = self.storage_lock();
            parse_limiter_update(&storage.settings_ref().resource_limiter, args.first())?
        };
        self.cpu_limiter_lock()
            .set_limit(next.cpu_limit_enabled, next.cpu_limit_percent);
        self.apply_network_limiter_all(&next);
        if next.ram_limit_enabled
            && self.telemetry.latest_metrics.total_memory_mb > next.ram_limit_mb
        {
            self.enforce_ram_limit(
                self.telemetry.latest_metrics.total_memory_mb,
                next.ram_limit_mb,
                next.ram_hard_limit,
                window,
            );
        }
        let mut s = self.storage_lock().settings();
        s.resource_limiter = next.clone();
        self.save_and_emit_settings(s);
        Ok(json!(next))
    }

    fn resolve_non_private_workspace_fallback(&self) -> (HashSet<String>, String) {
        let non_private_ws_ids: HashSet<String> = self
            .tab_state
            .workspaces
            .iter()
            .filter(|w| !w.is_private)
            .map(|w| w.id.clone())
            .collect();
        let fallback_ws = if non_private_ws_ids.contains(&self.tab_state.active_workspace_id) {
            self.tab_state.active_workspace_id.clone()
        } else {
            self.tab_state
                .workspaces
                .iter()
                .find(|w| !w.is_private)
                .map(|w| w.id.clone())
                .unwrap_or_else(|| "ws-default".into())
        };
        (non_private_ws_ids, fallback_ws)
    }

    fn build_restored_tab(
        &self,
        st: SavedTab,
        non_private_ws_ids: &HashSet<String>,
        fallback_ws: &str,
        hibernated: bool,
        clamp_zoom: bool,
    ) -> Tab {
        let target_ws = if non_private_ws_ids.contains(&st.workspace_id) {
            st.workspace_id
        } else {
            fallback_ws.to_string()
        };
        let valid_group_id = st.group_id.filter(|gid| {
            self.tab_state
                .tab_groups
                .iter()
                .any(|g| g.id == *gid && g.workspace_id == target_ws)
        });
        let zoom_factor = if clamp_zoom {
            if st.zoom_factor.is_finite() {
                st.zoom_factor.clamp(0.25, 3.0)
            } else {
                1.0
            }
        } else {
            st.zoom_factor
        };
        Tab {
            id: Uuid::new_v4().to_string(),
            url: st.url,
            title: st.title,
            favicon: st.favicon,
            is_loading: false,
            can_go_back: false,
            can_go_forward: false,
            is_pinned: st.is_pinned,
            is_muted: st.is_muted,
            is_audible: false,
            is_hibernated: hibernated,
            group_id: valid_group_id,
            workspace_id: target_ws,
            memory_kb: 0,
            cpu_percent: 0.0,
            last_active_at: now_millis(),
            is_private: false,
            zoom_factor,
            scroll_y: st.scroll_y,
            blocked_count: Some(0),
            parent_tab_id: None,
            island_id: st.island_id,
            is_suspended: false,
            media_paused: false,
            is_pip: false,
            thumbnail_url: None,
            pin_tier: if st.pin_tier.trim().is_empty() {
                if st.is_pinned {
                    "workspace".into()
                } else {
                    "none".into()
                }
            } else {
                st.pin_tier
            },
            essential_container_id: st.essential_container_id,
            folder_id: st.folder_id,
            last_touched_at: if st.last_touched_at > 0 {
                st.last_touched_at
            } else {
                now_millis()
            },
        }
    }

    pub(super) fn handle_ipc_sessions(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "sessions:list" => Ok(json!(self.storage_lock().list_session_snapshots())),
            "sessions:save" => {
                let name = arg_str(args, 0);
                let is_private_ws = self
                    .tab_state
                    .workspaces
                    .iter()
                    .find(|w| w.id == self.tab_state.active_workspace_id)
                    .map(|w| w.is_private)
                    .unwrap_or(false);
                if is_private_ws {
                    return Some(Err(
                        "Cannot save session snapshot in a private workspace".into()
                    ));
                }
                let mut saved_tabs = resolve_session_save_tabs(
                    &self.tabs,
                    &self.tab_state.active_workspace_id,
                    is_private_ws,
                    args.get(1),
                );
                let mut storage = self.storage_lock();
                let forgetful_domains = &storage.settings_ref().shield.forgetful_domains;
                saved_tabs.retain(|t| {
                    !super::super::forgetful::is_url_forgetful(&t.url, forgetful_domains)
                });
                storage
                    .save_session_snapshot(name, saved_tabs)
                    .map(|snap| json!(snap))
                    .map_err(|e| format!("Failed to save session snapshot: {e}"))
            }
            "sessions:restore" => Ok(json!(self.restore_named_session(&arg_str(args, 0), window))),
            "sessions:delete" => Ok(json!(self
                .storage_lock()
                .delete_session_snapshot(&arg_str(args, 0)))),
            "session:restore-crash" => Ok(self.restore_crash_session()),
            _ => return None,
        };
        Some(res)
    }

    fn restore_named_session(&mut self, id: &str, window: &Window) -> bool {
        let (snap_opt, forgetful_domains) = {
            let storage = self.storage_lock();
            (
                storage.get_session_snapshot(id),
                storage.settings_ref().shield.forgetful_domains.clone(),
            )
        };
        let Some(snap) = snap_opt else {
            return false;
        };
        let (non_private_ws_ids, fallback_ws) = self.resolve_non_private_workspace_fallback();
        let mut first_new_id: Option<String> = None;
        for st in snap.tabs {
            if super::super::forgetful::is_url_forgetful(&st.url, &forgetful_domains) {
                continue;
            }
            let is_first = first_new_id.is_none();
            let hibernated = !is_first && !st.url.starts_with(INTERNAL_PROTOCOL);
            let tab =
                self.build_restored_tab(st, &non_private_ws_ids, &fallback_ws, hibernated, false);
            if is_first {
                first_new_id = Some(tab.id.clone());
            }
            self.tabs.push(tab);
        }
        if let Some(first_id) = first_new_id {
            self.activate_tab(&first_id, window);
        } else {
            self.emit_tabs_now();
        }
        true
    }

    fn restore_crash_session(&mut self) -> Value {
        self.session.unclean_shutdown = false;
        let mut restored = 0usize;
        let existing_urls: HashSet<String> = self.tabs.iter().map(|t| t.url.clone()).collect();
        let (non_private_ws_ids, fallback_ws) = self.resolve_non_private_workspace_fallback();
        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();
        let to_restore = std::mem::take(&mut self.session.crash_session_tabs);
        for st in to_restore {
            if st.url.starts_with(INTERNAL_PROTOCOL)
                || existing_urls.contains(&st.url)
                || super::super::forgetful::is_url_forgetful(&st.url, &forgetful_domains)
            {
                continue;
            }
            let tab = self.build_restored_tab(st, &non_private_ws_ids, &fallback_ws, true, true);
            self.tabs.push(tab);
            restored += 1;
        }
        if restored > 0 {
            self.emit_tabs_now();
            self.persist_session();
        }
        json!({ "ok": true, "restoredCount": restored })
    }

    /// Marks session state dirty; flushed after `SESSION_SAVE_DEBOUNCE` (~2s) and on shutdown.
    pub fn persist_session(&mut self) {
        if self.is_secondary_window {
            return;
        }
        self.session.coalesce.session_dirty = true;
        self.mark_coalesced_dirty();
    }

    pub fn persist_session_now(&mut self) {
        if self.is_secondary_window {
            self.session.coalesce.session_dirty = false;
            return;
        }
        self.session.coalesce.session_dirty = false;
        self.session.coalesce.last_session_persist = Instant::now();
        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();
        let session = build_session_data(self, &[self], &forgetful_domains, 20);
        let mut storage = self.storage_lock();
        if let Err(err) = storage.save_session(session) {
            eprintln!(
                "[aether] failed to save session to {}: {err}",
                storage.data_dir().join("session.json").display()
            );
        }
    }
}

pub(in crate::browser) struct SessionBuildInput<'a> {
    pub active_workspace_id: &'a str,
    pub active_tab_id: Option<&'a str>,
    pub split_view: &'a SplitViewState,
    pub workspaces: &'a [Workspace],
    pub tab_groups: &'a [TabGroup],
    pub primary_closed_tabs: &'a [ClosedTabEntry],
    pub primary_tabs: &'a [Tab],
    pub window_tab_lists: &'a [&'a [Tab]],
    pub forgetful_domains: &'a [String],
    pub closed_limit: usize,
}

pub(in crate::browser) fn build_session_data_from_parts(
    input: SessionBuildInput<'_>,
) -> SessionData {
    let active_is_private_or_forgetful = input
        .active_tab_id
        .and_then(|id| input.primary_tabs.iter().find(|t| t.id == id))
        .map(|t| {
            t.is_private
                || super::super::forgetful::is_url_forgetful(&t.url, input.forgetful_domains)
        })
        .unwrap_or(false);

    let closed_tabs: Vec<Tab> = input
        .primary_closed_tabs
        .iter()
        .filter(|c| !super::super::forgetful::is_url_forgetful(&c.url, input.forgetful_domains))
        .take(input.closed_limit)
        .map(|c| Tab {
            id: Uuid::new_v4().to_string(),
            url: c.url.clone(),
            title: c.title.clone(),
            favicon: c.favicon.clone(),
            is_loading: false,
            can_go_back: false,
            can_go_forward: false,
            is_pinned: c.is_pinned,
            is_muted: false,
            is_audible: false,
            is_hibernated: true,
            group_id: c.group_id.clone(),
            workspace_id: c.workspace_id.clone(),
            memory_kb: 0,
            cpu_percent: 0.0,
            last_active_at: c.closed_at,
            is_private: false,
            zoom_factor: 1.0,
            scroll_y: None,
            blocked_count: None,
            parent_tab_id: None,
            island_id: None,
            is_suspended: false,
            media_paused: false,
            is_pip: false,
            thumbnail_url: None,
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: c.closed_at,
        })
        .collect();

    let mut saved_tabs: Vec<SavedTab> = Vec::new();
    for tabs in input.window_tab_lists {
        for t in *tabs {
            if !t.is_private
                && !super::super::forgetful::is_url_forgetful(&t.url, input.forgetful_domains)
            {
                saved_tabs.push(SavedTab {
                    id: t.id.clone(),
                    url: t.url.clone(),
                    title: t.title.clone(),
                    favicon: t.favicon.clone(),
                    is_pinned: t.is_pinned,
                    is_muted: t.is_muted,
                    group_id: t.group_id.clone(),
                    workspace_id: t.workspace_id.clone(),
                    zoom_factor: t.zoom_factor,
                    scroll_y: t.scroll_y,
                    island_id: t.island_id.clone(),
                    pin_tier: t.pin_tier.clone(),
                    essential_container_id: t.essential_container_id.clone(),
                    folder_id: t.folder_id.clone(),
                    last_touched_at: if t.last_touched_at > 0 {
                        t.last_touched_at
                    } else {
                        now_millis()
                    },
                });
            }
        }
    }

    SessionData {
        version: 2,
        saved_at: now_millis(),
        active_workspace_id: input.active_workspace_id.to_string(),
        active_tab_id: if active_is_private_or_forgetful {
            None
        } else {
            input.active_tab_id.map(str::to_string)
        },
        split_view: input.split_view.clone(),
        workspaces: input.workspaces.to_vec(),
        tab_groups: input.tab_groups.to_vec(),
        tabs: saved_tabs,
        closed_tabs,
        unclean_shutdown: true,
    }
}

pub(in crate::browser) fn build_session_data(
    primary: &BrowserEngine,
    engines: &[&BrowserEngine],
    forgetful_domains: &[String],
    closed_limit: usize,
) -> SessionData {
    let window_tab_lists: Vec<&[Tab]> = engines.iter().map(|e| e.tabs.as_slice()).collect();
    build_session_data_from_parts(SessionBuildInput {
        active_workspace_id: &primary.tab_state.active_workspace_id,
        active_tab_id: primary.tab_state.active_tab_id.as_deref(),
        split_view: &primary.tab_state.split_view,
        workspaces: &primary.tab_state.workspaces,
        tab_groups: &primary.tab_state.tab_groups,
        primary_closed_tabs: &primary.tab_state.closed_tabs,
        primary_tabs: &primary.tabs,
        window_tab_lists: &window_tab_lists,
        forgetful_domains,
        closed_limit,
    })
}
