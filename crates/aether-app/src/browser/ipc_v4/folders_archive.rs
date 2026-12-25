//! Tab Folders CRUD persistence and `tabs:archive-today` handler.

use crate::browser::{arg_str, BrowserEngine, IpcMessage, IpcReply};
use crate::events::UserEvent;
use aether_core::models::{now_millis, Tab, TabFolder};
use aether_core::storage::write_bytes_atomic;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use tao::window::Window;
use uuid::Uuid;

pub(super) const DEFAULT_TODAY_ARCHIVE_AGE_MS: u64 = 24 * 60 * 60 * 1000;
const MS_PER_HOUR: u64 = 60 * 60 * 1000;

fn folders_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join("folders.json")
}

pub(crate) fn load_tab_folders(data_dir: &Path) -> Vec<TabFolder> {
    let path = folders_file_path(data_dir);
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<TabFolder>>(&s).ok())
        .unwrap_or_default()
}

pub(super) fn save_tab_folders(data_dir: &Path, folders: &[TabFolder]) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(folders)
        .map_err(|e| format!("Failed to serialize folders: {e}"))?;
    write_bytes_atomic(&folders_file_path(data_dir), &json)
        .map_err(|e| format!("Failed to save folders: {e}"))
}

/// Parses either `maxAgeMs` or `olderThanHours` (converted to milliseconds) from the
/// `tabs:archive-today` IPC payload, defaulting to 24 hours.
pub(super) fn parse_archive_max_age_ms(obj: Option<&Map<String, Value>>) -> u64 {
    let Some(obj) = obj else {
        return DEFAULT_TODAY_ARCHIVE_AGE_MS;
    };
    if let Some(ms) = obj.get("maxAgeMs").and_then(Value::as_u64) {
        return ms;
    }
    if let Some(hours_val) = obj.get("olderThanHours") {
        if let Some(hours) = hours_val.as_u64() {
            return hours.saturating_mul(MS_PER_HOUR);
        }
        if let Some(hours) = hours_val.as_f64() {
            if hours.is_finite() && hours >= 0.0 {
                let ms = (hours * (MS_PER_HOUR as f64)).round();
                return ms.min(u64::MAX as f64) as u64;
            }
        }
    }
    DEFAULT_TODAY_ARCHIVE_AGE_MS
}

/// Selects tabs eligible for archiving in `tabs:archive-today`:
/// excludes `"essential"` and `"workspace"` pinned tabs, private tabs, active tab,
/// active split panes, and tabs touched more recently than `cutoff_ms`.
pub fn select_archivable_today_tab_ids(
    tabs: &[Tab],
    active_tab_id: Option<&str>,
    split_pane_ids: &[String],
    cutoff_ms: u64,
    workspace_filter: Option<&str>,
) -> Vec<String> {
    tabs.iter()
        .filter(|t| {
            if let Some(ws) = workspace_filter {
                if t.workspace_id != ws {
                    return false;
                }
            }
            if t.is_private || t.is_pinned {
                return false;
            }
            let tier = t.pin_tier.as_str();
            if tier == "essential" || tier == "workspace" {
                return false;
            }
            if active_tab_id == Some(t.id.as_str()) || split_pane_ids.contains(&t.id) {
                return false;
            }
            t.last_touched_at <= cutoff_ms
        })
        .map(|t| t.id.clone())
        .collect()
}

impl BrowserEngine {
    pub(super) fn handle_folders_refresh_live_deferred(&self, msg: &IpcMessage) -> IpcReply {
        let target_folder_id = msg
            .args
            .first()
            .and_then(|v| {
                v.as_str().or_else(|| {
                    v.get("folderId")
                        .or_else(|| v.get("id"))
                        .and_then(Value::as_str)
                })
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let folders = self
            .runtime
            .tab_folders
            .lock()
            .map(|f| f.clone())
            .unwrap_or_default();
        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        let spawned = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
            let (items_by_folder, polled_at_by_folder) =
                crate::browser::live_folders::poll_live_folders(
                    &folders,
                    target_folder_id.as_deref(),
                );
            let _ = proxy.send_event(UserEvent::LiveFoldersUpdated {
                items_by_folder,
                polled_at_by_folder,
                ipc_id: Some(ipc_id),
            });
        });
        match spawned {
            Ok(()) => IpcReply::Deferred,
            Err(err) => {
                eprintln!("[aether-folders] failed to schedule live folder poller: {err}");
                IpcReply::Immediate(
                    msg.id.clone(),
                    false,
                    json!(format!("Failed to schedule live folder poller: {err}")),
                )
            }
        }
    }

    fn emit_and_broadcast_folders_updated(&self) -> Value {
        let payload = self.runtime.folders_with_live_items_json();
        self.emit("event:folders-updated", payload.clone());
        let _ = self.proxy.send_event(UserEvent::BroadcastEvent {
            source_window_id: self.window_id,
            channel: "event:folders-updated".to_string(),
            payload: payload.clone(),
        });
        payload
    }

    pub(in crate::browser) fn prune_folders_for_workspace(&mut self, ws_id: &str) {
        let removed_ids: Vec<String> = {
            let mut folders = self
                .runtime
                .tab_folders
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut removed = Vec::new();
            folders.retain(|f| {
                if f.workspace_id == ws_id {
                    removed.push(f.id.clone());
                    false
                } else {
                    true
                }
            });
            if !removed.is_empty() {
                if let Err(err) = save_tab_folders(&self.runtime.data_dir, &folders) {
                    eprintln!("[aether-folders] warning: failed saving pruned folders: {err}");
                }
            }
            removed
        };
        if !removed_ids.is_empty() {
            if let Ok(mut items) = self.runtime.live_folder_items.lock() {
                for id in &removed_ids {
                    items.remove(id);
                }
            }
            for tab in &mut self.tabs {
                if tab
                    .folder_id
                    .as_deref()
                    .is_some_and(|fid| removed_ids.iter().any(|r| r == fid))
                {
                    tab.folder_id = None;
                }
            }
            self.emit_and_broadcast_folders_updated();
        }
    }

    pub(crate) fn sweep_expired_today_tabs(&mut self, window: &Window) {
        let hours = self.storage_lock().settings_ref().today_auto_archive_hours;
        if hours == 0 {
            return;
        }
        let max_age_ms = u64::from(hours).saturating_mul(MS_PER_HOUR);
        let cutoff = now_millis().saturating_sub(max_age_ms);
        let split_ids = self.split_pane_tab_ids();
        let to_archive = select_archivable_today_tab_ids(
            &self.tabs,
            self.tab_state.active_tab_id.as_deref(),
            &split_ids,
            cutoff,
            None,
        );
        for tid in to_archive {
            self.close_tab(&tid, window);
        }
    }

    pub(super) fn handle_folders_upsert(&mut self, args: &[Value]) -> Result<Value, String> {
        let raw = args
            .first()
            .cloned()
            .ok_or_else(|| "Missing TabFolder payload".to_string())?;
        let mut folder: TabFolder =
            serde_json::from_value(raw).map_err(|e| format!("Invalid TabFolder payload: {e}"))?;
        if folder.id.trim().is_empty() {
            folder.id = format!("folder-{}", Uuid::new_v4().simple());
        }
        if folder.workspace_id.trim().is_empty() {
            folder.workspace_id = self.tab_state.active_workspace_id.clone();
        }
        let is_live = folder.live_config.as_ref().is_some_and(|c| c.enabled);
        let folder_id = folder.id.clone();
        let snapshot = {
            let mut folders = self
                .runtime
                .tab_folders
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut next = folders.clone();
            if let Some(pos) = next.iter().position(|f| f.id == folder.id) {
                next[pos] = folder;
            } else {
                next.push(folder);
            }
            save_tab_folders(&self.runtime.data_dir, &next)?;
            *folders = next.clone();
            next
        };
        let payload = self.emit_and_broadcast_folders_updated();
        if is_live {
            let proxy = self.proxy.clone();
            if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
                let (items_by_folder, polled_at_by_folder) =
                    crate::browser::live_folders::poll_live_folders(&snapshot, Some(&folder_id));
                if !items_by_folder.is_empty() {
                    let _ = proxy.send_event(UserEvent::LiveFoldersUpdated {
                        items_by_folder,
                        polled_at_by_folder,
                        ipc_id: None,
                    });
                }
            }) {
                eprintln!("[aether-folders] failed to schedule live folder sync: {err}");
            }
        }
        Ok(payload)
    }

    pub(super) fn handle_folders_delete(&mut self, args: &[Value]) -> Result<Value, String> {
        let id = args
            .first()
            .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
            .map(String::from)
            .unwrap_or_else(|| arg_str(args, 0));
        {
            let mut folders = self
                .runtime
                .tab_folders
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut next = folders.clone();
            let before = next.len();
            next.retain(|f| f.id != id);
            if next.len() == before {
                return Err(format!("Folder not found: {id}"));
            }
            save_tab_folders(&self.runtime.data_dir, &next)?;
            *folders = next;
        }
        if let Ok(mut items) = self.runtime.live_folder_items.lock() {
            items.remove(&id);
        }
        let mut cleared_tabs = false;
        for tab in &mut self.tabs {
            if tab.folder_id.as_deref() == Some(id.as_str()) {
                tab.folder_id = None;
                cleared_tabs = true;
            }
        }
        let payload = self.emit_and_broadcast_folders_updated();
        if cleared_tabs {
            self.emit_tabs_now();
            self.persist_session();
        }
        Ok(payload)
    }

    pub(super) fn handle_tabs_archive_today(
        &mut self,
        args: &[Value],
        window: &Window,
    ) -> Result<Value, String> {
        let obj = args.first().and_then(|v| v.as_object());
        let max_age_ms = parse_archive_max_age_ms(obj);
        let ws_filter = obj
            .and_then(|o| o.get("workspaceId").and_then(|v| v.as_str()))
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let now = now_millis();
        let cutoff = now.saturating_sub(max_age_ms);
        let split_ids = self.split_pane_tab_ids();
        let to_archive = select_archivable_today_tab_ids(
            &self.tabs,
            self.tab_state.active_tab_id.as_deref(),
            &split_ids,
            cutoff,
            ws_filter,
        );
        for tid in &to_archive {
            self.close_tab(tid, window);
        }
        let count = to_archive.len();
        Ok(json!({
            "ok": true,
            "count": count,
            "archivedCount": count,
            "archivedIds": to_archive,
        }))
    }
}
