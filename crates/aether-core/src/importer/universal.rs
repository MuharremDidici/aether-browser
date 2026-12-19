use super::chromium::parse_chromium_bookmarks_json;
use super::common::{
    is_safe_import_http_url, read_bounded_file_string, MAX_BOOKMARK_TREE_DEPTH,
    MAX_IMPORT_TEXT_BYTES,
};
use super::firefox::import_firefox_bookmarks_from_profile;
use crate::models::{now_millis, Bookmark, ImportedCredential, TabFolder, Workspace};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use uuid::Uuid;

// ============================================================================
// Universal Importers: Zen, Arc, Ardia, Compass, Bitwarden/1Password/KeePass
// ============================================================================

#[derive(Debug, Clone, Default)]
pub struct UniversalImportBundle {
    pub bookmarks: Vec<Bookmark>,
    pub workspaces: Vec<Workspace>,
    pub tab_folders: Vec<TabFolder>,
    pub credentials: Vec<ImportedCredential>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZenContainerEntry {
    pub user_context_id: u32,
    pub name: String,
    pub icon: String,
    pub color: String,
    pub public: bool,
}

fn make_imported_workspace(id: String, name: String, icon: String, color: String) -> Workspace {
    let safe_id = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect::<String>();
    let ws_id = if safe_id.is_empty() {
        format!("ws-imp-{}", Uuid::new_v4())
    } else {
        safe_id
    };
    Workspace {
        id: ws_id.clone(),
        name: if name.trim().is_empty() {
            "Imported Space".to_string()
        } else {
            name.trim().to_string()
        },
        icon: if icon.trim().is_empty() {
            "globe".to_string()
        } else {
            icon.trim().to_string()
        },
        color: if color.trim().is_empty() {
            "indigo".to_string()
        } else {
            color.trim().to_string()
        },
        partition: format!("persist:{ws_id}"),
        is_private: false,
        strict_isolation: false,
        theme_override: None,
        accent_override: None,
        route_mode: "direct".into(),
        locked_by_biometric: false,
        biometric_auto_lock_minutes: 0,
        biometric_lock_on_blur: false,
        external_agent_policy: "read-only".into(),
        routing_rules: Vec::new(),
    }
}

/// Parses Firefox / Zen Browser `containers.json` (`identities` array).
pub fn parse_zen_containers_json(raw: &str) -> Result<Vec<ZenContainerEntry>, String> {
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid Zen containers.json: {e}"))?;
    let identities = root
        .get("identities")
        .and_then(Value::as_array)
        .ok_or_else(|| "Missing 'identities' array in containers.json".to_string())?;
    let mut out = Vec::new();
    for entry in identities {
        let public = entry.get("public").and_then(Value::as_bool).unwrap_or(true);
        if !public {
            continue;
        }
        let user_context_id = entry
            .get("userContextId")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0);
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Container")
            .to_string();
        let icon = entry
            .get("icon")
            .and_then(Value::as_str)
            .unwrap_or("globe")
            .to_string();
        let color = entry
            .get("color")
            .and_then(Value::as_str)
            .unwrap_or("indigo")
            .to_string();
        out.push(ZenContainerEntry {
            user_context_id,
            name,
            icon,
            color,
            public,
        });
    }
    Ok(out)
}

/// Parses Zen Browser `zen-workspaces.json` (array or `{ "workspaces": [...] }`) into Aether [`Workspace`]s.
pub fn parse_zen_workspaces_json(
    raw: &str,
    containers: &[ZenContainerEntry],
) -> Result<Vec<Workspace>, String> {
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid zen-workspaces.json: {e}"))?;
    let items = if let Some(arr) = root.as_array() {
        arr
    } else if let Some(arr) = root.get("workspaces").and_then(Value::as_array) {
        arr
    } else {
        return Err("Expected workspaces array in zen-workspaces.json".to_string());
    };

    let mut out = Vec::new();
    for item in items {
        let raw_id = item
            .get("uuid")
            .or_else(|| item.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Zen Space");
        let container_id = item
            .get("containerTabId")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok());
        let matched_container =
            container_id.and_then(|cid| containers.iter().find(|c| c.user_context_id == cid));

        let icon = item
            .get("icon")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| matched_container.map(|c| c.icon.as_str()))
            .unwrap_or("globe");
        let color = item
            .get("color")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| matched_container.map(|c| c.color.as_str()))
            .unwrap_or("indigo");
        let ws_id = if raw_id.is_empty() {
            format!("zen-{}", out.len() + 1)
        } else {
            format!("zen-{raw_id}")
        };
        out.push(make_imported_workspace(
            ws_id,
            name.to_string(),
            icon.to_string(),
            color.to_string(),
        ));
    }
    Ok(out)
}

/// Imports workspaces, containers, and bookmarks from a Zen Browser profile directory.
pub fn import_zen_profile_dir(profile_dir: &Path) -> Result<UniversalImportBundle, String> {
    let mut bundle = UniversalImportBundle::default();
    let containers_path = profile_dir.join("containers.json");
    let containers = if containers_path.is_file() {
        let raw = read_bounded_file_string(&containers_path, MAX_IMPORT_TEXT_BYTES)?;
        parse_zen_containers_json(&raw)?
    } else {
        Vec::new()
    };

    let ws_path = profile_dir.join("zen-workspaces.json");
    if ws_path.is_file() {
        let raw = read_bounded_file_string(&ws_path, MAX_IMPORT_TEXT_BYTES)?;
        bundle.workspaces = parse_zen_workspaces_json(&raw, &containers)?;
    } else {
        for c in &containers {
            bundle.workspaces.push(make_imported_workspace(
                format!("zen-ctx-{}", c.user_context_id),
                c.name.clone(),
                c.icon.clone(),
                c.color.clone(),
            ));
        }
    }

    if let Ok(bms) = import_firefox_bookmarks_from_profile(profile_dir) {
        bundle.bookmarks = bms;
    }
    Ok(bundle)
}

/// Parses an Arc Browser `StorableSidebar.json` into Spaces (`Workspace`), nested `TabFolder`s,
/// and pinned/saved tabs (`Bookmark`).
pub fn parse_arc_storable_sidebar_json(raw: &str) -> Result<UniversalImportBundle, String> {
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid Arc StorableSidebar.json: {e}"))?;
    let mut bundle = UniversalImportBundle::default();
    let containers = root
        .get("sidebar")
        .and_then(|s| s.get("containers"))
        .and_then(Value::as_array)
        .ok_or_else(|| "Missing 'sidebar.containers' array in StorableSidebar.json".to_string())?;

    for container in containers {
        if let Some(spaces) = container.get("spaces").and_then(Value::as_array) {
            for sp in spaces {
                if let Some(obj) = sp.as_object() {
                    let id = obj.get("id").and_then(Value::as_str).unwrap_or("").trim();
                    let title = obj
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("Arc Space")
                        .trim();
                    let icon = obj
                        .get("customInfo")
                        .and_then(|c| c.get("iconType"))
                        .and_then(|i| i.get("icon"))
                        .and_then(Value::as_str)
                        .unwrap_or("sparkles");
                    let ws_id = if id.is_empty() {
                        format!("arc-{}", bundle.workspaces.len() + 1)
                    } else {
                        format!("arc-{id}")
                    };
                    bundle.workspaces.push(make_imported_workspace(
                        ws_id,
                        title.to_string(),
                        icon.to_string(),
                        "indigo".into(),
                    ));
                }
            }
        }

        let mut by_id: HashMap<String, &Value> = HashMap::new();
        if let Some(items) = container.get("items").and_then(Value::as_array) {
            for item in items {
                if let Some(id) = item.get("id").and_then(Value::as_str) {
                    by_id.insert(id.to_string(), item);
                }
            }
            for item in items {
                let is_root_list = item.get("parentID").is_some_and(Value::is_null)
                    || item.get("parentID").is_none();
                if is_root_list {
                    walk_arc_item(item, "Arc Imported", None, 0, &by_id, &mut bundle);
                }
            }
        }
    }

    Ok(bundle)
}

fn walk_arc_item(
    item: &Value,
    current_folder: &str,
    parent_folder_id: Option<&str>,
    depth: usize,
    by_id: &HashMap<String, &Value>,
    bundle: &mut UniversalImportBundle,
) {
    if depth > MAX_BOOKMARK_TREE_DEPTH {
        return;
    }
    if let Some(tab) = item.get("data").and_then(|d| d.get("tab")) {
        if let Some(url) = tab.get("savedURL").and_then(Value::as_str) {
            let trimmed = url.trim();
            if is_safe_import_http_url(trimmed) {
                let title = tab
                    .get("savedTitle")
                    .or_else(|| item.get("title"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(trimmed);
                bundle.bookmarks.push(Bookmark {
                    id: Uuid::new_v4().to_string(),
                    title: title.to_string(),
                    url: trimmed.to_string(),
                    favicon: None,
                    folder: current_folder.to_string(),
                    created_at: now_millis(),
                });
            }
        }
        return;
    }

    let folder_title = item
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(current_folder);

    let this_folder_id = if item.get("childrenIds").is_some()
        && item
            .get("title")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
    {
        let fid = item
            .get("id")
            .and_then(Value::as_str)
            .map(|s| format!("arc-f-{s}"))
            .unwrap_or_else(|| format!("arc-f-{}", Uuid::new_v4()));
        bundle.tab_folders.push(TabFolder {
            id: fid.clone(),
            name: folder_title.to_string(),
            workspace_id: "ws-default".into(),
            parent_folder_id: parent_folder_id.map(str::to_string),
            color: None,
            collapsed: false,
            order: bundle.tab_folders.len() as u32,
            live_config: None,
        });
        Some(fid)
    } else {
        parent_folder_id.map(str::to_string)
    };

    if let Some(child_ids) = item.get("childrenIds").and_then(Value::as_array) {
        for cid_val in child_ids {
            if let Some(cid) = cid_val.as_str() {
                if let Some(child) = by_id.get(cid) {
                    walk_arc_item(
                        child,
                        folder_title,
                        this_folder_id.as_deref(),
                        depth + 1,
                        by_id,
                        bundle,
                    );
                }
            }
        }
    }
}

fn parse_spaces_and_bookmarks_json(
    raw: &str,
    prefix: &str,
    default_folder: &str,
) -> Result<UniversalImportBundle, String> {
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid {prefix} export JSON: {e}"))?;
    let mut bundle = UniversalImportBundle::default();

    if root.get("roots").is_some() {
        bundle.bookmarks = parse_chromium_bookmarks_json(raw)?;
    }

    if let Some(spaces) = root
        .get("spaces")
        .or_else(|| root.get("workspaces"))
        .and_then(Value::as_array)
    {
        for (idx, sp) in spaces.iter().enumerate() {
            let id = sp
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| format!("{prefix}-{s}"))
                .unwrap_or_else(|| format!("{prefix}-{}", idx + 1));
            let name = sp
                .get("name")
                .or_else(|| sp.get("title"))
                .and_then(Value::as_str)
                .unwrap_or("Imported Space");
            let icon = sp.get("icon").and_then(Value::as_str).unwrap_or("globe");
            let color = sp.get("color").and_then(Value::as_str).unwrap_or("indigo");
            bundle.workspaces.push(make_imported_workspace(
                id,
                name.to_string(),
                icon.to_string(),
                color.to_string(),
            ));
        }
    }

    for list_key in ["bookmarks", "pinnedTabs", "tabs"] {
        if let Some(items) = root.get(list_key).and_then(Value::as_array) {
            for item in items {
                if let Some(url) = item.get("url").and_then(Value::as_str) {
                    let trimmed = url.trim();
                    if is_safe_import_http_url(trimmed) {
                        let title = item
                            .get("title")
                            .or_else(|| item.get("name"))
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(trimmed);
                        let folder = item
                            .get("folder")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(default_folder);
                        bundle.bookmarks.push(Bookmark {
                            id: Uuid::new_v4().to_string(),
                            title: title.to_string(),
                            url: trimmed.to_string(),
                            favicon: None,
                            folder: folder.to_string(),
                            created_at: now_millis(),
                        });
                    }
                }
            }
        }
    }

    Ok(bundle)
}

/// Parses an Ardia browser export JSON (Chromium `roots` and/or Ardia `spaces`/`bookmarks`/`tabs`).
pub fn parse_ardia_export_json(raw: &str) -> Result<UniversalImportBundle, String> {
    parse_spaces_and_bookmarks_json(raw, "ardia", "Ardia")
}

/// Parses a Compass browser export JSON (spaces, pinned tabs, and bookmarks).
pub fn parse_compass_export_json(raw: &str) -> Result<UniversalImportBundle, String> {
    parse_spaces_and_bookmarks_json(raw, "compass", "Compass")
}
