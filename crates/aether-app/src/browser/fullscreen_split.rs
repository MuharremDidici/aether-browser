//! Borderless / HTML fullscreen transitions and Split View IPC / pane management.

use super::{arg_str, clamp_window_to_monitor, BrowserEngine, FocusOwner};
use crate::webview2_hooks;
use aether_core::models::{
    now_millis, SplitLayoutPreset, SplitPaneSlot, SplitViewState, Tab, INTERNAL_PROTOCOL,
};
use serde_json::{json, Value};
use tao::window::{Fullscreen, Window};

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

fn build_pane_slot(tabs: &[Tab], tab_id: &str) -> SplitPaneSlot {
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

/// Snapshot of fullscreen + pre-fullscreen maximize flags used to keep all
/// F11 <-> HTML5 fullscreen transitions deterministic and unit-testable.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FullscreenTransitionState {
    pub html_fullscreen: bool,
    pub f11_fullscreen: bool,
    pub was_maximized_before_fullscreen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FullscreenTransitionAction {
    None,
    EnterBorderless,
    ExitBorderless { restore_maximized: bool },
}

impl FullscreenTransitionState {
    pub fn enter_html(&mut self, currently_maximized: bool) -> FullscreenTransitionAction {
        if self.html_fullscreen {
            return FullscreenTransitionAction::None;
        }
        if !self.f11_fullscreen {
            self.was_maximized_before_fullscreen = currently_maximized;
        }
        self.html_fullscreen = true;
        FullscreenTransitionAction::EnterBorderless
    }

    pub fn exit_html(&mut self) -> FullscreenTransitionAction {
        if !self.html_fullscreen {
            return FullscreenTransitionAction::None;
        }
        self.html_fullscreen = false;
        if self.f11_fullscreen {
            FullscreenTransitionAction::None
        } else {
            let restore_maximized = std::mem::take(&mut self.was_maximized_before_fullscreen);
            FullscreenTransitionAction::ExitBorderless { restore_maximized }
        }
    }

    pub fn toggle(
        &mut self,
        currently_maximized: bool,
        window_fullscreen_active: bool,
    ) -> (bool, FullscreenTransitionAction) {
        if self.f11_fullscreen || self.html_fullscreen || window_fullscreen_active {
            let had_html = self.html_fullscreen;
            self.f11_fullscreen = false;
            self.html_fullscreen = false;
            let restore_maximized = std::mem::take(&mut self.was_maximized_before_fullscreen);
            (
                had_html,
                FullscreenTransitionAction::ExitBorderless { restore_maximized },
            )
        } else {
            self.was_maximized_before_fullscreen = currently_maximized;
            self.f11_fullscreen = true;
            (false, FullscreenTransitionAction::EnterBorderless)
        }
    }
}

impl BrowserEngine {
    #[inline]
    fn fullscreen_state(&self) -> FullscreenTransitionState {
        FullscreenTransitionState {
            html_fullscreen: self.html_fullscreen,
            f11_fullscreen: self.f11_fullscreen,
            was_maximized_before_fullscreen: self.chrome.was_maximized_before_fullscreen,
        }
    }

    #[inline]
    fn apply_fullscreen_state(&mut self, state: FullscreenTransitionState) {
        self.html_fullscreen = state.html_fullscreen;
        self.f11_fullscreen = state.f11_fullscreen;
        self.chrome.was_maximized_before_fullscreen = state.was_maximized_before_fullscreen;
    }

    pub(super) fn enter_borderless_fullscreen(&mut self, window: &Window) {
        crate::window_subclass::prepare_borderless_fullscreen(window);
        if window.fullscreen().is_none() {
            let mon = window
                .current_monitor()
                .or_else(|| window.primary_monitor());
            window.set_fullscreen(Some(Fullscreen::Borderless(mon)));
        }
        crate::window_subclass::sync_borderless_fullscreen_bounds(window);
        self.emit("event:fullscreen-changed", json!({ "fullscreen": true }));
    }

    pub(super) fn exit_borderless_fullscreen(&mut self, window: &Window, restore_maximized: bool) {
        crate::window_subclass::exit_borderless_fullscreen_win32(window, restore_maximized);
        clamp_window_to_monitor(window);
        self.emit("event:fullscreen-changed", json!({ "fullscreen": false }));
    }

    pub(super) fn toggle_fullscreen(&mut self, window: &Window) {
        let mut st = self.fullscreen_state();
        let (exit_html_doc, action) =
            st.toggle(window.is_maximized(), window.fullscreen().is_some());
        self.apply_fullscreen_state(st);
        if exit_html_doc {
            if let Some(active_id) = self.tab_state.active_tab_id.clone() {
                if let Some(wv) = self.tab_state.tab_webviews.get(&active_id) {
                    let _ = wv.evaluate_script(
                        "if (document.fullscreenElement) { document.exitFullscreen().catch(() => {}); }",
                    );
                }
            }
        }
        match action {
            FullscreenTransitionAction::EnterBorderless => self.enter_borderless_fullscreen(window),
            FullscreenTransitionAction::ExitBorderless { restore_maximized } => {
                self.exit_borderless_fullscreen(window, restore_maximized);
            }
            FullscreenTransitionAction::None => {}
        }
        self.layout_webviews(window);
        if !self.html_fullscreen && !self.f11_fullscreen {
            self.apply_cutouts_to_visible(window);
        }
        if !self.overlay_visible && !self.overlay_interactive {
            self.focus_active_tab();
        }
        let win_st = self.window_state(window);
        self.emit("event:window-state-updated", json!(win_st));
    }

    pub fn exit_html_fullscreen_if_active(&mut self, window: &Window) {
        let mut st = self.fullscreen_state();
        let action = st.exit_html();
        if !self.html_fullscreen {
            return;
        }
        self.apply_fullscreen_state(st);
        if let Some(active_id) = self.tab_state.active_tab_id.clone() {
            if let Some(wv) = self.tab_state.tab_webviews.get(&active_id) {
                let _ = wv.evaluate_script(
                    "if (document.fullscreenElement) { document.exitFullscreen().catch(() => {}); }",
                );
            }
        }
        if let FullscreenTransitionAction::ExitBorderless { restore_maximized } = action {
            self.exit_borderless_fullscreen(window, restore_maximized);
        }
        self.layout_webviews(window);
        if !self.f11_fullscreen {
            self.apply_cutouts_to_visible(window);
        }
        let win_st = self.window_state(window);
        self.emit("event:window-state-updated", json!(win_st));
    }

    pub fn on_html_fullscreen_changed(
        &mut self,
        tab_id: String,
        is_fullscreen: bool,
        window: &Window,
    ) {
        if self.tab_state.active_tab_id.as_deref() != Some(&tab_id)
            || self.html_fullscreen == is_fullscreen
        {
            return;
        }
        let mut st = self.fullscreen_state();
        let action = if is_fullscreen {
            st.enter_html(window.is_maximized())
        } else {
            st.exit_html()
        };
        self.apply_fullscreen_state(st);

        if is_fullscreen {
            self.chrome
                .overlay_cutouts
                .retain(|r| r.persistent || r.kind.as_deref() == Some("persistent"));
            self.overlay_interactive = false;
            self.emit("event:dismiss-overlays", json!({ "keepPersistent": true }));
        }
        match action {
            FullscreenTransitionAction::EnterBorderless => self.enter_borderless_fullscreen(window),
            FullscreenTransitionAction::ExitBorderless { restore_maximized } => {
                self.exit_borderless_fullscreen(window, restore_maximized);
            }
            FullscreenTransitionAction::None => {}
        }
        self.layout_webviews(window);
        if !is_fullscreen && !self.f11_fullscreen {
            self.apply_cutouts_to_visible(window);
        }
        if !self.overlay_visible && !self.overlay_interactive {
            let already_focused = is_fullscreen
                && self.chrome.focus_owner.get() == FocusOwner::ContentTab
                && self
                    .tab_state
                    .tab_webviews
                    .get(&tab_id)
                    .is_some_and(webview2_hooks::is_webview_focused);
            if !already_focused {
                self.focus_active_tab();
            }
        }
        let win_st = self.window_state(window);
        self.emit("event:window-state-updated", json!(win_st));
    }

    pub(super) fn is_split_view_visible(&self) -> bool {
        let pane_ids = self.split_pane_tab_ids();
        is_split_visible_for_active_tab(
            self.tab_state.split_view.enabled,
            &pane_ids,
            self.tab_state.active_tab_id.as_deref(),
        )
    }

    pub(super) fn ensure_split_panes_ready(&mut self, pane_ids: &[String], window: &Window) {
        for id in pane_ids {
            let info = self
                .tabs
                .iter()
                .find(|t| &t.id == id)
                .map(|t| (t.is_hibernated || t.is_suspended, t.url.clone()));
            let Some((needs_wake_flag, url)) = info else {
                continue;
            };
            let needs_wake =
                needs_wake_flag || self.tab_state.pending_env_migration_tabs.contains(id);
            if needs_wake {
                self.wake_tab(id, window);
            } else if !url.starts_with(INTERNAL_PROTOCOL)
                && !self.tab_state.tab_webviews.contains_key(id)
            {
                self.ensure_tab_webview(id, &url, window);
            }
        }
    }

    pub(super) fn handle_split_ipc(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        Some(match channel {
            "split:enable" => {
                if self.html_fullscreen {
                    self.exit_html_fullscreen_if_active(window);
                }
                let requested_left = args
                    .first()
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty());
                let left_id = if let Some(req_l) = requested_left {
                    self.tabs
                        .iter()
                        .find(|t| t.id == req_l)
                        .map(|t| t.id.clone())
                } else {
                    self.tab_state
                        .active_tab_id
                        .as_ref()
                        .filter(|id| self.tabs.iter().any(|t| t.id == **id))
                        .cloned()
                };
                let Some(left_id) = left_id else {
                    return Some(Err("Invalid left tab for split view".into()));
                };
                let (left_ws, left_private, fallback_right) =
                    resolve_split_fallback_right_with_history(
                        &self.tabs,
                        Some(&left_id),
                        &self.tab_state.active_workspace_id,
                        &self.tab_state.tab_activation_history,
                    );
                let requested_right = args
                    .get(1)
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .filter(|r| validate_split_pair(&self.tabs, &left_id, r))
                    .map(String::from);
                let right_id = requested_right.or(fallback_right).unwrap_or_else(|| {
                    self.create_tab(
                        None,
                        Some(left_ws),
                        None,
                        false,
                        false,
                        Some(left_private),
                        None,
                        window,
                    )
                    .id
                });
                self.ensure_split_panes_ready(&[left_id.clone(), right_id.clone()], window);
                let active_pane =
                    if self.tab_state.active_tab_id.as_deref() == Some(right_id.as_str()) {
                        "right".into()
                    } else {
                        "left".into()
                    };
                let enabled = validate_split_pair(&self.tabs, &left_id, &right_id);
                let selected_tab_id = if active_pane == "right" {
                    right_id.clone()
                } else {
                    left_id.clone()
                };
                let panes = if enabled {
                    vec![
                        build_pane_slot(&self.tabs, &left_id),
                        build_pane_slot(&self.tabs, &right_id),
                    ]
                } else {
                    Vec::new()
                };
                let active_pane_index = usize::from(active_pane == "right");
                self.tab_state.split_view = SplitViewState {
                    enabled,
                    left_tab_id: Some(left_id),
                    right_tab_id: Some(right_id),
                    active_pane,
                    ratio: self.tab_state.split_view.ratio,
                    layout: SplitLayoutPreset::Cols2,
                    panes,
                    active_pane_index,
                    secondary_ratio: self.tab_state.split_view.secondary_ratio,
                    cross_ratio: self.tab_state.split_view.cross_ratio,
                };
                if enabled {
                    let now = now_millis();
                    super::stamp_outgoing_active_tab(
                        &mut self.tabs,
                        self.tab_state.active_tab_id.as_deref(),
                        &selected_tab_id,
                        now,
                    );
                    self.tab_state.active_tab_id = Some(selected_tab_id.clone());
                    super::record_tab_activation_in_history(
                        &mut self.tab_state.tab_activation_history,
                        &selected_tab_id,
                    );
                    if let Some(t) = self.tabs.iter_mut().find(|t| t.id == selected_tab_id) {
                        t.last_active_at = now;
                    }
                    self.sync_window_title(window);
                    self.sync_telemetry_active();
                    self.emit_tabs_now();
                    self.emit_autofill_state_for_active_tab(false);
                }
                self.layout_webviews(window);
                self.apply_eco_throttle_all();
                self.emit("event:split-view-updated", json!(self.tab_state.split_view));
                Ok(json!(self.tab_state.split_view))
            }
            "split:disable" => {
                self.tab_state.split_view = SplitViewState {
                    enabled: false,
                    left_tab_id: None,
                    right_tab_id: None,
                    active_pane: "left".into(),
                    ratio: self.tab_state.split_view.ratio,
                    ..Default::default()
                };
                self.layout_webviews(window);
                self.apply_eco_throttle_all();
                self.emit("event:split-view-updated", json!(self.tab_state.split_view));
                Ok(json!(self.tab_state.split_view))
            }
            "split:set-ratio" => {
                let r = args.first().and_then(|v| v.as_f64()).unwrap_or(0.5);
                self.tab_state.split_view.ratio = r.clamp(0.2, 0.8);
                self.layout_webviews(window);
                self.emit("event:split-view-updated", json!(self.tab_state.split_view));
                Ok(json!(self.tab_state.split_view))
            }
            "split:swap" => {
                swap_split_panes(
                    &mut self.tab_state.split_view,
                    self.tab_state.active_tab_id.as_deref(),
                );
                self.layout_webviews(window);
                self.apply_eco_throttle_all();
                self.emit("event:split-view-updated", json!(self.tab_state.split_view));
                Ok(json!(self.tab_state.split_view))
            }
            "split:set-active-pane" => {
                let raw = arg_str(args, 0);
                let mut target_idx: Option<usize> = args
                    .first()
                    .and_then(|v| {
                        v.as_u64()
                            .or_else(|| v.get("index").and_then(|i| i.as_u64()))
                    })
                    .map(|u| u as usize)
                    .or_else(|| raw.trim().parse::<usize>().ok());
                if raw == "left" {
                    target_idx = Some(0);
                } else if raw == "right" {
                    target_idx = Some(1);
                }
                if let Some(idx) = target_idx {
                    let pane_ids = self.split_pane_tab_ids();
                    let next_active = pane_ids.get(idx).cloned().or_else(|| {
                        if idx == 0 {
                            self.tab_state.split_view.left_tab_id.clone()
                        } else if idx == 1 {
                            self.tab_state.split_view.right_tab_id.clone()
                        } else {
                            None
                        }
                    });
                    self.tab_state.split_view.active_pane_index = idx;
                    self.tab_state.split_view.active_pane = if idx == 1 {
                        "right".into()
                    } else {
                        "left".into()
                    };
                    let mut focus_is_internal = None;
                    if let Some(id) = next_active {
                        let now = now_millis();
                        super::stamp_outgoing_active_tab(
                            &mut self.tabs,
                            self.tab_state.active_tab_id.as_deref(),
                            &id,
                            now,
                        );
                        self.tab_state.active_tab_id = Some(id.clone());
                        super::record_tab_activation_in_history(
                            &mut self.tab_state.tab_activation_history,
                            &id,
                        );
                        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                            t.last_active_at = now;
                            focus_is_internal = Some(t.url.starts_with(INTERNAL_PROTOCOL));
                        }
                    }
                    if self.tab_state.split_view.enabled {
                        self.ensure_split_panes_ready(&pane_ids, window);
                        self.layout_webviews(window);
                        self.apply_eco_throttle_all();
                        self.sync_telemetry_active();
                    }
                    if focus_is_internal.is_some() {
                        self.sync_window_title(window);
                        self.sync_telemetry_active();
                        self.emit_tabs_now();
                        self.emit_autofill_state_for_active_tab(false);
                    }
                    self.emit("event:split-view-updated", json!(self.tab_state.split_view));
                    if self.tab_state.split_view.enabled {
                        if let Some(is_internal) = focus_is_internal {
                            if !is_internal {
                                self.focus_active_tab();
                            } else {
                                self.focus_chrome_ui();
                            }
                        }
                    }
                }
                Ok(json!(self.tab_state.split_view))
            }
            "split:set-layout" => {
                let raw_layout = args
                    .first()
                    .and_then(|v| v.get("layout").or(Some(v)))
                    .cloned()
                    .unwrap_or(Value::Null);
                let layout: SplitLayoutPreset = match serde_json::from_value(raw_layout) {
                    Ok(l) => l,
                    Err(e) => return Some(Err(format!("Invalid split layout preset: {e}"))),
                };
                self.tab_state.split_view.layout = layout;
                self.layout_webviews(window);
                self.apply_eco_throttle_all();
                self.emit("event:split-view-updated", json!(self.tab_state.split_view));
                Ok(json!(self.tab_state.split_view))
            }
            "split:set-panes" => {
                if self.html_fullscreen {
                    self.exit_html_fullscreen_if_active(window);
                }
                let Some(raw_panes) = args
                    .first()
                    .and_then(|v| v.get("panes").or(Some(v)))
                    .and_then(|v| v.as_array())
                else {
                    return Some(Err("Expected array of pane tab IDs".to_string()));
                };
                let mut pane_ids = Vec::with_capacity(raw_panes.len());
                for item in raw_panes {
                    let tid = item
                        .as_str()
                        .or_else(|| item.get("tabId").and_then(|s| s.as_str()))
                        .or_else(|| item.get("tab_id").and_then(|s| s.as_str()))
                        .map(str::trim)
                        .unwrap_or("");
                    if !tid.is_empty() {
                        pane_ids.push(tid.to_string());
                    }
                }
                if !validate_split_panes(&self.tabs, &pane_ids) {
                    return Some(Err(
                        "Split panes require 2..=4 distinct valid tabs sharing is_private parity"
                            .to_string(),
                    ));
                }
                if let Some(layout_val) = args
                    .first()
                    .and_then(|v| v.get("layout"))
                    .or_else(|| args.get(1))
                {
                    if let Ok(preset) =
                        serde_json::from_value::<SplitLayoutPreset>(layout_val.clone())
                    {
                        self.tab_state.split_view.layout = preset;
                    }
                } else if self.tab_state.split_view.layout.pane_count() != pane_ids.len() {
                    self.tab_state.split_view.layout = match pane_ids.len() {
                        2 => SplitLayoutPreset::Cols2,
                        3 => SplitLayoutPreset::Cols3,
                        _ => SplitLayoutPreset::Grid4,
                    };
                }
                self.ensure_split_panes_ready(&pane_ids, window);
                let explicit_active_idx = args
                    .first()
                    .and_then(|v| {
                        v.get("activePaneIndex")
                            .or_else(|| v.get("active_pane_index"))
                            .and_then(|i| i.as_u64())
                    })
                    .or_else(|| args.get(2).and_then(|i| i.as_u64()))
                    .map(|i| (i as usize).min(pane_ids.len().saturating_sub(1)));
                let slots: Vec<SplitPaneSlot> = pane_ids
                    .iter()
                    .map(|id| build_pane_slot(&self.tabs, id))
                    .collect();
                let active_idx = explicit_active_idx.unwrap_or_else(|| {
                    self.tab_state
                        .active_tab_id
                        .as_deref()
                        .and_then(|aid| pane_ids.iter().position(|p| p == aid))
                        .unwrap_or_else(|| {
                            self.tab_state
                                .split_view
                                .active_pane_index
                                .min(pane_ids.len().saturating_sub(1))
                        })
                });
                let selected_tab_id = pane_ids[active_idx].clone();
                self.tab_state.split_view.enabled = true;
                self.tab_state.split_view.left_tab_id = Some(pane_ids[0].clone());
                self.tab_state.split_view.right_tab_id = Some(pane_ids[1].clone());
                self.tab_state.split_view.panes = slots;
                self.tab_state.split_view.active_pane_index = active_idx;
                self.tab_state.split_view.active_pane = if active_idx == 1 {
                    "right".into()
                } else {
                    "left".into()
                };
                if self.tab_state.active_tab_id.as_deref() != Some(selected_tab_id.as_str()) {
                    let now = now_millis();
                    super::stamp_outgoing_active_tab(
                        &mut self.tabs,
                        self.tab_state.active_tab_id.as_deref(),
                        &selected_tab_id,
                        now,
                    );
                    self.tab_state.active_tab_id = Some(selected_tab_id.clone());
                    super::record_tab_activation_in_history(
                        &mut self.tab_state.tab_activation_history,
                        &selected_tab_id,
                    );
                    if let Some(t) = self.tabs.iter_mut().find(|t| t.id == selected_tab_id) {
                        t.last_active_at = now;
                    }
                    self.sync_window_title(window);
                    self.sync_telemetry_active();
                    self.emit_tabs_now();
                    self.emit_autofill_state_for_active_tab(false);
                }
                self.layout_webviews(window);
                self.apply_eco_throttle_all();
                let is_internal = self
                    .tabs
                    .iter()
                    .find(|t| t.id == selected_tab_id)
                    .is_some_and(|t| t.url.starts_with(INTERNAL_PROTOCOL));
                if is_internal {
                    self.focus_chrome_ui();
                } else {
                    self.focus_active_tab();
                }
                self.emit("event:split-view-updated", json!(self.tab_state.split_view));
                Ok(json!(self.tab_state.split_view))
            }
            "split:set-ratios" => {
                let obj = args.first();
                let ratio = obj
                    .and_then(|v| v.get("ratio").and_then(|x| x.as_f64()))
                    .or_else(|| args.first().and_then(|v| v.as_f64()));
                let secondary = obj
                    .and_then(|v| v.get("secondaryRatio").and_then(|x| x.as_f64()))
                    .or_else(|| args.get(1).and_then(|v| v.as_f64()));
                let cross = obj
                    .and_then(|v| v.get("crossRatio").and_then(|x| x.as_f64()))
                    .or_else(|| args.get(2).and_then(|v| v.as_f64()));
                if let Some(r) = ratio.filter(|v| v.is_finite()) {
                    self.tab_state.split_view.ratio = r.clamp(0.2, 0.8);
                }
                if let Some(r) = secondary.filter(|v| v.is_finite()) {
                    self.tab_state.split_view.secondary_ratio = r.clamp(0.2, 0.8);
                }
                if let Some(r) = cross.filter(|v| v.is_finite()) {
                    self.tab_state.split_view.cross_ratio = r.clamp(0.2, 0.8);
                }
                self.layout_webviews(window);
                self.emit("event:split-view-updated", json!(self.tab_state.split_view));
                Ok(json!(self.tab_state.split_view))
            }
            _ => return None,
        })
    }

    /// Returns ordered active split pane tab IDs (preferring `panes`, falling back to `left`/`right`).
    pub(super) fn split_pane_tab_ids(&self) -> Vec<String> {
        let mut ids = Vec::new();
        for slot in &self.tab_state.split_view.panes {
            if let Some(ref tid) = slot.tab_id {
                if !ids.contains(tid) {
                    ids.push(tid.clone());
                }
            }
        }
        if ids.is_empty() {
            if let Some(ref l) = self.tab_state.split_view.left_tab_id {
                ids.push(l.clone());
            }
            if let Some(ref r) = self.tab_state.split_view.right_tab_id {
                if !ids.contains(r) {
                    ids.push(r.clone());
                }
            }
        }
        ids
    }

    pub(super) fn is_ui_rtl(&self) -> bool {
        matches!(
            self.storage_lock().settings_ref().language.as_str(),
            "ar" | "he" | "fa" | "ur"
        )
    }

    pub(super) fn handle_removed_tabs_in_split(&mut self, removed_ids: &[&str]) {
        if !self.tab_state.split_view.enabled {
            return;
        }
        let ids = self.split_pane_tab_ids();
        if !ids.iter().any(|id| removed_ids.contains(&id.as_str())) {
            return;
        }
        let remaining: Vec<String> = ids
            .into_iter()
            .filter(|id| !removed_ids.contains(&id.as_str()))
            .collect();
        if remaining.len() < 2 {
            self.tab_state.split_view.enabled = false;
            self.tab_state.split_view.left_tab_id = None;
            self.tab_state.split_view.right_tab_id = None;
            self.tab_state.split_view.panes.clear();
            self.tab_state.split_view.active_pane = "left".into();
            self.tab_state.split_view.active_pane_index = 0;
        } else {
            self.tab_state.split_view.left_tab_id = Some(remaining[0].clone());
            self.tab_state.split_view.right_tab_id = Some(remaining[1].clone());
            self.tab_state.split_view.panes = remaining
                .iter()
                .map(|id| build_pane_slot(&self.tabs, id))
                .collect();
            self.tab_state.split_view.active_pane_index = self
                .tab_state
                .split_view
                .active_pane_index
                .min(self.tab_state.split_view.panes.len().saturating_sub(1));
            self.tab_state.split_view.active_pane =
                if self.tab_state.split_view.active_pane_index == 1 {
                    "right".into()
                } else {
                    "left".into()
                };
        }
        self.emit("event:split-view-updated", json!(self.tab_state.split_view));
    }

    /// Preserves valid cross-workspace splits during `workspace:switch`, tearing down
    /// only if a pane tab is missing or `is_private` parity mismatches.
    pub(super) fn validate_split_during_workspace_switch(&mut self) {
        if !self.tab_state.split_view.enabled {
            return;
        }
        let pane_ids = self.split_pane_tab_ids();
        if validate_split_panes(&self.tabs, &pane_ids) {
            return;
        }
        self.tab_state.split_view.enabled = false;
        self.tab_state.split_view.left_tab_id = None;
        self.tab_state.split_view.right_tab_id = None;
        self.tab_state.split_view.panes.clear();
        self.tab_state.split_view.active_pane = "left".into();
        self.tab_state.split_view.active_pane_index = 0;
        self.emit("event:split-view-updated", json!(self.tab_state.split_view));
    }
}

#[cfg(test)]
mod fullscreen_tests {
    use super::{FullscreenTransitionAction, FullscreenTransitionState};

    #[test]
    fn maximized_to_html_fullscreen_to_exit_restores_maximized() {
        let mut st = FullscreenTransitionState::default();
        assert_eq!(
            st.enter_html(true),
            FullscreenTransitionAction::EnterBorderless
        );
        assert!(st.html_fullscreen);
        assert!(!st.f11_fullscreen);
        assert!(st.was_maximized_before_fullscreen);

        assert_eq!(
            st.exit_html(),
            FullscreenTransitionAction::ExitBorderless {
                restore_maximized: true
            }
        );
        assert!(!st.html_fullscreen);
        assert!(!st.was_maximized_before_fullscreen);
    }

    #[test]
    fn maximized_to_f11_to_html_fs_to_exit_html_to_exit_f11_preserves_maximized() {
        let mut st = FullscreenTransitionState::default();

        // 1. Maximized -> F11
        let (exit_doc, action) = st.toggle(true, false);
        assert!(!exit_doc);
        assert_eq!(action, FullscreenTransitionAction::EnterBorderless);
        assert!(st.f11_fullscreen);
        assert!(st.was_maximized_before_fullscreen);

        // 2. F11 (where Win32 stripped WS_MAXIMIZE so currently_maximized == false) -> HTML5 fullscreen
        // MUST NOT overwrite was_maximized_before_fullscreen!
        assert_eq!(
            st.enter_html(false),
            FullscreenTransitionAction::EnterBorderless
        );
        assert!(st.html_fullscreen);
        assert!(st.f11_fullscreen);
        assert!(st.was_maximized_before_fullscreen);

        // 3. Exit HTML5 fullscreen while F11 is still active -> stays borderless fullscreen
        assert_eq!(st.exit_html(), FullscreenTransitionAction::None);
        assert!(!st.html_fullscreen);
        assert!(st.f11_fullscreen);
        assert!(st.was_maximized_before_fullscreen);

        // 4. Exit F11 -> restores maximized
        let (exit_doc2, action2) = st.toggle(false, true);
        assert!(!exit_doc2);
        assert_eq!(
            action2,
            FullscreenTransitionAction::ExitBorderless {
                restore_maximized: true
            }
        );
        assert!(!st.f11_fullscreen);
        assert!(!st.html_fullscreen);
        assert!(!st.was_maximized_before_fullscreen);
    }

    #[test]
    fn toggle_from_combined_f11_and_html_fullscreen_exits_once() {
        let mut st = FullscreenTransitionState {
            html_fullscreen: true,
            f11_fullscreen: true,
            was_maximized_before_fullscreen: true,
        };
        let (exit_doc, action) = st.toggle(false, true);
        assert!(exit_doc);
        assert_eq!(
            action,
            FullscreenTransitionAction::ExitBorderless {
                restore_maximized: true
            }
        );
        assert!(!st.html_fullscreen);
        assert!(!st.f11_fullscreen);
        assert!(!st.was_maximized_before_fullscreen);
    }

    #[test]
    fn unmaximized_window_does_not_restore_maximized_on_exit() {
        let mut st = FullscreenTransitionState::default();
        assert_eq!(
            st.enter_html(false),
            FullscreenTransitionAction::EnterBorderless
        );
        assert_eq!(
            st.exit_html(),
            FullscreenTransitionAction::ExitBorderless {
                restore_maximized: false
            }
        );
    }

    #[test]
    fn validate_split_panes_allows_cross_workspace_and_rejects_mixed_privacy() {
        use super::{restore_validated_split_view, validate_split_panes};
        use aether_core::models::{SplitLayoutPreset, SplitPaneSlot, SplitViewState, Tab};

        let make_tab = |id: &str, ws: &str, is_private: bool| Tab {
            id: id.into(),
            url: "https://example.com".into(),
            title: id.into(),
            favicon: String::new(),
            can_go_back: false,
            can_go_forward: false,
            is_loading: false,
            is_pinned: false,
            is_hibernated: false,
            is_audible: false,
            is_muted: false,
            is_private,
            group_id: None,
            workspace_id: ws.into(),
            memory_kb: 0,
            cpu_percent: 0.0,
            last_active_at: 1,
            zoom_factor: 1.0,
            scroll_y: None,
            blocked_count: None,
            parent_tab_id: None,
            island_id: None,
            is_suspended: false,
            media_paused: false,
            is_pip: false,
            thumbnail_url: None,
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: 1,
        };

        let tabs = vec![
            make_tab("t1", "ws-a", false),
            make_tab("t2", "ws-b", false),
            make_tab("t3", "ws-c", false),
            make_tab("t4", "ws-d", false),
            make_tab("t5", "ws-e", false),
            make_tab("tp", "ws-a", true),
        ];

        assert!(validate_split_panes(
            &tabs,
            &["t1".into(), "t2".into(), "t3".into(), "t4".into()]
        ));
        assert!(!validate_split_panes(
            &tabs,
            &[
                "t1".into(),
                "t2".into(),
                "t3".into(),
                "t4".into(),
                "t5".into()
            ]
        ));
        assert!(!validate_split_panes(&tabs, &["t1".into(), "tp".into()]));

        let restored = restore_validated_split_view(
            &SplitViewState {
                enabled: true,
                left_tab_id: Some("t1".into()),
                right_tab_id: Some("t2".into()),
                active_pane: "left".into(),
                ratio: 0.6,
                layout: SplitLayoutPreset::Grid4,
                panes: vec![
                    SplitPaneSlot {
                        tab_id: Some("t1".into()),
                        workspace_id: Some("ws-a".into()),
                    },
                    SplitPaneSlot {
                        tab_id: Some("t2".into()),
                        workspace_id: Some("ws-b".into()),
                    },
                    SplitPaneSlot {
                        tab_id: Some("t3".into()),
                        workspace_id: Some("ws-c".into()),
                    },
                    SplitPaneSlot {
                        tab_id: Some("t4".into()),
                        workspace_id: Some("ws-d".into()),
                    },
                ],
                active_pane_index: 2,
                secondary_ratio: 0.4,
                cross_ratio: 0.7,
            },
            &tabs,
        );
        assert!(restored.enabled);
        assert_eq!(restored.layout, SplitLayoutPreset::Grid4);
        assert_eq!(restored.panes.len(), 4);
        assert_eq!(restored.active_pane_index, 2);
    }

    #[test]
    fn resolve_split_fallback_prefers_mru_or_neighbor_and_visibility_gates_on_active_tab() {
        use super::{is_split_visible_for_active_tab, resolve_split_fallback_right_with_history};
        use aether_core::models::Tab;

        let make_tab = |id: &str, last_active_at: u64| Tab {
            id: id.into(),
            url: "https://example.com".into(),
            title: id.into(),
            favicon: String::new(),
            can_go_back: false,
            can_go_forward: false,
            is_loading: false,
            is_pinned: false,
            is_hibernated: false,
            is_audible: false,
            is_muted: false,
            is_private: false,
            group_id: None,
            workspace_id: "ws-default".into(),
            memory_kb: 0,
            cpu_percent: 0.0,
            last_active_at,
            zoom_factor: 1.0,
            scroll_y: None,
            blocked_count: None,
            parent_tab_id: None,
            island_id: None,
            is_suspended: false,
            media_paused: false,
            is_pip: false,
            thumbnail_url: None,
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: last_active_at,
        };

        let tabs = vec![
            make_tab("t1", 10),
            make_tab("t2", 20),
            make_tab("t3", 30),
            make_tab("t4", 40),
        ];

        // Prefers most-recent activation history (t3) rather than blind index 0 (t1).
        let history = vec!["t1".into(), "t3".into(), "t2".into()];
        let (_, _, picked) =
            resolve_split_fallback_right_with_history(&tabs, Some("t2"), "ws-default", &history);
        assert_eq!(picked.as_deref(), Some("t3"));

        // With empty history and zero timestamps, prefers immediate right neighbor (t3), then left (t1).
        let flat_tabs = vec![make_tab("t1", 0), make_tab("t2", 0), make_tab("t3", 0)];
        let (_, _, neighbor_right) =
            resolve_split_fallback_right_with_history(&flat_tabs, Some("t2"), "ws-default", &[]);
        assert_eq!(neighbor_right.as_deref(), Some("t3"));
        let (_, _, neighbor_left) =
            resolve_split_fallback_right_with_history(&flat_tabs, Some("t3"), "ws-default", &[]);
        assert_eq!(neighbor_left.as_deref(), Some("t2"));

        // Single tab returns None so caller creates a clean New Tab.
        let single = vec![make_tab("only", 1)];
        let (_, _, none_pick) =
            resolve_split_fallback_right_with_history(&single, Some("only"), "ws-default", &[]);
        assert_eq!(none_pick, None);

        // Visibility requires active tab to be inside the split pane list.
        let panes = vec!["t1".into(), "t2".into()];
        assert!(is_split_visible_for_active_tab(true, &panes, Some("t1")));
        assert!(is_split_visible_for_active_tab(true, &panes, Some("t2")));
        assert!(!is_split_visible_for_active_tab(true, &panes, Some("t3")));
        assert!(!is_split_visible_for_active_tab(false, &panes, Some("t1")));
    }
}
