//! Pure tab list ordering, insertion, close-to-right, and workspace-isolated selection helpers.

use aether_core::models::{Tab, INTERNAL_PROTOCOL};

pub(crate) fn internal_page_default_title(url: &str) -> &'static str {
    let route = url
        .strip_prefix(INTERNAL_PROTOCOL)
        .unwrap_or("")
        .trim_start_matches('/')
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match route.as_str() {
        "settings" => "Settings",
        "history" => "History",
        "bookmarks" => "Bookmarks",
        "downloads" => "Downloads",
        "passwords" => "Passwords",
        "vault" => "Password Vault",
        "performance" => "Performance",
        "workspaces" => "Workspaces",
        "about" => "About Aether",
        "flags" => "Experiments",
        "extensions" => "Extensions",
        "profiles" => "Profiles",
        "work" => "Aether Work",
        "error" => "Page Error",
        _ => "New Tab",
    }
}

/// Updates `last_active_at` on the outgoing active tab before switching to `incoming_tab_id`.
pub fn stamp_outgoing_active_tab(
    tabs: &mut [Tab],
    outgoing_tab_id: Option<&str>,
    incoming_tab_id: &str,
    now: u64,
) {
    let Some(out_id) = outgoing_tab_id else {
        return;
    };
    if out_id == incoming_tab_id {
        return;
    }
    for tab in tabs {
        if tab.id == out_id {
            tab.last_active_at = now;
            break;
        }
    }
}

/// Selects the nearest surviving tab strictly within `workspace_id` after removing a tab at
/// `removed_idx`, preferring the right-hand neighbor first, then the left-hand neighbor.
pub fn select_next_tab_in_workspace(
    remaining_tabs: &[Tab],
    removed_idx: usize,
    workspace_id: &str,
) -> Option<String> {
    if let Some(right) = remaining_tabs
        .iter()
        .skip(removed_idx)
        .find(|t| t.workspace_id == workspace_id)
    {
        return Some(right.id.clone());
    }
    remaining_tabs
        .iter()
        .take(removed_idx)
        .rev()
        .find(|t| t.workspace_id == workspace_id)
        .map(|t| t.id.clone())
}

/// Records `tab_id` as the most recently activated tab in `history`, deduplicating prior entries.
pub fn record_tab_activation_in_history(history: &mut Vec<String>, tab_id: &str) {
    if tab_id.is_empty() {
        return;
    }
    history.retain(|id| id != tab_id);
    history.push(tab_id.to_string());
}

/// Prunes closed or missing tab IDs from `history` against `surviving_tabs`.
pub fn prune_tab_activation_history(history: &mut Vec<String>, surviving_tabs: &[Tab]) {
    history.retain(|id| surviving_tabs.iter().any(|t| t.id == *id));
}

/// Selects the next active tab in `closing_tab.workspace_id` after removing `closing_tab` at
/// `removed_idx`:
/// 1. Next sibling tab immediately at/after `removed_idx` in the same workspace sharing `parent_tab_id`.
/// 2. Opener tab (`parent_tab_id`) if still present in `remaining_tabs` within the same workspace.
/// 3. Most recently active surviving tab in the same workspace via `activation_history` (from end),
///    or max non-zero `last_active_at` if history yields no surviving match.
/// 4. Fallback to `select_next_tab_in_workspace`.
pub fn select_next_tab_on_close(
    remaining_tabs: &[Tab],
    removed_idx: usize,
    closing_tab: &Tab,
    activation_history: &[String],
) -> Option<String> {
    let ws = &closing_tab.workspace_id;

    if let Some(ref parent_id) = closing_tab.parent_tab_id {
        if let Some(next_sibling) = remaining_tabs
            .iter()
            .skip(removed_idx)
            .find(|t| t.workspace_id == *ws)
        {
            if next_sibling.parent_tab_id.as_deref() == Some(parent_id.as_str()) {
                return Some(next_sibling.id.clone());
            }
        }
        if remaining_tabs
            .iter()
            .any(|t| t.id == *parent_id && t.workspace_id == *ws)
        {
            return Some(parent_id.clone());
        }
    }

    for hist_id in activation_history.iter().rev() {
        if remaining_tabs
            .iter()
            .any(|t| t.id == *hist_id && t.workspace_id == *ws)
        {
            return Some(hist_id.clone());
        }
    }

    if let Some(mru_tab) = remaining_tabs
        .iter()
        .filter(|t| t.workspace_id == *ws && t.last_active_at > 0)
        .max_by_key(|t| t.last_active_at)
    {
        return Some(mru_tab.id.clone());
    }

    select_next_tab_in_workspace(remaining_tabs, removed_idx, ws)
}

/// Computes the insertion index for a new tab inside `workspace_id`, keeping pinned tabs at the
/// front, appending explicitly grouped tabs to their existing group block, and opening child links
/// immediately adjacent to `opener_tab_id` without splitting an existing tab group.
pub fn compute_tab_insert_index(
    tabs: &[Tab],
    workspace_id: &str,
    is_pinned: bool,
    opener_tab_id: Option<&str>,
    group_id: Option<&str>,
) -> usize {
    if is_pinned {
        if let Some(last_pinned) = tabs
            .iter()
            .rposition(|t| t.workspace_id == workspace_id && t.is_pinned)
        {
            return last_pinned + 1;
        }
        return tabs
            .iter()
            .position(|t| t.workspace_id == workspace_id)
            .unwrap_or(tabs.len());
    }

    let target_group = group_id.filter(|g| !g.is_empty());
    if let Some(gid) = target_group {
        if let Some(last_group_idx) = tabs.iter().rposition(|t| {
            t.workspace_id == workspace_id && !t.is_pinned && t.group_id.as_deref() == Some(gid)
        }) {
            return last_group_idx + 1;
        }
    }

    if let Some(opener_id) = opener_tab_id {
        if let Some(opener_idx) = tabs
            .iter()
            .position(|t| t.id == opener_id && t.workspace_id == workspace_id)
        {
            let opener_gid = tabs[opener_idx]
                .group_id
                .as_deref()
                .filter(|g| !g.is_empty());
            let mut idx = opener_idx + 1;
            while idx < tabs.len()
                && tabs[idx].workspace_id == workspace_id
                && !tabs[idx].is_pinned
                && tabs[idx].parent_tab_id.as_deref() == Some(opener_id)
            {
                idx += 1;
            }
            if let Some(og) = opener_gid {
                if target_group != Some(og) {
                    while idx < tabs.len()
                        && tabs[idx].workspace_id == workspace_id
                        && !tabs[idx].is_pinned
                        && tabs[idx].group_id.as_deref() == Some(og)
                    {
                        idx += 1;
                    }
                }
            }
            if idx > 0 && idx < tabs.len() {
                let prev = &tabs[idx - 1];
                let curr = &tabs[idx];
                if prev.workspace_id == workspace_id
                    && !prev.is_pinned
                    && curr.workspace_id == workspace_id
                    && !curr.is_pinned
                {
                    if let Some(bisected_gid) = prev.group_id.as_deref().filter(|g| {
                        !g.is_empty()
                            && curr.group_id.as_deref() == Some(*g)
                            && target_group != Some(*g)
                    }) {
                        while idx < tabs.len()
                            && tabs[idx].workspace_id == workspace_id
                            && !tabs[idx].is_pinned
                            && tabs[idx].group_id.as_deref() == Some(bisected_gid)
                        {
                            idx += 1;
                        }
                    }
                }
            }
            return idx;
        }
    }

    if let Some(last_ws_idx) = tabs.iter().rposition(|t| t.workspace_id == workspace_id) {
        last_ws_idx + 1
    } else {
        tabs.len()
    }
}

/// Removes all unpinned tabs to the right of `anchor_tab_id` in the same workspace and returns them.
pub fn close_tabs_to_right_in_list(tabs: &mut Vec<Tab>, anchor_tab_id: &str) -> Vec<Tab> {
    let Some(anchor_idx) = tabs.iter().position(|t| t.id == anchor_tab_id) else {
        return Vec::new();
    };
    let ws = tabs[anchor_idx].workspace_id.clone();
    let mut removed = Vec::new();
    let mut kept = Vec::with_capacity(tabs.len());
    for (idx, tab) in tabs.drain(..).enumerate() {
        if idx > anchor_idx && tab.workspace_id == ws && !tab.is_pinned {
            removed.push(tab);
        } else {
            kept.push(tab);
        }
    }
    *tabs = kept;
    removed
}

/// Computes the insertion index when re-docking a live tab into `workspace_id` at normalized
/// `[0.0, 1.0]` `insert_ratio`, keeping all pinned tabs strictly ahead of unpinned tabs.
pub fn compute_redock_insert_index(tabs: &[Tab], workspace_id: &str, insert_ratio: f64) -> usize {
    let ratio = if insert_ratio.is_finite() {
        insert_ratio.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let ws_indices: Vec<usize> = tabs
        .iter()
        .enumerate()
        .filter(|(_, t)| t.workspace_id == workspace_id)
        .map(|(i, _)| i)
        .collect();
    if ws_indices.is_empty() {
        return tabs.len();
    }

    let unpinned_indices: Vec<usize> = ws_indices
        .iter()
        .copied()
        .filter(|&i| !tabs[i].is_pinned)
        .collect();
    if unpinned_indices.is_empty() {
        return ws_indices.last().copied().unwrap_or(0) + 1;
    }

    let pos = (unpinned_indices.len() as f64 * ratio).round() as usize;
    if pos >= unpinned_indices.len() {
        unpinned_indices[unpinned_indices.len() - 1] + 1
    } else {
        unpinned_indices[pos]
    }
}

pub(crate) fn prepare_adopted_live_tab(tab: &mut Tab, now: u64) {
    tab.group_id = None;
    tab.parent_tab_id = None;
    tab.island_id = None;
    tab.is_pinned = false;
    tab.is_hibernated = false;
    tab.is_suspended = false;
    tab.last_active_at = now;
}

#[cfg(test)]
mod tests {
    use super::{compute_tab_insert_index, internal_page_default_title};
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

    #[test]
    fn internal_page_titles_handle_vault_performance_and_suffixes() {
        assert_eq!(internal_page_default_title("aether://settings"), "Settings");
        assert_eq!(
            internal_page_default_title("aether://vault"),
            "Password Vault"
        );
        assert_eq!(
            internal_page_default_title("aether://performance?tab=ram"),
            "Performance"
        );
        assert_eq!(
            internal_page_default_title("aether://Settings/privacy#doh"),
            "Settings"
        );
        assert_eq!(
            internal_page_default_title("aether://extensions"),
            "Extensions"
        );
        assert_eq!(internal_page_default_title("aether://profiles"), "Profiles");
        assert_eq!(internal_page_default_title("aether://work"), "Aether Work");
        assert_eq!(internal_page_default_title("aether://newtab"), "New Tab");
    }

    #[test]
    fn ungrouped_child_from_group_opener_inserts_after_group_block() {
        let tabs = vec![
            mk_tab("A", "ws-1", false, Some("Test")),
            mk_tab("C", "ws-1", false, Some("Test")),
            mk_tab("D", "ws-1", false, None),
        ];
        assert_eq!(
            compute_tab_insert_index(&tabs, "ws-1", false, Some("A"), None),
            2
        );
        // New tab in a distinct group also avoids splitting Test.
        assert_eq!(
            compute_tab_insert_index(&tabs, "ws-1", false, Some("A"), Some("Other")),
            2
        );
    }

    #[test]
    fn new_tab_with_existing_group_appends_after_last_member() {
        let tabs = vec![
            mk_tab("P", "ws-1", true, Some("Test")),
            mk_tab("A", "ws-1", false, Some("Test")),
            mk_tab("C", "ws-1", false, Some("Test")),
            mk_tab("D", "ws-1", false, None),
        ];
        assert_eq!(
            compute_tab_insert_index(&tabs, "ws-1", false, None, Some("Test")),
            3
        );
        assert_eq!(
            compute_tab_insert_index(&tabs, "ws-1", false, Some("D"), Some("Test")),
            3
        );
        // Pinned tab ignores group_id and stays at the pinned boundary.
        assert_eq!(
            compute_tab_insert_index(&tabs, "ws-1", true, None, Some("Test")),
            1
        );
    }

    #[test]
    fn ungrouped_opener_child_joined_group_never_bisects_group() {
        let mut child_in_group = mk_tab("A", "ws-1", false, Some("Test"));
        child_in_group.parent_tab_id = Some("D".into());
        let tabs = vec![
            mk_tab("D", "ws-1", false, None),
            child_in_group,
            mk_tab("C", "ws-1", false, Some("Test")),
        ];
        assert_eq!(
            compute_tab_insert_index(&tabs, "ws-1", false, Some("D"), None),
            3
        );
        // New child in a distinct group also avoids bisecting Test.
        assert_eq!(
            compute_tab_insert_index(&tabs, "ws-1", false, Some("D"), Some("NewGroup")),
            3
        );
        // Stops immediately after the bisected group when another tab follows.
        let mut with_trailing = tabs;
        with_trailing.push(mk_tab("E", "ws-1", false, None));
        assert_eq!(
            compute_tab_insert_index(&with_trailing, "ws-1", false, Some("D"), None),
            3
        );
    }

    #[test]
    fn empty_group_id_does_not_trigger_skip() {
        let mut child_empty = mk_tab("A", "ws-1", false, Some(""));
        child_empty.parent_tab_id = Some("D".into());
        let tabs = vec![
            mk_tab("D", "ws-1", false, Some("")),
            child_empty,
            mk_tab("C", "ws-1", false, Some("")),
        ];
        assert_eq!(
            compute_tab_insert_index(&tabs, "ws-1", false, Some("D"), None),
            2
        );
    }
}
