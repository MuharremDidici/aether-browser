use super::{arg_str, BrowserEngine};
use crate::events::UserEvent;
use aether_core::models::{Tab, TabGroup};
use serde_json::{json, Value};
use uuid::Uuid;

/// Resolves or initializes the tab island ID when opening a child tab from `parent_tab_id`.
pub(crate) fn assign_tab_island_on_create(
    tabs: &mut [Tab],
    auto_tab_islands: bool,
    parent_tab_id: Option<&str>,
) -> Option<String> {
    if !auto_tab_islands {
        return None;
    }
    let pid = parent_tab_id?;
    let parent = tabs.iter_mut().find(|t| t.id == pid)?;
    let isl = parent
        .island_id
        .clone()
        .unwrap_or_else(|| format!("isl-{}", pid.chars().take(8).collect::<String>()));
    parent.island_id = Some(isl.clone());
    Some(isl)
}

impl BrowserEngine {
    pub(super) fn handle_ipc_tab_groups(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "tab:set-group" => {
                let id = arg_str(args, 0);
                let grp = args
                    .get(1)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                if let Some(tab_ws) = self
                    .tabs
                    .iter()
                    .find(|t| t.id == id)
                    .map(|t| t.workspace_id.clone())
                {
                    let valid_grp = grp.filter(|gid| {
                        self.tab_state
                            .tab_groups
                            .iter()
                            .any(|g| g.id == *gid && g.workspace_id == tab_ws)
                    });
                    if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                        t.group_id = valid_grp;
                        self.emit_tabs_now();
                        self.persist_session();
                    }
                }
                Ok(Value::Null)
            }
            "group:create" => {
                let requested_ws = args
                    .get(2)
                    .and_then(|v| v.as_str())
                    .filter(|ws| self.tab_state.workspaces.iter().any(|w| w.id == *ws))
                    .map(String::from)
                    .unwrap_or_else(|| self.tab_state.active_workspace_id.clone());
                let grp = TabGroup {
                    id: Uuid::new_v4().to_string(),
                    name: arg_str(args, 0),
                    color: arg_str(args, 1),
                    collapsed: false,
                    workspace_id: requested_ws,
                };
                self.tab_state.tab_groups.push(grp.clone());
                let _ = self
                    .storage_lock()
                    .save_tab_groups(self.tab_state.tab_groups.clone());
                self.persist_session();
                self.emit_and_broadcast_tab_groups_updated(None);
                Ok(json!(grp))
            }
            "group:update" => {
                let id = arg_str(args, 0);
                let patch = args.get(1).cloned().unwrap_or(json!({}));
                let updated = self
                    .tab_state
                    .tab_groups
                    .iter_mut()
                    .find(|g| g.id == id)
                    .map(|g| {
                        if let Some(n) = patch.get("name").and_then(|v| v.as_str()) {
                            g.name = n.into();
                        }
                        if let Some(c) = patch.get("color").and_then(|v| v.as_str()) {
                            g.color = c.into();
                        }
                        if let Some(col) = patch.get("collapsed").and_then(|v| v.as_bool()) {
                            g.collapsed = col;
                        }
                        g.clone()
                    });
                if updated.is_some() {
                    let _ = self
                        .storage_lock()
                        .save_tab_groups(self.tab_state.tab_groups.clone());
                    self.persist_session();
                    self.emit_and_broadcast_tab_groups_updated(None);
                }
                Ok(json!(updated))
            }
            "group:delete" => {
                let id = arg_str(args, 0);
                self.tab_state.tab_groups.retain(|g| g.id != id);
                for t in &mut self.tabs {
                    if t.group_id.as_deref() == Some(id.as_str()) {
                        t.group_id = None;
                    }
                }
                let _ = self
                    .storage_lock()
                    .save_tab_groups(self.tab_state.tab_groups.clone());
                self.persist_session();
                self.emit_and_broadcast_tab_groups_updated(Some(id));
                self.emit_tabs_now();
                Ok(Value::Null)
            }
            _ => return None,
        };
        Some(res)
    }

    pub(super) fn emit_and_broadcast_tab_groups_updated(&self, deleted_group_id: Option<String>) {
        self.emit("event:groups-updated", json!(self.tab_state.tab_groups));
        let _ = self.proxy.send_event(UserEvent::TabGroupsUpdatedBroadcast {
            source_window_id: self.window_id,
            tab_groups: self.tab_state.tab_groups.clone(),
            deleted_group_id,
        });
    }

    pub fn on_tab_groups_synced_from_sibling(
        &mut self,
        tab_groups: &[TabGroup],
        deleted_group_id: Option<&str>,
    ) {
        self.tab_state.tab_groups = tab_groups.to_vec();
        let mut tabs_changed = false;
        for t in &mut self.tabs {
            let group_invalid = deleted_group_id
                .is_some_and(|gid| t.group_id.as_deref() == Some(gid))
                || t.group_id
                    .as_deref()
                    .is_some_and(|gid| !self.tab_state.tab_groups.iter().any(|g| g.id == gid));
            if group_invalid {
                t.group_id = None;
                tabs_changed = true;
            }
        }
        self.emit("event:groups-updated", json!(self.tab_state.tab_groups));
        if tabs_changed {
            self.emit_tabs_now();
        }
    }
}
