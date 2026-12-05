use super::{
    arg_str, merge_json_object_patch, BrowserEngine, IpcMessage, IpcReply, WebViewVisualState,
};
use crate::events::UserEvent;
use crate::installer;
use crate::limiter;
use crate::updater;
use crate::webview2_hooks;
use aether_core::importer::{self, ImportedBrowserData};
use aether_core::models::{
    now_millis, BrowserSettings, DownloadItem, EcoMode, EcoPolicy, HistoryEntry, ImportOptions,
    ImportResult, ResourceLimiterConfig, SavedTab, SessionData, SiteBoostConfig, Tab, VaultEntry,
    APP_VERSION, INTERNAL_PROTOCOL,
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

pub fn parse_importer_run_args(args: &[Value]) -> (String, ImportOptions) {
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        let browser_id = obj
            .get("browserId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let options = serde_json::from_value::<ImportOptions>(Value::Object(obj.clone()))
            .unwrap_or_default();
        (browser_id, options)
    } else {
        let browser_id = arg_str(args, 0);
        let options = args
            .get(1)
            .and_then(|v| serde_json::from_value::<ImportOptions>(v.clone()).ok())
            .unwrap_or_default();
        (browser_id, options)
    }
}

pub fn resolve_session_save_tabs(
    tabs: &[Tab],
    active_workspace_id: &str,
    fallback_arg: Option<&Value>,
) -> Vec<SavedTab> {
    let mut saved_tabs: Vec<SavedTab> = tabs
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

    if saved_tabs.is_empty() {
        if let Some(arr) = fallback_arg.and_then(|v| v.as_array()) {
            for item in arr {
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
                });
            }
        }
    }

    saved_tabs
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

    pub fn on_importer_finished(
        &mut self,
        ipc_id: String,
        browser_id: String,
        mut result: ImportedBrowserData,
    ) {
        let (bookmarks_imported, skipped_duplicates) = if result.bookmarks.is_empty() {
            (0, 0)
        } else {
            self.storage.import_bookmarks_batch(result.bookmarks)
        };

        let history_imported = if result.history.is_empty() {
            0
        } else {
            self.storage.import_history_batch(result.history)
        };

        let mut passwords_imported = 0usize;
        if !result.credentials.is_empty() {
            self.check_vault_auto_lock();
            if self.vault.is_unlocked() {
                let now = now_millis();
                let entries: Vec<VaultEntry> = result
                    .credentials
                    .drain(..)
                    .map(|cred| VaultEntry {
                        id: String::new(),
                        title: cred.title,
                        origin: cred.origin,
                        username: cred.username,
                        password: cred.password,
                        notes: cred.notes,
                        created_at: now,
                        updated_at: now,
                        last_used_at: None,
                        totp_secret: None,
                        password_updated_at: now,
                    })
                    .collect();
                match self.vault.save_batch(entries) {
                    Ok(count) => {
                        passwords_imported = count;
                        if count > 0 {
                            self.emit_autofill_state_for_active_tab(false);
                        }
                    }
                    Err(err) => result.errors.push(err),
                }
            } else {
                for cred in &mut result.credentials {
                    aether_vault::zeroize_string(&mut cred.password);
                }
                result
                    .errors
                    .push("Vault is locked; unlock Password Vault to import passwords".into());
            }
        }

        let _ = self.proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: true,
            payload: json!(ImportResult {
                browser_id,
                bookmarks_imported,
                skipped_duplicates,
                history_imported,
                passwords_imported,
                errors: result.errors,
            }),
        });
    }

    pub(super) fn handle_ipc_data_deferred(&self, msg: &IpcMessage) -> Option<IpcReply> {
        match msg.channel.as_str() {
            "importer:detect" => {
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
                Some(IpcReply::Deferred)
            }
            "importer:run" => {
                let (browser_id, options) = parse_importer_run_args(&msg.args);
                let proxy = self.proxy.clone();
                let ipc_id = msg.id.clone();
                std::thread::spawn(move || {
                    let result = importer::import_from_browser(&browser_id, &options);
                    let _ = proxy.send_event(UserEvent::ImporterFinished {
                        ipc_id,
                        browser_id,
                        result,
                    });
                });
                Some(IpcReply::Deferred)
            }
            _ => None,
        }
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
                let bookmarks = self.storage.bookmarks_ref();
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
                let settings = self.storage.settings_ref();
                let out = build_omnibox_suggestions_with_workspace(
                    &q,
                    &settings.default_search_engine_id,
                    &settings.custom_search_engines,
                    &self.tabs,
                    bookmarks,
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
            "history:delete-domain" => {
                let domain = arg_str(args, 0);
                Ok(json!(self.storage.delete_history_by_domain(&domain)))
            }
            "history:delete-batch" => {
                let ids: Vec<String> = args
                    .first()
                    .and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok())
                    .unwrap_or_default();
                Ok(json!(self.storage.delete_history_batch(&ids)))
            }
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
            "downloads:delete" => {
                let id = arg_str(args, 0);
                let is_active = self
                    .downloads
                    .iter()
                    .any(|d| d.id == id && (d.state == "progressing" || d.state == "paused"));
                if is_active {
                    let _ = webview2_hooks::cancel_download(&id);
                }
                let before_len = self.downloads.len();
                self.downloads.retain(|d| d.id != id);
                let removed_mem = self.downloads.len() < before_len;
                let removed_disk = self.storage.delete_download(&id);
                let deleted = removed_mem || removed_disk;
                if deleted {
                    self.downloads_dirty = false;
                    self.last_downloads_emit = Instant::now();
                    self.emit("event:downloads-updated", json!(self.downloads));
                }
                Ok(json!(deleted))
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
                    let strict_signature = self.storage.settings_ref().strict_update_signature;
                    let proxy = self.proxy.clone();
                    let in_flight = self.update_op_in_flight.clone();
                    std::thread::spawn(move || {
                        let progress_base = snapshot.clone();
                        let result = updater::download_and_verify_update(
                            &snapshot,
                            strict_signature,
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
                match updater::spawn_windows_self_updater(
                    Path::new(&staged_path),
                    self.update_state.latest_version.as_deref(),
                ) {
                    Ok(()) => {
                        self.shutdown_cleanly();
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

            // Windows Installation & Default Browser Integration
            "app:install-status" => Ok(json!(installer::get_install_status())),
            "app:install-windows" => {
                let desktop_shortcut = args
                    .first()
                    .and_then(|v| {
                        v.get("desktopShortcut")
                            .and_then(|d| d.as_bool())
                            .or_else(|| v.as_bool())
                    })
                    .unwrap_or(true);
                match installer::install_app(desktop_shortcut) {
                    Ok(status) => Ok(json!(status)),
                    Err(e) => Err(e),
                }
            }
            "app:open-default-apps" => match installer::open_windows_default_apps_settings() {
                Ok(()) => Ok(json!(true)),
                Err(e) => Err(e),
            },

            // Settings, Eco Performance & Opera GX+ Resource Limiters
            "settings:get" => Ok(json!(self.storage.settings())),
            "settings:update" => self.update_settings_from_patch(args.first()),
            "perf:get-metrics" => {
                self.request_background_metrics(window);
                Ok(json!(self.latest_metrics))
            }
            "perf:set-eco-mode" => {
                let Some(raw_mode) = args.first() else {
                    return Some(Err("Invalid EcoMode payload: missing mode".into()));
                };
                let mode: EcoMode = match serde_json::from_value(raw_mode.clone()) {
                    Ok(m) => m,
                    Err(e) => return Some(Err(format!("Invalid EcoMode payload: {e}"))),
                };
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
                let next = match parse_limiter_update(
                    &self.storage.settings_ref().resource_limiter,
                    args.first(),
                ) {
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
                    let is_audible = self
                        .tabs
                        .iter()
                        .find(|t| &t.id == tid)
                        .map(|t| t.is_audible)
                        .unwrap_or(false);
                    if !visible.contains(tid) && !is_audible {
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
                let (trimmed_count, freed_kb) =
                    limiter::trim_process_memory_with_delta(&self.tracked_pids);
                self.request_background_metrics(window);
                Ok(json!({
                    "ok": true,
                    "trimmedProcesses": trimmed_count,
                    "freedMB": freed_kb / 1024,
                    "freedKB": freed_kb,
                }))
            }
            "perf:kill-tab" => Ok(json!(self.kill_tab_process(&arg_str(args, 0), window))),
            "perf:set-telemetry-active" => {
                let active = args
                    .first()
                    .and_then(|v| {
                        v.as_bool()
                            .or_else(|| v.get("active").and_then(|a| a.as_bool()))
                    })
                    .unwrap_or(false);
                self.renderer_telemetry_active = active;
                self.sync_telemetry_active();
                if active {
                    self.request_background_metrics(window);
                }
                Ok(json!(true))
            }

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
                let mut saved_tabs = resolve_session_save_tabs(
                    &self.tabs,
                    &self.active_workspace_id,
                    args.get(1),
                );
                let forgetful_domains = &self.storage.settings_ref().shield.forgetful_domains;
                saved_tabs.retain(|t| !super::forgetful::is_url_forgetful(&t.url, forgetful_domains));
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
        next.resource_limiter = next.resource_limiter.clone().clamped();
        if prev.eco != next.eco {
            self.hibernation.update_policy(next.eco.clone());
            self.block_heavy_media
                .store(next.eco.block_heavy_media, Ordering::Relaxed);
            self.apply_memory_target_all();
            self.apply_eco_throttle_all();
        }
        if prev.shield != next.shield {
            if let Ok(mut sh) = self.shield.lock() {
                sh.update_config(next.shield.clone());
            }
            self.refresh_all_tab_shields();
        }
        if prev.resource_limiter != next.resource_limiter {
            self.cpu_limiter.set_limit(
                next.resource_limiter.cpu_limit_enabled,
                next.resource_limiter.cpu_limit_percent,
            );
            self.apply_network_limiter_all(&next.resource_limiter);
        }
        if prev.vault_auto_lock_minutes != next.vault_auto_lock_minutes {
            self.vault.set_auto_lock_minutes(next.vault_auto_lock_minutes);
        }
        let prev_ua = prev.user_agent_preset.clone();
        let next_ua = next.user_agent_preset.clone();
        let saved = self.storage.update_settings(next);
        if theme_or_schedule_changed(&prev, &saved) {
            for (tid, wv) in &self.tab_webviews {
                let ws_id = self
                    .tabs
                    .iter()
                    .find(|t| &t.id == tid)
                    .map(|t| t.workspace_id.as_str())
                    .unwrap_or(self.active_workspace_id.as_str());
                let effective = self.effective_theme_for_workspace(ws_id);
                webview2_hooks::set_preferred_color_scheme(wv, &effective);
            }
            let active_effective = self.effective_theme_for_workspace(&self.active_workspace_id);
            self.last_applied_chrome_theme = active_effective.clone();
            let _ = self
                .proxy
                .send_event(UserEvent::ThemeChanged(active_effective));
        }
        if next_ua != prev_ua {
            for wv in self.tab_webviews.values() {
                webview2_hooks::apply_user_agent_preset(wv, &next_ua);
            }
        }
        self.sync_download_settings();
        self.emit("event:settings-updated", json!(saved));
        Ok(json!(saved))
    }

    pub(super) fn resolve_download_dir(&self) -> PathBuf {
        let configured = self.storage.settings_ref().download_directory.trim();
        if !configured.is_empty() {
            return PathBuf::from(configured);
        }
        dirs::download_dir().unwrap_or_else(|| PathBuf::from("."))
    }

    pub(super) fn sync_download_settings(&self) {
        let ask_where_to_save = self.storage.settings_ref().ask_where_to_save;
        let dir = self.resolve_download_dir();
        if let Ok(mut g) = self.download_settings.lock() {
            g.download_dir = dir;
            g.ask_where_to_save = ask_where_to_save;
        }
    }

    /// Marks session state dirty; flushed after `SESSION_SAVE_DEBOUNCE` (~2s) and on shutdown.
    pub fn persist_session(&mut self) {
        if self.is_secondary_window {
            return;
        }
        self.session_dirty = true;
        self.mark_coalesced_dirty();
    }

    pub fn persist_session_now(&mut self) {
        if self.is_secondary_window {
            self.session_dirty = false;
            return;
        }
        self.session_dirty = false;
        self.last_session_persist = Instant::now();
        let forgetful_domains = &self.storage.settings_ref().shield.forgetful_domains;
        let active_is_private_or_forgetful = self
            .active_tab_id
            .as_deref()
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .map(|t| t.is_private || super::forgetful::is_url_forgetful(&t.url, forgetful_domains))
            .unwrap_or(false);

        let closed_tabs: Vec<Tab> = self
            .closed_tabs
            .iter()
            .filter(|c| !super::forgetful::is_url_forgetful(&c.url, forgetful_domains))
            .take(20)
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
            })
            .collect();

        let session = SessionData {
            version: 2,
            saved_at: now_millis(),
            active_workspace_id: self.active_workspace_id.clone(),
            active_tab_id: if active_is_private_or_forgetful {
                None
            } else {
                self.active_tab_id.clone()
            },
            split_view: self.split_view.clone(),
            workspaces: self.workspaces.clone(),
            tab_groups: self.tab_groups.clone(),
            tabs: self
                .tabs
                .iter()
                .filter(|t| {
                    !t.is_private && !super::forgetful::is_url_forgetful(&t.url, forgetful_domains)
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
                })
                .collect(),
            closed_tabs,
            unclean_shutdown: true,
        };
        self.storage.save_session(session);
    }
}

/// Returns `true` when `theme` or any `theme_schedule_*` field changed between `prev` and `next`.
pub(crate) fn theme_or_schedule_changed(prev: &BrowserSettings, next: &BrowserSettings) -> bool {
    prev.theme != next.theme
        || prev.theme_schedule_enabled != next.theme_schedule_enabled
        || prev.theme_schedule_light_start != next.theme_schedule_light_start
        || prev.theme_schedule_dark_start != next.theme_schedule_dark_start
        || prev.theme_schedule_light_theme != next.theme_schedule_light_theme
        || prev.theme_schedule_dark_theme != next.theme_schedule_dark_theme
}
