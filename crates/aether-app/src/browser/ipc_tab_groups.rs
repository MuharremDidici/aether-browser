use super::{arg_str, BrowserEngine};
use crate::events::UserEvent;
use aether_core::models::{Tab, TabGroup};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// Ensures that within each `(workspace_id, is_pinned)` partition of `tabs`, all tabs sharing
/// the same `Some(group_id)` form one contiguous run positioned at the group's first occurrence,
/// preserving relative order within each group and among first occurrences.
pub(crate) fn enforce_workspace_group_contiguity(tabs: &mut Vec<Tab>, workspace_id: &str) -> bool {
    let mut changed = false;

    for pinned in [true, false] {
        let positions: Vec<usize> = tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| t.workspace_id == workspace_id && t.is_pinned == pinned)
            .map(|(i, _)| i)
            .collect();
        if positions.len() <= 1 {
            continue;
        }

        let mut group_members: HashMap<&str, Vec<usize>> = HashMap::new();
        for (local_idx, &tab_idx) in positions.iter().enumerate() {
            if let Some(gid) = tabs[tab_idx].group_id.as_deref() {
                group_members.entry(gid).or_default().push(local_idx);
            }
        }

        let mut emitted_groups: HashSet<&str> = HashSet::new();
        let mut new_order: Vec<usize> = Vec::with_capacity(positions.len());
        for (local_idx, &tab_idx) in positions.iter().enumerate() {
            match tabs[tab_idx].group_id.as_deref() {
                Some(gid) => {
                    if emitted_groups.insert(gid) {
                        if let Some(members) = group_members.get(gid) {
                            new_order.extend_from_slice(members);
                        }
                    }
                }
                None => new_order.push(local_idx),
            }
        }

        if new_order.iter().enumerate().all(|(i, &src)| i == src) {
            continue;
        }

        changed = true;
        let mut all: Vec<Option<Tab>> = tabs.drain(..).map(Some).collect();
        let mut pool: Vec<Option<Tab>> = positions.iter().map(|&p| all[p].take()).collect();
        for (&dst_idx, &local_src) in positions.iter().zip(new_order.iter()) {
            all[dst_idx] = pool[local_src].take();
        }
        *tabs = all.into_iter().flatten().collect();
    }

    changed
}

/// Updates `tab_id`'s `group_id` to `new_group_id` and repositions it so neither the target group
/// nor the vacated previous group is left fragmented within `(workspace_id, is_pinned)`.
pub(crate) fn reposition_tab_for_group_change(
    tabs: &mut Vec<Tab>,
    tab_id: &str,
    new_group_id: Option<String>,
) -> bool {
    let Some(idx) = tabs.iter().position(|t| t.id == tab_id) else {
        return false;
    };
    let old_group_id = tabs[idx].group_id.clone();
    if old_group_id == new_group_id {
        return false;
    }
    let ws = tabs[idx].workspace_id.clone();
    let pinned = tabs[idx].is_pinned;
    tabs[idx].group_id = new_group_id.clone();

    let joins_existing_target = new_group_id.as_deref().is_some_and(|target_gid| {
        tabs.iter().enumerate().any(|(i, t)| {
            i != idx
                && t.workspace_id == ws
                && t.is_pinned == pinned
                && t.group_id.as_deref() == Some(target_gid)
        })
    });

    let splits_old_group = !joins_existing_target
        && old_group_id.as_deref().is_some_and(|old_gid| {
            let mut has_before = false;
            let mut has_after = false;
            for (i, t) in tabs.iter().enumerate() {
                if i == idx
                    || t.workspace_id != ws
                    || t.is_pinned != pinned
                    || t.group_id.as_deref() != Some(old_gid)
                {
                    continue;
                }
                if i < idx {
                    has_before = true;
                } else {
                    has_after = true;
                }
            }
            has_before && has_after
        });

    let anchor_gid = if joins_existing_target {
        new_group_id.as_deref()
    } else if splits_old_group {
        old_group_id.as_deref()
    } else {
        None
    };

    if let Some(gid) = anchor_gid {
        let gid = gid.to_string();
        let tab = tabs.remove(idx);
        if let Some(last_idx) = tabs.iter().rposition(|t| {
            t.workspace_id == ws && t.is_pinned == pinned && t.group_id.as_deref() == Some(&gid)
        }) {
            tabs.insert(last_idx + 1, tab);
        } else {
            tabs.insert(idx.min(tabs.len()), tab);
        }
    }

    enforce_workspace_group_contiguity(tabs, &ws);
    true
}

/// Resolves or initializes the internal ephemeral tab island grouping ID (`isl-<prefix>`) when
/// opening a child tab from `parent_tab_id`. This ID is strictly an internal grouping key — the
/// renderer derives human-readable display labels from the island's dominant hostname/title.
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
                    if reposition_tab_for_group_change(&mut self.tabs, &id, valid_grp) {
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
        let mut seen_ws = HashSet::new();
        let workspaces: Vec<String> = self
            .tabs
            .iter()
            .filter(|t| seen_ws.insert(t.workspace_id.as_str()))
            .map(|t| t.workspace_id.clone())
            .collect();
        for ws in workspaces {
            if enforce_workspace_group_contiguity(&mut self.tabs, &ws) {
                tabs_changed = true;
            }
        }
        self.emit("event:groups-updated", json!(self.tab_state.tab_groups));
        if tabs_changed {
            self.emit_tabs_now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{enforce_workspace_group_contiguity, reposition_tab_for_group_change};
    use aether_core::models::Tab;

    fn mk_tab(id: &str, ws: &str, pinned: bool, group_id: Option<&str>) -> Tab {
        Tab {
            id: id.into(),
            url: format!("https://{id}.example.com"),
            title: id.into(),
            favicon: String::new(),
            workspace_id: ws.into(),
            group_id: group_id.map(String::from),
            island_id: None,
            is_pinned: pinned,
            is_private: false,
            is_loading: false,
            is_audible: false,
            is_muted: false,
            is_pip: false,
            is_hibernated: false,
            is_suspended: false,
            media_paused: false,
            can_go_back: false,
            can_go_forward: false,
            zoom_factor: 1.0,
            last_active_at: 0,
            memory_kb: 0,
            cpu_percent: 0.0,
            blocked_count: None,
            parent_tab_id: None,
            scroll_y: None,
            thumbnail_url: None,
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: 0,
        }
    }

    fn ids_and_groups(tabs: &[Tab]) -> Vec<(&str, Option<&str>)> {
        tabs.iter()
            .map(|t| (t.id.as_str(), t.group_id.as_deref()))
            .collect()
    }

    #[test]
    fn new_group_on_middle_tab_keeps_old_group_contiguous() {
        let mut tabs = vec![
            mk_tab("A", "ws-1", false, Some("Test")),
            mk_tab("B", "ws-1", false, Some("Test")),
            mk_tab("C", "ws-1", false, Some("Test")),
        ];
        assert!(reposition_tab_for_group_change(
            &mut tabs,
            "B",
            Some("debenem".into())
        ));
        assert_eq!(
            ids_and_groups(&tabs),
            vec![
                ("A", Some("Test")),
                ("C", Some("Test")),
                ("B", Some("debenem")),
            ]
        );
    }

    #[test]
    fn grouping_non_adjacent_tabs_coalesces_into_one_block() {
        let mut tabs = vec![
            mk_tab("A", "ws-1", false, None),
            mk_tab("B", "ws-1", false, None),
            mk_tab("C", "ws-1", false, None),
        ];
        assert!(reposition_tab_for_group_change(
            &mut tabs,
            "A",
            Some("Test".into())
        ));
        assert!(reposition_tab_for_group_change(
            &mut tabs,
            "C",
            Some("Test".into())
        ));
        assert_eq!(
            ids_and_groups(&tabs),
            vec![("A", Some("Test")), ("C", Some("Test")), ("B", None)]
        );
    }

    #[test]
    fn ungrouping_middle_tab_keeps_group_contiguous() {
        let mut tabs = vec![
            mk_tab("A", "ws-1", false, Some("Test")),
            mk_tab("B", "ws-1", false, Some("Test")),
            mk_tab("C", "ws-1", false, Some("Test")),
        ];
        assert!(reposition_tab_for_group_change(&mut tabs, "B", None));
        assert_eq!(
            ids_and_groups(&tabs),
            vec![("A", Some("Test")), ("C", Some("Test")), ("B", None)]
        );
    }

    #[test]
    fn enforce_contiguity_heals_pre_fragmented_session_and_is_idempotent() {
        let mut tabs = vec![
            mk_tab("A", "ws-1", false, Some("Test")),
            mk_tab("B", "ws-1", false, Some("debenem")),
            mk_tab("C", "ws-1", false, Some("Test")),
            mk_tab("D", "ws-1", false, None),
        ];
        assert!(enforce_workspace_group_contiguity(&mut tabs, "ws-1"));
        assert_eq!(
            ids_and_groups(&tabs),
            vec![
                ("A", Some("Test")),
                ("C", Some("Test")),
                ("B", Some("debenem")),
                ("D", None),
            ]
        );
        assert!(!enforce_workspace_group_contiguity(&mut tabs, "ws-1"));
    }

    #[test]
    fn noop_missing_and_partition_isolation() {
        let mut tabs = vec![
            mk_tab("P1", "ws-1", true, Some("Test")),
            mk_tab("U1", "ws-1", false, Some("Test")),
            mk_tab("W2", "ws-2", false, Some("Test")),
            mk_tab("U2", "ws-1", false, Some("Other")),
            mk_tab("W2b", "ws-2", false, Some("Other")),
            mk_tab("U3", "ws-1", false, Some("Test")),
        ];
        assert!(!reposition_tab_for_group_change(
            &mut tabs,
            "missing",
            Some("Test".into())
        ));
        assert!(!reposition_tab_for_group_change(
            &mut tabs,
            "U1",
            Some("Test".into())
        ));
        assert!(enforce_workspace_group_contiguity(&mut tabs, "ws-1"));
        // Pinned P1 and ws-2 tabs stay at their exact original slots (0, 2, 4).
        assert_eq!(
            ids_and_groups(&tabs),
            vec![
                ("P1", Some("Test")),
                ("U1", Some("Test")),
                ("W2", Some("Test")),
                ("U3", Some("Test")),
                ("W2b", Some("Other")),
                ("U2", Some("Other")),
            ]
        );
    }
}
