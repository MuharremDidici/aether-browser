//! Pure helpers for workspace switch parsing, safe profile deletion, themes, and tab redaction.

use super::super::{arg_str, partition_profile_dir, remove_dir_with_retry, sanitize_partition_dir};
#[cfg(test)]
use aether_core::models::resolve_scheduled_theme_at;
use aether_core::models::{effective_global_theme, BrowserSettings, Tab, Workspace};
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;

/// Parses `(workspace_id, optional_target_tab_id)` for `workspace:switch` across positional and object arg shapes.
pub(super) fn parse_workspace_switch_args(args: &[Value]) -> (String, Option<String>) {
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        let ws_id = obj
            .get("workspaceId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let target_tab_id = obj
            .get("targetTabId")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        (ws_id, target_tab_id)
    } else {
        let ws_id = arg_str(args, 0);
        let target_tab_id = args
            .get(1)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        (ws_id, target_tab_id)
    }
}

/// Safely removes the on-disk `Profiles/<partition>` directory for a deleted non-default,
/// non-private workspace after its `WebContext` has been dropped, strictly boundary-checked
/// within `<data_dir>/Profiles`.
pub(super) fn safely_delete_workspace_profile_dir(data_dir: &Path, partition: &str) -> bool {
    let trimmed = partition.trim();
    if trimmed.is_empty()
        || trimmed == "persist:personal"
        || trimmed == "persist:ws-default"
        || trimmed == "private:ephemeral"
        || trimmed.starts_with("private:")
    {
        return false;
    }

    let sanitized = sanitize_partition_dir(trimmed);
    if sanitized.is_empty()
        || sanitized == "."
        || sanitized == ".."
        || sanitized.contains('/')
        || sanitized.contains('\\')
    {
        return false;
    }

    let profiles_root = data_dir.join("Profiles");
    if !profiles_root.is_dir() {
        return false;
    }
    let expected_target = partition_profile_dir(data_dir, trimmed);
    if expected_target.parent() != Some(profiles_root.as_path()) {
        return false;
    }
    if !expected_target.exists() {
        return false;
    }
    if let Ok(meta) = std::fs::symlink_metadata(&expected_target) {
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return false;
        }
    }
    let Ok(canon_root) = std::fs::canonicalize(&profiles_root) else {
        return false;
    };
    let Ok(canon_target) = std::fs::canonicalize(&expected_target) else {
        return false;
    };
    if canon_target == canon_root || canon_target.parent() != Some(canon_root.as_path()) {
        return false;
    }

    remove_dir_with_retry(canon_target);
    true
}

fn resolve_workspace_theme_with_global(
    workspaces: &[Workspace],
    workspace_id: &str,
    global_theme: String,
) -> String {
    workspaces
        .iter()
        .find(|w| w.id == workspace_id)
        .and_then(|w| w.theme_override.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or(global_theme)
}

/// Resolves the effective theme for `workspace_id`, falling back to `effective_global_theme(settings)`
/// (which evaluates the day/night schedule when enabled) if the workspace has no `theme_override`.
pub(crate) fn resolve_effective_theme_for_workspace(
    workspaces: &[Workspace],
    settings: &BrowserSettings,
    workspace_id: &str,
) -> String {
    let global_theme = effective_global_theme(settings);
    resolve_workspace_theme_with_global(workspaces, workspace_id, global_theme)
}

/// Deterministic variant of [`resolve_effective_theme_for_workspace`] at a given minute of the day.
#[cfg(test)]
pub(crate) fn resolve_effective_theme_for_workspace_at(
    workspaces: &[Workspace],
    settings: &BrowserSettings,
    workspace_id: &str,
    minutes_of_day: u16,
) -> String {
    let global_theme = resolve_scheduled_theme_at(settings, minutes_of_day);
    resolve_workspace_theme_with_global(workspaces, workspace_id, global_theme)
}

/// Strictly redacts `title`, `url`, `favicon`, and `thumbnail_url` for any tab belonging
/// to a workspace ID present in `locked_workspaces`.
pub(super) fn redact_tabs_for_locked_workspaces(
    tabs: &[Tab],
    locked_workspaces: &HashSet<&str>,
) -> Vec<Tab> {
    if locked_workspaces.is_empty() {
        return tabs.to_vec();
    }
    tabs.iter()
        .map(|tab| {
            if locked_workspaces.contains(tab.workspace_id.as_str()) {
                let mut safe = tab.clone();
                safe.title = "Locked Space".to_string();
                safe.url = "about:blank".to_string();
                safe.favicon = String::new();
                safe.thumbnail_url = None;
                safe
            } else {
                tab.clone()
            }
        })
        .collect()
}
