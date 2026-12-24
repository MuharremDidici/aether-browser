//! Tab Folders CRUD persistence and `tabs:archive-today` handler.

use crate::browser::{arg_str, BrowserEngine};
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

pub(in crate::browser) fn load_tab_folders(data_dir: &Path) -> Vec<TabFolder> {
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
        if let Some(pos) = self.tab_folders.iter().position(|f| f.id == folder.id) {
            self.tab_folders[pos] = folder;
        } else {
            self.tab_folders.push(folder);
        }
        save_tab_folders(&self.runtime.data_dir, &self.tab_folders)?;
        self.emit("event:folders-updated", json!(&self.tab_folders));
        Ok(json!(self.tab_folders))
    }

    pub(super) fn handle_folders_delete(&mut self, args: &[Value]) -> Result<Value, String> {
        let id = args
            .first()
            .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
            .map(String::from)
            .unwrap_or_else(|| arg_str(args, 0));
        let before = self.tab_folders.len();
        self.tab_folders.retain(|f| f.id != id);
        if self.tab_folders.len() == before {
            return Err(format!("Folder not found: {id}"));
        }
        let mut cleared_tabs = false;
        for tab in &mut self.tabs {
            if tab.folder_id.as_deref() == Some(id.as_str()) {
                tab.folder_id = None;
                cleared_tabs = true;
            }
        }
        save_tab_folders(&self.runtime.data_dir, &self.tab_folders)?;
        self.emit("event:folders-updated", json!(&self.tab_folders));
        if cleared_tabs {
            self.emit_tabs_now();
            self.persist_session();
        }
        Ok(json!(self.tab_folders))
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
