//! Bookmarks, history, omnibox, and downloads IPC handlers plus URL/path validators.

use super::super::ipc_router::{arg_str, opt_str, require_obj, require_str, require_u64};
use super::super::BrowserEngine;
use crate::events::UserEvent;
use crate::limiter;
use crate::webview2_hooks;
use aether_core::models::{now_millis, DownloadItem, HistoryEntry};
use aether_core::omnibox::{build_omnibox_suggestions_with_workspace, OmniboxWorkspaceContext};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Instant;
use uuid::Uuid;

thread_local! {
    static DELETED_DOWNLOAD_IDS: RefCell<(HashSet<String>, std::collections::VecDeque<String>)> =
        RefCell::new((HashSet::new(), std::collections::VecDeque::new()));
}

const MAX_DELETED_DOWNLOAD_IDS: usize = 2048;

pub(in crate::browser) fn mark_downloads_deleted(ids: impl IntoIterator<Item = String>) {
    DELETED_DOWNLOAD_IDS.with(|cell| {
        let mut guard = cell.borrow_mut();
        let (ref mut set, ref mut order) = *guard;
        for id in ids {
            if set.insert(id.clone()) {
                order.push_back(id);
                while order.len() > MAX_DELETED_DOWNLOAD_IDS {
                    if let Some(evicted) = order.pop_front() {
                        set.remove(&evicted);
                    }
                }
            }
        }
    });
}

pub(super) fn is_download_deleted(id: &str) -> bool {
    DELETED_DOWNLOAD_IDS.with(|cell| cell.borrow().0.contains(id))
}

/// Validates bookmark URLs strictly (`http://`, `https://`, `aether://` only; rejects `javascript:`, `data:`, `file:`, etc.).
pub(super) fn validate_bookmark_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Bookmark URL cannot be empty".to_string());
    }
    let parsed = url::Url::parse(trimmed).map_err(|e| format!("Invalid bookmark URL: {e}"))?;
    match parsed.scheme() {
        "http" | "https" => {
            if parsed.host_str().map(|h| h.is_empty()).unwrap_or(true) {
                return Err("Bookmark URL must include a host".to_string());
            }
            Ok(trimmed.to_string())
        }
        "aether" => {
            let has_target = parsed.host_str().map(|h| !h.is_empty()).unwrap_or(false)
                || !parsed.path().trim_matches('/').is_empty();
            if !has_target {
                return Err("Invalid internal bookmark URL".to_string());
            }
            Ok(trimmed.to_string())
        }
        other => Err(format!("Unsupported bookmark URL scheme: {other}")),
    }
}

/// Validates reading-list and navigation URLs strictly (`http://` and `https://` only).
pub(crate) fn validate_http_https_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("URL cannot be empty".to_string());
    }
    let parsed = url::Url::parse(trimmed).map_err(|e| format!("Invalid URL: {e}"))?;
    match parsed.scheme() {
        "http" | "https" if parsed.host_str().map(|h| !h.is_empty()).unwrap_or(false) => {
            Ok(trimmed.to_string())
        }
        other => Err(format!("Unsupported URL scheme: {other}")),
    }
}

/// Returns `true` when `canon_file` is strictly inside at least one canonicalized directory in `roots`.
pub(super) fn is_canonical_file_within_roots(canon_file: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| {
        let Ok(canon_root) = root.canonicalize() else {
            return false;
        };
        canon_file != canon_root && canon_file.starts_with(&canon_root)
    })
}

impl BrowserEngine {
    pub fn on_download_updated(&mut self, item: DownloadItem, tab_id: &str, is_private: bool) {
        if is_download_deleted(&item.id) {
            return;
        }
        let is_terminal =
            item.state == "completed" || item.state == "interrupted" || item.state == "cancelled";
        let origin_is_private = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.is_private)
            .unwrap_or(is_private);

        if origin_is_private {
            self.session.private_download_ids.insert(item.id.clone());
        }
        {
            let mut dls = self
                .runtime
                .shared_downloads
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = dls.iter_mut().find(|d| d.id == item.id) {
                *existing = item.clone();
            } else {
                dls.insert(0, item.clone());
            }
        }
        if !origin_is_private && (is_terminal || item.received_bytes == 0) {
            self.storage_lock().upsert_download(item);
        }
        if is_terminal {
            self.session.coalesce.downloads_dirty = false;
            self.session.coalesce.last_downloads_emit = Instant::now();
            self.emit_and_broadcast_downloads_updated();
        } else {
            self.emit_downloads_throttled();
        }
    }

    pub(in crate::browser) fn purge_private_downloads_if_empty(&mut self) {
        if self.tabs.iter().any(|t| t.is_private) || self.session.private_download_ids.is_empty() {
            return;
        }
        let ids = std::mem::take(&mut self.session.private_download_ids);
        mark_downloads_deleted(ids.iter().cloned());
        let changed = {
            let mut dls = self
                .runtime
                .shared_downloads
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let before = dls.len();
            dls.retain(|d| !ids.contains(&d.id));
            dls.len() != before
        };
        if changed {
            self.session.coalesce.downloads_dirty = false;
            self.session.coalesce.last_downloads_emit = Instant::now();
            self.emit_and_broadcast_downloads_updated();
        }
    }

    pub fn on_save_image_finished(
        &mut self,
        ipc_id: String,
        tab_id: String,
        img_url: String,
        result: Result<(PathBuf, u64, Option<String>), String>,
    ) {
        let is_private = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.is_private)
            .unwrap_or(false);

        match result {
            Ok((saved_path, size, sha)) => {
                let path_str = saved_path.to_string_lossy().to_string();
                let filename = saved_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("image.png")
                    .to_string();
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

    pub(super) fn handle_omnibox_suggest(&self, args: &[Value]) -> Result<Value, String> {
        let q = arg_str(args, 0);
        let active_ws = self
            .tab_state
            .workspaces
            .iter()
            .find(|w| w.id == self.tab_state.active_workspace_id);
        let active_is_private = self
            .tab_state
            .active_tab_id
            .as_deref()
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .map(|t| t.is_private)
            .unwrap_or_else(|| active_ws.map(|w| w.is_private).unwrap_or(false));
        let isolated_workspace_ids: HashSet<String> = self
            .tab_state
            .workspaces
            .iter()
            .filter(|w| w.strict_isolation || w.is_private || w.locked_by_biometric)
            .map(|w| w.id.clone())
            .collect();
        let redacted_tabs = self.redacted_tabs_for_ipc();
        let ws_ctx = OmniboxWorkspaceContext {
            active_workspace_id: Some(self.tab_state.active_workspace_id.as_str()),
            strict_isolation: active_ws
                .map(|w| w.strict_isolation || w.is_private || w.locked_by_biometric)
                .unwrap_or(false),
            isolated_workspace_ids,
        };
        let storage = self.storage_lock();
        let settings = storage.settings_ref();
        let out = build_omnibox_suggestions_with_workspace(
            &q,
            &settings.default_search_engine_id,
            &settings.custom_search_engines,
            &redacted_tabs,
            storage.bookmarks_ref(),
            storage.all_history(),
            !active_is_private,
            &ws_ctx,
        );
        Ok(json!(out))
    }

    pub(super) fn handle_ipc_bookmarks(
        &self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "bookmarks:list" => Ok(json!(self.storage_lock().list_bookmarks())),
            "bookmarks:add" => self.handle_bookmark_add(args),
            "bookmarks:remove" => Ok(json!(self
                .storage_lock()
                .remove_bookmark(&arg_str(args, 0)))),
            "bookmarks:update" => self.handle_bookmark_update(args),
            "bookmarks:reorder" => self.handle_bookmark_reorder(args),
            "bookmarks:rename-folder" => self.handle_bookmark_rename_folder(args),
            "bookmarks:delete-folder" => self.handle_bookmark_delete_folder(args),
            "bookmarks:is-bookmarked" => {
                Ok(json!(self.storage_lock().is_bookmarked(&arg_str(args, 0))))
            }
            "bookmarks:export-html" => Ok(json!(self.storage_lock().export_bookmarks_html())),
            "bookmarks:import-html" => Ok(json!(self
                .storage_lock()
                .import_bookmarks_html(&arg_str(args, 0)))),
            _ => return None,
        };
        Some(res)
    }

    fn handle_bookmark_add(&self, args: &[Value]) -> Result<Value, String> {
        let obj = require_obj(args, 0, "bookmark")?;
        let title = obj
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let raw_url = obj.get("url").and_then(|v| v.as_str()).unwrap_or("");
        let url = validate_bookmark_url(raw_url)?;
        let folder = obj
            .get("folder")
            .and_then(|v| v.as_str())
            .unwrap_or("Bookmarks Bar")
            .to_string();
        let favicon = obj
            .get("favicon")
            .and_then(|v| v.as_str())
            .map(String::from);
        Ok(json!(self
            .storage_lock()
            .add_bookmark(title, url, folder, favicon)))
    }

    fn handle_bookmark_update(&self, args: &[Value]) -> Result<Value, String> {
        let id = require_str(args, 0, "id")?;
        let patch = match args.get(1) {
            None | Some(Value::Null) => None,
            Some(_) => Some(require_obj(args, 1, "patch")?),
        };
        let validated_url = match patch.and_then(|p| p.get("url")) {
            None | Some(Value::Null) => None,
            Some(v) => {
                let raw = v
                    .as_str()
                    .ok_or_else(|| "Invalid bookmark URL: expected string".to_string())?;
                Some(validate_bookmark_url(raw)?)
            }
        };
        Ok(json!(self.storage_lock().update_bookmark(
            id,
            patch
                .and_then(|p| p.get("title"))
                .and_then(|v| v.as_str())
                .map(String::from),
            validated_url,
            patch
                .and_then(|p| p.get("folder"))
                .and_then(|v| v.as_str())
                .map(String::from),
        )))
    }

    fn handle_bookmark_reorder(&self, args: &[Value]) -> Result<Value, String> {
        let ordered_ids: Vec<String> = args
            .first()
            .and_then(|v| v.as_array().or_else(|| v.get("orderedIds")?.as_array()))
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let mut storage = self.storage_lock();
        storage.reorder_bookmarks(&ordered_ids);
        Ok(json!(storage.list_bookmarks()))
    }

    fn handle_bookmark_rename_folder(&self, args: &[Value]) -> Result<Value, String> {
        let (old_name, new_name) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
            (
                obj.get("oldName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string(),
                obj.get("newName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string(),
            )
        } else {
            (
                arg_str(args, 0).trim().to_string(),
                arg_str(args, 1).trim().to_string(),
            )
        };
        if old_name.is_empty() || new_name.is_empty() {
            return Err("Bookmark folder names cannot be empty".into());
        }
        let mut storage = self.storage_lock();
        storage.rename_bookmark_folder(&old_name, &new_name);
        Ok(json!(storage.list_bookmarks()))
    }

    fn handle_bookmark_delete_folder(&self, args: &[Value]) -> Result<Value, String> {
        let name = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
            obj.get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string()
        } else {
            arg_str(args, 0).trim().to_string()
        };
        if name.is_empty() {
            return Err("Bookmark folder name cannot be empty".into());
        }
        let mut storage = self.storage_lock();
        storage.delete_bookmark_folder(&name);
        Ok(json!(storage.list_bookmarks()))
    }

    pub(super) fn handle_ipc_history(
        &self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "history:query" => {
                let q = arg_str(args, 0);
                let limit = match args.get(1) {
                    None | Some(Value::Null) => 100,
                    Some(_) => match require_u64(args, 1, "limit") {
                        Ok(n) => n as usize,
                        Err(err) => return Some(Err(err)),
                    },
                };
                let requested_ws = opt_str(args, 2)
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "all");
                let active_ws = self
                    .tab_state
                    .workspaces
                    .iter()
                    .find(|w| w.id == self.tab_state.active_workspace_id);
                if active_ws
                    .map(|w| w.is_private || w.locked_by_biometric)
                    .unwrap_or(false)
                {
                    return Some(Ok(json!(Vec::<HistoryEntry>::new())));
                }
                let isolated_workspace_ids: HashSet<String> = self
                    .tab_state
                    .workspaces
                    .iter()
                    .filter(|w| w.strict_isolation || w.is_private || w.locked_by_biometric)
                    .map(|w| w.id.clone())
                    .collect();
                let effective_ws = if active_ws.map(|w| w.strict_isolation).unwrap_or(false) {
                    Some(self.tab_state.active_workspace_id.as_str())
                } else {
                    requested_ws.filter(|&req| {
                        !(isolated_workspace_ids.contains(req)
                            && req != self.tab_state.active_workspace_id)
                    })
                };
                Ok(json!(self.storage_lock().query_history_for_workspace(
                    &q,
                    limit,
                    effective_ws,
                    &isolated_workspace_ids,
                )))
            }
            "history:delete" => Ok(json!(self.storage_lock().delete_history(&arg_str(args, 0)))),
            "history:delete-domain" => {
                let domain = arg_str(args, 0);
                let workspace_id = opt_str(args, 1)
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "all");
                Ok(json!(self
                    .storage_lock()
                    .delete_history_by_domain_in_workspace(
                        &domain,
                        workspace_id
                    )))
            }
            "history:delete-batch" => {
                let ids: Vec<String> = match args.first() {
                    Some(v) => match serde_json::from_value::<Vec<String>>(v.clone()) {
                        Ok(list) => list,
                        Err(e) => {
                            return Some(Err(format!(
                                "Invalid history:delete-batch ids array: {e}"
                            )));
                        }
                    },
                    None => return Some(Err("Missing history:delete-batch ids array".to_string())),
                };
                Ok(json!(self.storage_lock().delete_history_batch(&ids)))
            }
            "history:clear" => {
                let range = opt_str(args, 0).unwrap_or("all");
                let workspace_id = opt_str(args, 1)
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "all");
                self.storage_lock()
                    .clear_history_for_workspace(range, workspace_id);
                Ok(Value::Null)
            }
            _ => return None,
        };
        Some(res)
    }

    pub(super) fn handle_ipc_downloads(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "downloads:list" => Ok(json!(self
                .runtime
                .shared_downloads
                .lock()
                .map(|d| d.clone())
                .unwrap_or_default())),
            "downloads:pause" => Ok(json!(
                self.set_download_paused_state(&arg_str(args, 0), true)
            )),
            "downloads:resume" => Ok(json!(
                self.set_download_paused_state(&arg_str(args, 0), false)
            )),
            "downloads:cancel" => Ok(json!(self.cancel_download_entry(&arg_str(args, 0)))),
            "downloads:delete" => Ok(json!(self.delete_download_entry(&arg_str(args, 0)))),
            "downloads:open" => self.handle_download_open(args),
            "downloads:show-in-folder" => {
                let id = arg_str(args, 0);
                let ok = self
                    .runtime
                    .shared_downloads
                    .lock()
                    .ok()
                    .and_then(|dls| dls.iter().find(|d| d.id == id).map(|d| d.save_path.clone()))
                    .map(|p| limiter::reveal_in_explorer(Path::new(&p)).is_ok())
                    .unwrap_or(false);
                Ok(json!(ok))
            }
            "shell:show-file-in-folder" => Ok(json!(self.reveal_allowed_file(&arg_str(args, 0)))),
            "downloads:clear-completed" => {
                {
                    let mut dls = self
                        .runtime
                        .shared_downloads
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    mark_downloads_deleted(
                        dls.iter()
                            .filter(|d| d.state != "progressing" && d.state != "paused")
                            .map(|d| d.id.clone()),
                    );
                    dls.retain(|d| d.state == "progressing" || d.state == "paused");
                    self.session
                        .private_download_ids
                        .retain(|pid| dls.iter().any(|d| &d.id == pid));
                }
                self.storage_lock().clear_completed_downloads();
                self.emit_and_broadcast_downloads_updated();
                Ok(Value::Null)
            }
            _ => return None,
        };
        Some(res)
    }

    fn set_download_paused_state(&mut self, id: &str, pause: bool) -> bool {
        let ok = if pause {
            webview2_hooks::pause_download(id)
        } else {
            webview2_hooks::resume_download(id)
        };
        if !ok {
            return false;
        }
        let to_persist = {
            let mut dls = self
                .runtime
                .shared_downloads
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            dls.iter_mut().find(|d| d.id == id).and_then(|d| {
                d.state = if pause { "paused" } else { "progressing" }.into();
                if pause {
                    d.speed_bytes_per_sec = 0;
                }
                (!self.session.private_download_ids.contains(id)).then(|| d.clone())
            })
        };
        if let Some(item) = to_persist {
            self.storage_lock().upsert_download(item);
        }
        self.emit_and_broadcast_downloads_updated();
        true
    }

    fn cancel_download_entry(&mut self, id: &str) -> bool {
        let ok = webview2_hooks::cancel_download(id);
        let mut cancelled_local = false;
        let to_persist = {
            let mut dls = self
                .runtime
                .shared_downloads
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            dls.iter_mut().find(|d| d.id == id).and_then(|d| {
                if ok || d.state == "progressing" || d.state == "paused" {
                    d.state = "cancelled".into();
                    d.speed_bytes_per_sec = 0;
                    d.completed_at = Some(now_millis());
                    cancelled_local = true;
                    (!self.session.private_download_ids.contains(id)).then(|| d.clone())
                } else {
                    None
                }
            })
        };
        if let Some(item) = to_persist {
            self.storage_lock().upsert_download(item);
        }
        if ok || cancelled_local {
            self.emit_and_broadcast_downloads_updated();
        }
        ok || cancelled_local
    }

    fn delete_download_entry(&mut self, id: &str) -> bool {
        let (is_active, removed_mem) = {
            let mut dls = self
                .runtime
                .shared_downloads
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let is_active = dls
                .iter()
                .any(|d| d.id == id && (d.state == "progressing" || d.state == "paused"));
            let before_len = dls.len();
            dls.retain(|d| d.id != id);
            (is_active, dls.len() < before_len)
        };
        if is_active {
            let _ = webview2_hooks::cancel_download(id);
        }
        mark_downloads_deleted([id.to_string()]);
        self.session.private_download_ids.remove(id);
        let removed_disk = self.storage_lock().delete_download(id);
        let deleted = removed_mem || removed_disk;
        if deleted {
            self.session.coalesce.downloads_dirty = false;
            self.session.coalesce.last_downloads_emit = Instant::now();
            self.emit_and_broadcast_downloads_updated();
        }
        deleted
    }

    fn handle_download_open(&self, args: &[Value]) -> Result<Value, String> {
        let (id, confirm_dangerous) = if let Some(obj) = args.first().and_then(|v| v.as_object()) {
            (
                obj.get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                obj.get("confirmDangerous")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
            )
        } else {
            (
                arg_str(args, 0),
                args.get(1)
                    .and_then(|v| {
                        v.as_bool()
                            .or_else(|| v.get("confirmDangerous").and_then(|b| b.as_bool()))
                    })
                    .unwrap_or(false),
            )
        };
        let found = self.runtime.shared_downloads.lock().ok().and_then(|dls| {
            dls.iter()
                .find(|d| d.id == id)
                .map(|d| (d.is_dangerous, d.save_path.clone()))
        });
        if let Some((is_dangerous, save_path)) = found {
            let path = Path::new(&save_path);
            if !validate_download_open_target(is_dangerous, path, confirm_dangerous)? {
                return Ok(json!(false));
            }
            Ok(json!(limiter::open_file_safely(path).is_ok()))
        } else {
            Ok(json!(false))
        }
    }

    fn reveal_allowed_file(&self, raw_path: &str) -> bool {
        let Ok(canon) = Path::new(raw_path).canonicalize() else {
            return false;
        };
        if !canon.is_file() {
            return false;
        }
        let screenshots_dir = self.storage_lock().data_dir().join("screenshots");
        let cdp_screenshots_dir = dirs::picture_dir()
            .or_else(dirs::download_dir)
            .map(|p| p.join("AetherBrowser"));
        let allowed_roots: Vec<PathBuf> = [
            Some(self.resolve_download_dir()),
            Some(screenshots_dir),
            cdp_screenshots_dir,
            dirs::picture_dir(),
        ]
        .into_iter()
        .flatten()
        .collect();
        is_canonical_file_within_roots(&canon, &allowed_roots)
            && limiter::reveal_in_explorer(&canon).is_ok()
    }
}

#[cfg(target_os = "windows")]
fn has_motw_zone_id(path: &Path) -> bool {
    let mut ads_path = std::ffi::OsString::from(path.as_os_str());
    ads_path.push(":Zone.Identifier");
    std::fs::read_to_string(&ads_path)
        .map(|body| body.contains("ZoneId=3"))
        .unwrap_or(false)
}

/// Validates file existence, extension safety, and (on Windows) MOTW presence before opening a download.
/// Returns `Ok(false)` when the file is missing/not a regular file, `Err` when dangerous/unverified
/// without explicit `confirm_dangerous`, and `Ok(true)` when safe to open.
fn validate_download_open_target(
    is_dangerous_flag: bool,
    save_path: &Path,
    confirm_dangerous: bool,
) -> Result<bool, String> {
    if !save_path.is_file() {
        return Ok(false);
    }
    let filename = save_path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let (ext_dangerous, _) = webview2_hooks::downloads::inspect_download_safety(filename);
    #[cfg(target_os = "windows")]
    let motw_missing = !has_motw_zone_id(save_path);
    #[cfg(not(target_os = "windows"))]
    let motw_missing = false;
    if (is_dangerous_flag || ext_dangerous || motw_missing) && !confirm_dangerous {
        return Err(
            "Opening dangerous or unverified download requires confirmDangerous: true".to_string(),
        );
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::validate_download_open_target;

    #[test]
    fn validate_download_open_target_checks_existence_extension_and_motw() {
        let dir = std::env::temp_dir().join(format!("aether-dl-open-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let missing = dir.join("missing.pdf");
        assert_eq!(
            validate_download_open_target(false, &missing, false),
            Ok(false)
        );
        assert_eq!(validate_download_open_target(false, &dir, false), Ok(false));

        let disguised_exe = dir.join("invoice.pdf.exe");
        std::fs::write(&disguised_exe, b"stub").unwrap();
        assert!(validate_download_open_target(false, &disguised_exe, false).is_err());
        assert_eq!(
            validate_download_open_target(false, &disguised_exe, true),
            Ok(true)
        );

        let safe_pdf = dir.join("report.pdf");
        std::fs::write(&safe_pdf, b"%PDF-1.4").unwrap();
        #[cfg(target_os = "windows")]
        {
            // Missing Zone.Identifier ADS fails closed until confirmed.
            assert!(validate_download_open_target(false, &safe_pdf, false).is_err());
            crate::limiter::write_motw(&safe_pdf, "https://example.com/report.pdf");
        }
        assert_eq!(
            validate_download_open_target(false, &safe_pdf, false),
            Ok(true)
        );
        assert!(validate_download_open_target(true, &safe_pdf, false).is_err());
        assert_eq!(
            validate_download_open_target(true, &safe_pdf, true),
            Ok(true)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
