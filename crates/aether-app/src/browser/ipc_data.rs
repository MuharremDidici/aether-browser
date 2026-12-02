use super::{
    arg_str, merge_json_object_patch, BrowserEngine, IpcMessage, IpcReply, WebViewVisualState,
};
use crate::events::UserEvent;
use crate::limiter;
use crate::updater;
use crate::webview2_hooks;
use aether_core::importer;
use aether_core::models::{
    now_millis, BrowserSettings, DownloadItem, EcoMode, EcoPolicy, HistoryEntry, ImportResult,
    ResourceLimiterConfig, SavedTab, SiteBoostConfig, Tab, APP_VERSION, INTERNAL_PROTOCOL,
};
use aether_core::omnibox::{build_omnibox_suggestions_with_workspace, OmniboxWorkspaceContext};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Instant;
use tao::window::Window;
use uuid::Uuid;

/// Compiles a typed `SiteBoostConfig` into live CSS matching `aetherClient.ts::compileBoostCss`.
pub fn compile_boost_css(cfg: &SiteBoostConfig, raw_extra: Option<&Value>) -> String {
    if !cfg.enabled {
        return String::new();
    }
    let mut rules: Vec<String> = Vec::new();
    let mut filters: Vec<&str> = Vec::new();

    let sepia_extra = cfg.sepia_tint
        || raw_extra
            .and_then(|v| v.get("sepiaTint"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
    let grayscale_extra = cfg.grayscale
        || raw_extra
            .and_then(|v| v.get("grayscale"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
    let hide_images = cfg.hide_images
        || raw_extra
            .and_then(|v| v.get("hideImages"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

    if cfg.force_dark {
        filters.push("invert(0.92) hue-rotate(180deg)");
    }
    if sepia_extra || cfg.reader_tint.eq_ignore_ascii_case("sepia") {
        filters.push("sepia(0.28) contrast(0.96)");
    }
    if grayscale_extra || cfg.reader_tint.eq_ignore_ascii_case("grayscale") {
        filters.push("grayscale(1)");
    }
    if !filters.is_empty() {
        rules.push(format!("html {{ filter: {} !important; }}", filters.join(" ")));
    }
    if cfg.force_dark {
        rules.push(
            "img, video, picture, canvas, svg, [style*=\"background-image\"] { filter: invert(1) hue-rotate(180deg) !important; }"
                .to_string(),
        );
    }
    if cfg.font_scale > 0.0 {
        let pct = if cfg.font_scale <= 4.0 {
            (cfg.font_scale * 100.0).round() as i32
        } else {
            cfg.font_scale.round() as i32
        };
        if pct != 100 && (50..=300).contains(&pct) {
            rules.push(format!("html {{ font-size: {pct}% !important; }}"));
        }
    }
    if hide_images {
        rules.push("img, picture, svg, video { opacity: 0.04 !important; }".into());
    }
    if !cfg.custom_css.trim().is_empty() {
        rules.push(cfg.custom_css.trim().to_string());
    }
    rules.join("\n")
}

pub fn parse_site_boost_payload(
    origin: &str,
    config_val: &Value,
) -> Result<SiteBoostConfig, String> {
    if !config_val.is_object() {
        return Err("Invalid SiteBoostConfig payload: expected JSON object".to_string());
    }
    let mut cfg = serde_json::from_value::<SiteBoostConfig>(config_val.clone())
        .map_err(|e| format!("Invalid SiteBoostConfig payload: {e}"))?;
    if cfg.host.is_empty() {
        cfg.host = origin.to_string();
    }
    cfg.normalize_legacy_css(config_val.get("customCss").is_some());
    Ok(cfg)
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

fn open_native_folder_picker(initial_dir: Option<&str>) -> Option<String> {
    webview2_hooks::pick_folder_dialog(initial_dir)
}

impl BrowserEngine {
    pub fn on_download_updated(&mut self, item: DownloadItem, tab_id: &str, is_private: bool) {
        let is_terminal = item.state == "completed"
            || item.state == "interrupted"
            || item.state == "cancelled";
        let origin_is_private = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.is_private)
            .unwrap_or(is_private);

        if item.state == "completed" && !item.save_path.is_empty() {
            limiter::write_motw(Path::new(&item.save_path), &item.url);
        }

        if let Some(existing) = self.downloads.iter_mut().find(|d| d.id == item.id) {
            *existing = item.clone();
        } else {
            self.downloads.insert(0, item.clone());
        }
        if !origin_is_private && (is_terminal || item.received_bytes == 0) {
            self.storage.upsert_download(item);
        }
        if is_terminal {
            self.downloads_dirty = false;
            self.last_downloads_emit = Instant::now();
            self.emit("event:downloads-updated", json!(self.downloads));
        } else {
            self.emit_downloads_throttled();
        }
    }

    pub fn on_save_image_finished(
        &mut self,
        ipc_id: String,
        tab_id: String,
        img_url: String,
        result: Result<(PathBuf, u64), String>,
    ) {
        let is_private = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.is_private)
            .unwrap_or(false);

        match result {
            Ok((saved_path, size)) => {
                let path_str = saved_path.to_string_lossy().to_string();
                let filename = saved_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("image.png")
                    .to_string();
                let sha = webview2_hooks::compute_file_sha256(&saved_path);
                let now = now_millis();
                if !is_private {
                    let item = DownloadItem {
                        id: Uuid::new_v4().to_string(),
                        filename,
                        url: img_url,
                        save_path: path_str.clone(),
                        mime_type: "image/*".into(),
                        total_bytes: size,
                        received_bytes: size,
                        speed_bytes_per_sec: 0,
                        state: "completed".into(),
                        started_at: now,
                        completed_at: Some(now),
                        sha256: sha,
                        is_dangerous: false,
                        danger_reason: None,
                    };
                    self.on_download_updated(item, &tab_id, is_private);
                }
                if !ipc_id.is_empty() {
                    let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: json!({ "ok": true, "path": path_str }),
                    });
                }
            }
            Err(err) => {
                if !ipc_id.is_empty() {
                    let _ = self.proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: json!({ "ok": false, "error": err }),
                    });
                }
            }
        }
    }

    pub(super) fn handle_ipc_data_deferred(&self, msg: &IpcMessage) -> Option<IpcReply> {
        if msg.channel == "importer:detect" {
            let proxy = self.proxy.clone();
            let ipc_id = msg.id.clone();
            std::thread::spawn(move || {
                let detected = importer::detect_browsers();
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: json!(detected),
                });
            });
            return Some(IpcReply::Deferred);
        }
        None
    }

    pub(super) fn handle_ipc_data(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            // Omnibox
            "omnibox:suggest" => {
                let q = arg_str(args, 0);
                let settings = self.storage.settings();
                let bookmarks = self.storage.list_bookmarks();
                let history = self.storage.all_history();
                let active_ws = self
                    .workspaces
                    .iter()
                    .find(|w| w.id == self.active_workspace_id);
                let active_is_private = self
                    .active_tab_id
                    .as_deref()
                    .and_then(|id| self.tabs.iter().find(|t| t.id == id))
                    .map(|t| t.is_private)
                    .unwrap_or_else(|| active_ws.map(|w| w.is_private).unwrap_or(false));
                let isolated_workspace_ids: HashSet<String> = self
                    .workspaces
                    .iter()
                    .filter(|w| w.strict_isolation || w.is_private)
                    .map(|w| w.id.clone())
                    .collect();
                let ws_ctx = OmniboxWorkspaceContext {
                    active_workspace_id: Some(self.active_workspace_id.as_str()),
                    strict_isolation: active_ws
                        .map(|w| w.strict_isolation || w.is_private)
                        .unwrap_or(false),
                    isolated_workspace_ids,
                };
                let out = build_omnibox_suggestions_with_workspace(
                    &q,
                    &settings.default_search_engine_id,
                    &settings.custom_search_engines,
                    &self.tabs,
                    &bookmarks,
                    history,
                    !active_is_private,
                    &ws_ctx,
                );
                Ok(json!(out))
            }

            // Bookmarks
            "bookmarks:list" => Ok(json!(self.storage.list_bookmarks())),
            "bookmarks:add" => {
                let obj = args.first().cloned().unwrap_or(json!({}));
                let title = obj
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let url = obj
                    .get("url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let folder = obj
                    .get("folder")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Bookmarks Bar")
                    .to_string();
                let favicon = obj
                    .get("favicon")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                Ok(json!(self.storage.add_bookmark(title, url, folder, favicon)))
            }
            "bookmarks:remove" => Ok(json!(self.storage.remove_bookmark(&arg_str(args, 0)))),
            "bookmarks:update" => {
                let id = arg_str(args, 0);
                let patch = args.get(1).cloned().unwrap_or(json!({}));
                Ok(json!(self.storage.update_bookmark(
                    &id,
                    patch.get("title").and_then(|v| v.as_str()).map(String::from),
                    patch.get("url").and_then(|v| v.as_str()).map(String::from),
                    patch
                        .get("folder")
                        .and_then(|v| v.as_str())
                        .map(String::from),
                )))
            }
            "bookmarks:is-bookmarked" => Ok(json!(self.storage.is_bookmarked(&arg_str(args, 0)))),
            "bookmarks:export-html" => Ok(json!(self.storage.export_bookmarks_html())),
            "bookmarks:import-html" => Ok(json!(self.storage.import_bookmarks_html(&arg_str(args, 0)))),

            // History
            "history:query" => {
                let q = arg_str(args, 0);
                let limit = args.get(1).and_then(|v| v.as_u64()).unwrap_or(100) as usize;
                let requested_ws = args
                    .get(2)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "all");
                let active_ws = self
                    .workspaces
                    .iter()
                    .find(|w| w.id == self.active_workspace_id);
                if active_ws.map(|w| w.is_private).unwrap_or(false) {
                    return Some(Ok(json!(Vec::<HistoryEntry>::new())));
                }
                let isolated_workspace_ids: HashSet<String> = self
                    .workspaces
                    .iter()
                    .filter(|w| w.strict_isolation || w.is_private)
                    .map(|w| w.id.clone())
                    .collect();
                let effective_ws = if active_ws.map(|w| w.strict_isolation).unwrap_or(false) {
                    Some(self.active_workspace_id.as_str())
                } else if let Some(req) = requested_ws {
                    if isolated_workspace_ids.contains(req) && req != self.active_workspace_id {
                        None
                    } else {
                        Some(req)
                    }
                } else {
                    None
                };
                Ok(json!(self.storage.query_history_for_workspace(
                    &q,
                    limit,
                    effective_ws,
                    &isolated_workspace_ids,
                )))
            }
            "history:delete" => Ok(json!(self.storage.delete_history(&arg_str(args, 0)))),
            "history:clear" => {
                let range = args.first().and_then(|v| v.as_str()).unwrap_or("all");
                let workspace_id = args
                    .get(1)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "all");
                self.storage.clear_history_for_workspace(range, workspace_id);
                Ok(Value::Null)
            }

            // Downloads (Safe Win32 ShellExecuteW + SHOpenFolderAndSelectItems)
            "downloads:list" => Ok(json!(self.downloads)),
            "downloads:pause" => {
                let id = arg_str(args, 0);
                let ok = webview2_hooks::pause_download(&id);
                if ok {
                    if let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) {
                        d.state = "paused".into();
                        d.speed_bytes_per_sec = 0;
                    }
                    self.emit("event:downloads-updated", json!(self.downloads));
                }
                Ok(json!(ok))
            }
            "downloads:resume" => {
                let id = arg_str(args, 0);
                let ok = webview2_hooks::resume_download(&id);
                if ok {
                    if let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) {
                        d.state = "progressing".into();
                    }
                    self.emit("event:downloads-updated", json!(self.downloads));
                }
                Ok(json!(ok))
            }
            "downloads:cancel" => {
                let id = arg_str(args, 0);
                let ok = webview2_hooks::cancel_download(&id);
                if ok {
                    if let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) {
                        d.state = "cancelled".into();
                        d.speed_bytes_per_sec = 0;
                    }
                    self.emit("event:downloads-updated", json!(self.downloads));
                }
                Ok(json!(ok))
            }
            "downloads:open" => {
                let id = arg_str(args, 0);
                if let Some(d) = self.downloads.iter().find(|d| d.id == id) {
                    Ok(json!(
                        limiter::open_file_safely(Path::new(&d.save_path)).is_ok()
                    ))
                } else {
                    Ok(json!(false))
                }
            }
            "downloads:show-in-folder" => {
                let id = arg_str(args, 0);
                if let Some(d) = self.downloads.iter().find(|d| d.id == id) {
                    Ok(json!(
                        limiter::reveal_in_explorer(Path::new(&d.save_path)).is_ok()
                    ))
                } else {
                    Ok(json!(false))
                }
            }
            "downloads:clear-completed" => {
                self.downloads
                    .retain(|d| d.state == "progressing" || d.state == "paused");
                self.storage.clear_completed_downloads();
                self.emit("event:downloads-updated", json!(self.downloads));
                Ok(Value::Null)
            }

            // Native Folder Picker Dialog
            "dialog:pick-folder" => {
                let initial_dir = args
                    .first()
                    .and_then(|v| {
                        v.get("initialDir")
                            .and_then(|d| d.as_str())
                            .or_else(|| v.as_str())
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                match open_native_folder_picker(initial_dir) {
                    Some(path) if !path.is_empty() => {
                        Ok(json!({ "canceled": false, "path": path }))
                    }
                    _ => Ok(json!({ "canceled": true })),
                }
            }

            // App Auto-Updater (GitHub Releases)
            "updater:get-state" => Ok(json!(self.update_state)),
            "updater:check" => {
                if !self.update_op_in_flight.swap(true, Ordering::AcqRel) {
                    self.update_state.status = "checking".into();
                    self.update_state.error = None;
                    self.emit("event:app-update-state", json!(self.update_state));

                    let proxy = self.proxy.clone();
                    let in_flight = self.update_op_in_flight.clone();
                    std::thread::spawn(move || {
                        let next = updater::check_for_updates(APP_VERSION);
                        in_flight.store(false, Ordering::Release);
                        let _ = proxy.send_event(UserEvent::AppUpdateStateChanged(next));
                    });
                }
                Ok(json!(self.update_state))
            }
            "updater:download" => {
                if self.update_state.download_url.is_none()
                    || (self.update_state.status != "available"
                        && self.update_state.status != "error")
                {
                    return Some(Err("No downloadable update is currently available".into()));
                }
                if !self.update_op_in_flight.swap(true, Ordering::AcqRel) {
                    self.update_state.status = "downloading".into();
                    self.update_state.downloaded_bytes = 0;
                    self.update_state.percent = 0;
                    self.update_state.sha256_verified = false;
                    self.update_state.error = None;
                    self.emit("event:app-update-state", json!(self.update_state));

                    let snapshot = self.update_state.clone();
                    let proxy = self.proxy.clone();
                    let in_flight = self.update_op_in_flight.clone();
                    std::thread::spawn(move || {
                        let progress_base = snapshot.clone();
                        let result = updater::download_and_verify_update(
                            &snapshot,
                            |downloaded, total, pct| {
                                let mut progress_state = progress_base.clone();
                                progress_state.status = "downloading".into();
                                progress_state.downloaded_bytes = downloaded;
                                progress_state.total_bytes = total;
                                progress_state.percent = pct;
                                progress_state.error = None;
                                let _ = proxy.send_event(UserEvent::AppUpdateStateChanged(
                                    progress_state,
                                ));
                            },
                        );
                        in_flight.store(false, Ordering::Release);
                        let final_state = match result {
                            Ok(ready) => ready,
                            Err(err) => {
                                let mut failed = snapshot;
                                failed.status = "error".into();
                                failed.error = Some(err);
                                failed
                            }
                        };
                        let _ = proxy.send_event(UserEvent::AppUpdateStateChanged(final_state));
                    });
                }
                Ok(json!(self.update_state))
            }
            "updater:install-and-restart" => {
                if self.update_state.status != "ready" {
                    return Some(Err("Update package is not ready to install".into()));
                }
                let Some(staged_path) = self.update_state.staged_path.clone() else {
                    return Some(Err("Staged update path is missing".into()));
                };
                self.shutdown_cleanly();
                match updater::spawn_windows_self_updater(Path::new(&staged_path)) {
                    Ok(()) => {
                        let _ = self.proxy.send_event(UserEvent::QuitApp);
                        Ok(json!({ "ok": true }))
                    }
                    Err(e) => {
                        self.update_state.error = Some(e.clone());
                        self.emit("event:app-update-state", json!(self.update_state));
                        Err(e)
                    }
                }
            }

            // Settings, Eco Performance & Opera GX+ Resource Limiters
            "settings:get" => Ok(json!(self.storage.settings())),
            "settings:update" => self.update_settings_from_patch(args.first()),
            "perf:get-metrics" => {
                self.request_background_metrics(window);
                Ok(json!(self.latest_metrics))
            }
            "perf:set-eco-mode" => {
                let mode: EcoMode = args
                    .first()
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or(EcoMode::Eco);
                let policy = self.hibernation.set_eco_mode(mode);
                self.block_heavy_media
                    .store(policy.block_heavy_media, Ordering::Relaxed);
                let mut s = self.storage.settings();
                s.eco = policy.clone();
                let saved = self.storage.update_settings(s);
                self.emit("event:settings-updated", json!(saved));
                self.apply_memory_target_all();
                self.apply_eco_throttle_all();
                self.layout_webviews(window);
                self.sweep_delayed_suspends();
                Ok(json!(policy))
            }
            "perf:update-eco-policy" => {
                let mut cur = serde_json::to_value(self.hibernation.policy()).unwrap_or(json!({}));
                if let Err(e) = merge_json_object_patch(&mut cur, args.first(), "EcoPolicy") {
                    return Some(Err(e));
                }
                let next = match serde_json::from_value::<EcoPolicy>(cur) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(format!("Invalid EcoPolicy payload: {e}"))),
                };
                let policy = self.hibernation.update_policy(next);
                self.block_heavy_media
                    .store(policy.block_heavy_media, Ordering::Relaxed);
                let mut s = self.storage.settings();
                s.eco = policy.clone();
                let saved = self.storage.update_settings(s);
                self.emit("event:settings-updated", json!(saved));
                self.apply_memory_target_all();
                self.apply_eco_throttle_all();
                Ok(json!(policy))
            }
            "perf:update-limiter" => {
                let current_lim = self.storage.settings().resource_limiter;
                let next = match parse_limiter_update(&current_lim, args.first()) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };
                self.cpu_limiter
                    .set_limit(next.cpu_limit_enabled, next.cpu_limit_percent);
                self.apply_network_limiter_all(&next);
                if next.ram_limit_enabled && self.latest_metrics.total_memory_mb > next.ram_limit_mb
                {
                    self.enforce_ram_limit(
                        self.latest_metrics.total_memory_mb,
                        next.ram_limit_mb,
                        next.ram_hard_limit,
                        window,
                    );
                }
                let mut s = self.storage.settings();
                s.resource_limiter = next.clone();
                let saved = self.storage.update_settings(s);
                self.emit("event:settings-updated", json!(saved));
                Ok(json!(next))
            }
            "perf:trim-memory" => {
                let visible = self.visible_tab_ids();
                for (tid, wv) in &self.tab_webviews {
                    if !visible.contains(tid) {
                        let _ = webview2_hooks::set_memory_usage_target_low(wv, true);
                        let entry = self
                            .tab_visual_state
                            .entry(tid.clone())
                            .or_insert(WebViewVisualState {
                                visible: false,
                                low_memory: true,
                            });
                        entry.low_memory = true;
                    }
                }
                let trimmed_count = limiter::trim_process_memory(&self.tracked_pids);
                self.request_background_metrics(window);
                Ok(json!({
                    "ok": true,
                    "trimmedProcesses": trimmed_count,
                    "freedMB": (trimmed_count as u64) * 14,
                }))
            }
            "perf:kill-tab" => Ok(json!(self.kill_tab_process(&arg_str(args, 0), window))),

            // Reading List
            "reading-list:list" => Ok(json!(self.storage.list_reading_list())),
            "reading-list:add" => {
                let obj = args.first().cloned().unwrap_or(json!({}));
                let url = obj
                    .get("url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let title = obj
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let favicon = obj
                    .get("favicon")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                Ok(json!(
                    self.storage.add_reading_list_item(url, title, favicon)
                ))
            }
            "reading-list:toggle-read" => {
                Ok(json!(self.storage.toggle_reading_list_item(&arg_str(args, 0))))
            }
            "reading-list:delete" => {
                Ok(json!(self.storage.delete_reading_list_item(&arg_str(args, 0))))
            }

            // Quick Notes
            "notes:get" => Ok(json!(self.storage.get_notes())),
            "notes:save" => {
                self.storage.save_notes(arg_str(args, 0));
                Ok(json!(true))
            }

            // Site Boosts (Full SiteBoostConfig persistence + live CSS compilation)
            "tab:apply-boost" => {
                let (id, css) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    (
                        obj.get("tabId")
                            .and_then(|v| v.as_str())
                            .map(String::from)
                            .or_else(|| self.active_tab_id.clone())
                            .unwrap_or_default(),
                        obj.get("css")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    )
                } else {
                    (arg_str(args, 0), arg_str(args, 1))
                };
                if let Some(wv) = self.tab_webviews.get(&id) {
                    webview2_hooks::apply_site_boost_css(wv, &css);
                }
                if let Some(tab) = self.tabs.iter().find(|t| t.id == id) {
                    if let Ok(parsed) = url::Url::parse(&tab.url) {
                        let origin = parsed.origin().ascii_serialization();
                        if let Ok(mut map) = self.boost_css_map.lock() {
                            if css.trim().is_empty() {
                                map.remove(&origin);
                            } else {
                                map.insert(origin, css);
                            }
                        }
                    }
                }
                Ok(json!(true))
            }
            "boosts:list" => Ok(json!(self.storage.list_boost_configs())),
            "boosts:save" => {
                let (origin, config_val) =
                    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                        (
                            obj.get("origin")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            obj.get("config").cloned().unwrap_or(json!({})),
                        )
                    } else {
                        (arg_str(args, 0), args.get(1).cloned().unwrap_or(json!({})))
                    };
                if !origin.is_empty() {
                    let cfg = match parse_site_boost_payload(&origin, &config_val) {
                        Ok(v) => v,
                        Err(e) => return Some(Err(e)),
                    };
                    let effective_css = cfg
                        .css
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && cfg.enabled)
                        .map(String::from)
                        .unwrap_or_else(|| compile_boost_css(&cfg, Some(&config_val)));

                    if let Ok(mut map) = self.boost_css_map.lock() {
                        if effective_css.trim().is_empty() {
                            map.remove(&origin);
                        } else {
                            map.insert(origin.clone(), effective_css.clone());
                        }
                    }
                    for tab in &self.tabs {
                        if let Ok(parsed) = url::Url::parse(&tab.url) {
                            if parsed.origin().ascii_serialization() == origin {
                                if let Some(wv) = self.tab_webviews.get(&tab.id) {
                                    webview2_hooks::apply_site_boost_css(wv, &effective_css);
                                }
                            }
                        }
                    }
                    let all = self.storage.save_boost_config(origin, cfg);
                    Ok(json!(all))
                } else {
                    Ok(json!(self.storage.list_boost_configs()))
                }
            }
            "boosts:delete" => {
                let origin = arg_str(args, 0);
                if let Ok(mut map) = self.boost_css_map.lock() {
                    map.remove(&origin);
                }
                for tab in &self.tabs {
                    if let Ok(parsed) = url::Url::parse(&tab.url) {
                        if parsed.origin().ascii_serialization() == origin {
                            if let Some(wv) = self.tab_webviews.get(&tab.id) {
                                webview2_hooks::apply_site_boost_css(wv, "");
                            }
                        }
                    }
                }
                Ok(json!(self.storage.delete_boost(&origin)))
            }

            // Copy Clean Tracking-Free URL
            "tab:copy-clean-url" => {
                let id = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    obj.get("tabId")
                        .and_then(|v| v.as_str())
                        .map(String::from)
                        .or_else(|| self.active_tab_id.clone())
                } else {
                    args.first()
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .or_else(|| self.active_tab_id.clone())
                };
                let raw_url = id
                    .as_deref()
                    .and_then(|tid| self.tabs.iter().find(|t| t.id == tid))
                    .map(|t| t.url.clone())
                    .unwrap_or_default();
                let clean = self
                    .shield
                    .lock()
                    .map(|mut s| {
                        let (url, stripped) = s.sanitize_url_with_count(&raw_url);
                        if stripped > 0 {
                            self.shield_stats_dirty = true;
                        }
                        url
                    })
                    .unwrap_or(raw_url);
                let ok = if !clean.is_empty() {
                    webview2_hooks::write_text_to_clipboard(&clean)
                } else {
                    false
                };
                Ok(json!({ "ok": ok, "url": clean }))
            }

            // Named Session Snapshots & Crash Recovery
            "sessions:list" => Ok(json!(self.storage.list_session_snapshots())),
            "sessions:save" => {
                let name = arg_str(args, 0);
                let saved_tabs: Vec<SavedTab> = self
                    .tabs
                    .iter()
                    .filter(|t| !t.is_private && !t.url.starts_with(INTERNAL_PROTOCOL))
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
                    })
                    .collect();
                Ok(json!(self.storage.save_session_snapshot(name, saved_tabs)))
            }
            "sessions:restore" => {
                let id = arg_str(args, 0);
                if let Some(snap) = self.storage.get_session_snapshot(&id) {
                    let ws_id = self.active_workspace_id.clone();
                    let mut first_new_id: Option<String> = None;
                    for (idx, st) in snap.tabs.into_iter().enumerate() {
                        let new_id = Uuid::new_v4().to_string();
                        if idx == 0 {
                            first_new_id = Some(new_id.clone());
                        }
                        let is_first = idx == 0;
                        let hibernated = !is_first && !st.url.starts_with(INTERNAL_PROTOCOL);
                        self.tabs.push(Tab {
                            id: new_id.clone(),
                            url: st.url.clone(),
                            title: st.title,
                            favicon: st.favicon,
                            is_loading: false,
                            can_go_back: false,
                            can_go_forward: false,
                            is_pinned: st.is_pinned,
                            is_muted: st.is_muted,
                            is_audible: false,
                            is_hibernated: hibernated,
                            group_id: None,
                            workspace_id: ws_id.clone(),
                            memory_kb: 0,
                            cpu_percent: 0.0,
                            last_active_at: now_millis(),
                            is_private: false,
                            zoom_factor: st.zoom_factor,
                            scroll_y: st.scroll_y,
                            blocked_count: Some(0),
                            parent_tab_id: None,
                            island_id: None,
                            is_suspended: false,
                            media_paused: false,
                        });
                    }
                    if let Some(first_id) = first_new_id {
                        self.activate_tab(&first_id, window);
                    } else {
                        self.emit_tabs_now();
                    }
                    Ok(json!(true))
                } else {
                    Ok(json!(false))
                }
            }
            "sessions:delete" => Ok(json!(self.storage.delete_session_snapshot(&arg_str(args, 0)))),
            "session:restore-crash" => {
                self.unclean_shutdown = false;
                let mut restored = 0usize;
                let existing_urls: HashSet<String> =
                    self.tabs.iter().map(|t| t.url.clone()).collect();
                let to_restore = std::mem::take(&mut self.crash_session_tabs);
                for st in to_restore {
                    if st.url.starts_with(INTERNAL_PROTOCOL) || existing_urls.contains(&st.url) {
                        continue;
                    }
                    self.tabs.push(Tab {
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
                        is_hibernated: true,
                        group_id: st.group_id,
                        workspace_id: st.workspace_id,
                        memory_kb: 0,
                        cpu_percent: 0.0,
                        last_active_at: now_millis(),
                        is_private: false,
                        zoom_factor: st.zoom_factor,
                        scroll_y: st.scroll_y,
                        blocked_count: Some(0),
                        parent_tab_id: None,
                        island_id: None,
                        is_suspended: false,
                        media_paused: false,
                    });
                    restored += 1;
                }
                if restored > 0 {
                    self.emit_tabs_now();
                    self.persist_session();
                }
                Ok(json!({ "ok": true, "restoredCount": restored }))
            }

            // Browser Data Importer
            "importer:run" => {
                let browser_id = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
                    obj.get("browserId")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string()
                } else {
                    arg_str(args, 0)
                };
                match importer::import_bookmarks_from_browser(&browser_id) {
                    Ok(items) => {
                        let (bookmarks_imported, skipped_duplicates) =
                            self.storage.import_bookmarks_batch(items);
                        Ok(json!(ImportResult {
                            browser_id,
                            bookmarks_imported,
                            skipped_duplicates,
                        }))
                    }
                    Err(e) => Err(e),
                }
            }
            _ => return None,
        };
        Some(res)
    }

    fn update_settings_from_patch(&mut self, patch: Option<&Value>) -> Result<Value, String> {
        let prev = self.storage.settings();
        let mut current = serde_json::to_value(&prev).unwrap_or(json!({}));
        merge_json_object_patch(&mut current, patch, "BrowserSettings")?;
        let mut next = serde_json::from_value::<BrowserSettings>(current)
            .map_err(|e| format!("Invalid BrowserSettings payload: {e}"))?;
        next.resource_limiter = next.resource_limiter.clamped();
        self.hibernation.update_policy(next.eco.clone());
        self.block_heavy_media
            .store(next.eco.block_heavy_media, Ordering::Relaxed);
        if let Ok(mut sh) = self.shield.lock() {
            sh.update_config(next.shield.clone());
        }
        self.refresh_all_tab_shields();
        self.cpu_limiter.set_limit(
            next.resource_limiter.cpu_limit_enabled,
            next.resource_limiter.cpu_limit_percent,
        );
        self.apply_network_limiter_all(&next.resource_limiter);
        self.apply_memory_target_all();
        self.apply_eco_throttle_all();
        if next.user_agent_preset != prev.user_agent_preset {
            for wv in self.tab_webviews.values() {
                webview2_hooks::apply_user_agent_preset(wv, &next.user_agent_preset);
            }
        }
        let saved = self.storage.update_settings(next);
        self.sync_download_settings();
        self.emit("event:settings-updated", json!(saved));
        Ok(json!(saved))
    }
}
