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

/// Computes the insertion index for a new tab inside `workspace_id`, grouping pinned tabs at the
/// front and opening child links immediately adjacent to `opener_tab_id` (after consecutive kids).
pub fn compute_tab_insert_index(
    tabs: &[Tab],
    workspace_id: &str,
    is_pinned: bool,
    opener_tab_id: Option<&str>,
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

    if let Some(opener_id) = opener_tab_id {
        if let Some(opener_idx) = tabs
            .iter()
            .position(|t| t.id == opener_id && t.workspace_id == workspace_id)
        {
            let mut idx = opener_idx + 1;
            while idx < tabs.len()
                && tabs[idx].workspace_id == workspace_id
                && tabs[idx].parent_tab_id.as_deref() == Some(opener_id)
            {
                idx += 1;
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
    use super::internal_page_default_title;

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
}
