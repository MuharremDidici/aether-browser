//! Pure Split View pane validation, swap, session restore, and fallback selection helpers.

use aether_core::models::{SplitPaneSlot, SplitViewState, Tab};

/// Validates that `left_id` and `right_id` are distinct tabs in `tabs` matching
/// `is_private` isolation parity (non-private tabs may span different workspaces).
pub fn validate_split_pair(tabs: &[Tab], left_id: &str, right_id: &str) -> bool {
    if left_id == right_id {
        return false;
    }
    let Some(left) = tabs.iter().find(|t| t.id == left_id) else {
        return false;
    };
    let Some(right) = tabs.iter().find(|t| t.id == right_id) else {
        return false;
    };
    left.is_private == right.is_private
}

/// Validates 2..=4 distinct pane tab IDs in `tabs` sharing `is_private` parity.
pub fn validate_split_panes(tabs: &[Tab], pane_ids: &[String]) -> bool {
    if !(2..=4).contains(&pane_ids.len()) {
        return false;
    }
    let mut seen = std::collections::HashSet::new();
    let mut expected_private: Option<bool> = None;
    for pid in pane_ids {
        if pid.is_empty() || !seen.insert(pid.as_str()) {
            return false;
        }
        let Some(tab) = tabs.iter().find(|t| &t.id == pid) else {
            return false;
        };
        match expected_private {
            None => expected_private = Some(tab.is_private),
            Some(priv_flag) if tab.is_private != priv_flag => return false,
            _ => {}
        }
    }
    true
}

pub(super) fn build_pane_slot(tabs: &[Tab], tab_id: &str) -> SplitPaneSlot {
    SplitPaneSlot {
        tab_id: Some(tab_id.to_string()),
        workspace_id: tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.workspace_id.clone()),
    }
}

/// Swaps `left_tab_id` and `right_tab_id` (and `panes[0]` / `panes[1]`) while keeping
/// `active_pane` and `active_pane_index` synchronized with `active_tab_id`.
pub fn swap_split_panes(split_view: &mut SplitViewState, active_tab_id: Option<&str>) {
    std::mem::swap(&mut split_view.left_tab_id, &mut split_view.right_tab_id);
    if split_view.panes.len() >= 2 {
        split_view.panes.swap(0, 1);
    }
    if let Some(active_id) = active_tab_id {
        if split_view.left_tab_id.as_deref() == Some(active_id) {
            split_view.active_pane = "left".into();
            split_view.active_pane_index = 0;
            return;
        }
        if split_view.right_tab_id.as_deref() == Some(active_id) {
            split_view.active_pane = "right".into();
            split_view.active_pane_index = 1;
            return;
        }
    }
    if split_view.active_pane == "right" {
        split_view.active_pane = "left".into();
        split_view.active_pane_index = 0;
    } else {
        split_view.active_pane = "right".into();
        split_view.active_pane_index = 1;
    }
}

/// Restores a validated non-private `SplitViewState` from persisted session data.
pub fn restore_validated_split_view(
    saved: &SplitViewState,
    restored_tabs: &[Tab],
) -> SplitViewState {
    let ratio = if saved.ratio.is_finite() {
        saved.ratio.clamp(0.2, 0.8)
    } else {
        0.5
    };
    if !saved.enabled {
        return SplitViewState {
            enabled: false,
            left_tab_id: None,
            right_tab_id: None,
            active_pane: "left".into(),
            ratio,
            ..Default::default()
        };
    }
    let (Some(left_id), Some(right_id)) = (&saved.left_tab_id, &saved.right_tab_id) else {
        return SplitViewState {
            enabled: false,
            left_tab_id: None,
            right_tab_id: None,
            active_pane: "left".into(),
            ratio,
            ..Default::default()
        };
    };
    let both_non_private = restored_tabs
        .iter()
        .find(|t| t.id == *left_id)
        .is_some_and(|t| !t.is_private)
        && restored_tabs
            .iter()
            .find(|t| t.id == *right_id)
            .is_some_and(|t| !t.is_private);
    if !both_non_private || !validate_split_pair(restored_tabs, left_id, right_id) {
        return SplitViewState {
            enabled: false,
            left_tab_id: None,
            right_tab_id: None,
            active_pane: "left".into(),
            ratio,
            ..Default::default()
        };
    }
    let active_pane = if saved.active_pane == "right" {
        "right".into()
    } else {
        "left".into()
    };
    let mut panes: Vec<SplitPaneSlot> = saved
        .panes
        .iter()
        .filter_map(|slot| {
            let tid = slot.tab_id.as_deref()?;
            let t = restored_tabs
                .iter()
                .find(|t| t.id == tid && !t.is_private)?;
            Some(SplitPaneSlot {
                tab_id: Some(t.id.clone()),
                workspace_id: Some(t.workspace_id.clone()),
            })
        })
        .collect();
    if panes.len() < 2 {
        panes = vec![
            build_pane_slot(restored_tabs, left_id),
            build_pane_slot(restored_tabs, right_id),
        ];
    }
    let secondary_ratio = if saved.secondary_ratio.is_finite() {
        saved.secondary_ratio.clamp(0.2, 0.8)
    } else {
        0.5
    };
    let cross_ratio = if saved.cross_ratio.is_finite() {
        saved.cross_ratio.clamp(0.2, 0.8)
    } else {
        0.5
    };
    let active_pane_index = saved.active_pane_index.min(panes.len().saturating_sub(1));
    SplitViewState {
        enabled: true,
        left_tab_id: Some(left_id.clone()),
        right_tab_id: Some(right_id.clone()),
        active_pane,
        ratio,
        layout: saved.layout,
        panes,
        active_pane_index,
        secondary_ratio,
        cross_ratio,
    }
}

/// Returns `true` when Split View should be actively displayed on screen because
/// `enabled` is true and the currently focused `active_tab_id` belongs to one of the
/// split panes (`pane_ids`). Switching to any non-split tab hides split panes until the
/// user returns to one of the split tabs.
pub fn is_split_visible_for_active_tab(
    enabled: bool,
    pane_ids: &[String],
    active_tab_id: Option<&str>,
) -> bool {
    enabled && active_tab_id.is_some_and(|aid| pane_ids.iter().any(|p| p == aid))
}

/// Resolves `(left_workspace_id, left_is_private, fallback_right_tab_id)` for `split:enable`,
/// excluding `left_id` itself so a tab can never split against itself.
///
/// Prefers the most recently active eligible tab from `activation_history` (or highest
/// `last_active_at`), then the nearest right-hand/left-hand neighbor in the same workspace,
/// returning `None` if no eligible sibling exists so the caller can open a fresh New Tab.
pub fn resolve_split_fallback_right_with_history(
    tabs: &[Tab],
    left_id: Option<&str>,
    active_workspace_id: &str,
    activation_history: &[String],
) -> (String, bool, Option<String>) {
    let left_idx = left_id.and_then(|lid| tabs.iter().position(|t| t.id == lid));
    let left_tab = left_idx.and_then(|i| tabs.get(i));
    let left_ws = left_tab
        .map(|t| t.workspace_id.clone())
        .unwrap_or_else(|| active_workspace_id.to_string());
    let left_private = left_tab.map(|t| t.is_private).unwrap_or(false);

    let is_eligible = |t: &Tab| -> bool {
        Some(t.id.as_str()) != left_id && t.workspace_id == left_ws && t.is_private == left_private
    };

    // Priority 1: most recently visited eligible tab in activation_history
    let mut fallback_right = activation_history.iter().rev().find_map(|hist_id| {
        tabs.iter()
            .find(|t| t.id == *hist_id && is_eligible(t))
            .map(|t| t.id.clone())
    });

    // Priority 2: highest non-zero `last_active_at` eligible tab
    if fallback_right.is_none() {
        fallback_right = tabs
            .iter()
            .filter(|t| is_eligible(t) && t.last_active_at > 0)
            .max_by_key(|t| t.last_active_at)
            .map(|t| t.id.clone());
    }

    // Priority 3: immediate right neighbor, then immediate left neighbor in the workspace
    if fallback_right.is_none() {
        if let Some(l_idx) = left_idx {
            fallback_right = tabs
                .iter()
                .skip(l_idx + 1)
                .find(|t| is_eligible(t))
                .or_else(|| tabs.iter().take(l_idx).rev().find(|t| is_eligible(t)))
                .map(|t| t.id.clone());
        } else {
            fallback_right = tabs.iter().find(|t| is_eligible(t)).map(|t| t.id.clone());
        }
    }

    (left_ws, left_private, fallback_right)
}

/// Legacy signature delegating to [`resolve_split_fallback_right_with_history`] with empty history.
#[cfg(test)]
pub fn resolve_split_fallback_right(
    tabs: &[Tab],
    _workspaces: &[aether_core::models::Workspace],
    left_id: Option<&str>,
    active_workspace_id: &str,
) -> (String, bool, Option<String>) {
    resolve_split_fallback_right_with_history(tabs, left_id, active_workspace_id, &[])
}
