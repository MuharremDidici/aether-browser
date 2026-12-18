//! Borderless / HTML fullscreen transitions and Split View IPC / pane management.

use super::{arg_str, clamp_window_to_monitor, BrowserEngine, FocusOwner};
use crate::webview2_hooks;
use aether_core::models::{now_millis, SplitViewState, Tab, Workspace, INTERNAL_PROTOCOL};
use serde_json::{json, Value};
use tao::window::{Fullscreen, Window};

/// Validates that `left_id` and `right_id` are distinct tabs in `tabs` belonging to
/// the same workspace and matching `is_private` isolation parity.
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
    left.workspace_id == right.workspace_id && left.is_private == right.is_private
}

/// Returns true iff Split View is enabled with two distinct panes and `active_tab_id`
/// matches one of those panes. Switching to a third tab preserves the split pairing
/// while hiding the split layout.
pub fn is_split_view_showing(split_view: &SplitViewState, active_tab_id: Option<&str>) -> bool {
    if !split_view.enabled {
        return false;
    }
    let (Some(active_id), Some(left), Some(right)) = (
        active_tab_id,
        split_view.left_tab_id.as_deref(),
        split_view.right_tab_id.as_deref(),
    ) else {
        return false;
    };
    left != right && (active_id == left || active_id == right)
}

/// Assigns or swaps an eligible open tab into `pane` (`"left"` or `"right"`),
/// focusing that pane and leaving `split_view` untouched on error.
pub fn assign_split_pane_tab(
    split_view: &mut SplitViewState,
    tabs: &[Tab],
    pane: &str,
    tab_id: &str,
) -> Result<String, String> {
    if !split_view.enabled {
        return Err("Split view is not enabled".into());
    }
    if pane != "left" && pane != "right" {
        return Err("Invalid split pane".into());
    }
    if !tabs.iter().any(|t| t.id == tab_id) {
        return Err("Tab not found".into());
    }
    let (Some(left_id), Some(right_id)) = (
        split_view.left_tab_id.as_deref(),
        split_view.right_tab_id.as_deref(),
    ) else {
        return Err("Split view panes are incomplete".into());
    };
    let (same_id, opposite_id) = if pane == "left" {
        (left_id, right_id)
    } else {
        (right_id, left_id)
    };
    if same_id == tab_id {
        split_view.active_pane = pane.into();
        return Ok(tab_id.to_string());
    }
    if opposite_id == tab_id {
        std::mem::swap(&mut split_view.left_tab_id, &mut split_view.right_tab_id);
        split_view.active_pane = pane.into();
        return Ok(tab_id.to_string());
    }
    let (candidate_left, candidate_right) = if pane == "left" {
        (tab_id, right_id)
    } else {
        (left_id, tab_id)
    };
    if !validate_split_pair(tabs, candidate_left, candidate_right) {
        return Err("Tab cannot be paired with the other split pane".into());
    }
    if pane == "left" {
        split_view.left_tab_id = Some(tab_id.to_string());
    } else {
        split_view.right_tab_id = Some(tab_id.to_string());
    }
    split_view.active_pane = pane.into();
    Ok(tab_id.to_string())
}

/// Swaps `left_tab_id` and `right_tab_id` while keeping `active_pane` synchronized with
/// `active_tab_id` (or flipping `"left"` <-> `"right"` when `active_tab_id` is absent).
pub fn swap_split_panes(split_view: &mut SplitViewState, active_tab_id: Option<&str>) {
    std::mem::swap(&mut split_view.left_tab_id, &mut split_view.right_tab_id);
    if let Some(active_id) = active_tab_id {
        if split_view.left_tab_id.as_deref() == Some(active_id) {
            split_view.active_pane = "left".into();
            return;
        }
        if split_view.right_tab_id.as_deref() == Some(active_id) {
            split_view.active_pane = "right".into();
            return;
        }
    }
    split_view.active_pane = if split_view.active_pane == "right" {
        "left".into()
    } else {
        "right".into()
    };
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
        };
    }
    let (Some(left_id), Some(right_id)) = (&saved.left_tab_id, &saved.right_tab_id) else {
        return SplitViewState {
            enabled: false,
            left_tab_id: None,
            right_tab_id: None,
            active_pane: "left".into(),
            ratio,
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
        };
    }
    let active_pane = if saved.active_pane == "right" {
        "right".into()
    } else {
        "left".into()
    };
    SplitViewState {
        enabled: true,
        left_tab_id: Some(left_id.clone()),
        right_tab_id: Some(right_id.clone()),
        active_pane,
        ratio,
    }
}

/// Resolves `(left_workspace_id, left_is_private, fallback_right_tab_id)` for `split:enable`,
/// excluding `left_id` itself so a tab can never split against itself.
pub fn resolve_split_fallback_right(
    tabs: &[Tab],
    _workspaces: &[Workspace],
    left_id: Option<&str>,
    active_workspace_id: &str,
) -> (String, bool, Option<String>) {
    let left_tab = left_id.and_then(|lid| tabs.iter().find(|t| t.id == lid));
    let left_ws = left_tab
        .map(|t| t.workspace_id.clone())
        .unwrap_or_else(|| active_workspace_id.to_string());
    let left_private = left_tab.map(|t| t.is_private).unwrap_or(false);
    let fallback_right = tabs
        .iter()
        .find(|t| {
            Some(t.id.as_str()) != left_id
                && t.workspace_id == left_ws
                && t.is_private == left_private
        })
        .map(|t| t.id.clone());
    (left_ws, left_private, fallback_right)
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

    pub(super) fn is_split_view_showing(&self) -> bool {
        is_split_view_showing(
            &self.tab_state.split_view,
            self.tab_state.active_tab_id.as_deref(),
        )
    }

    pub(super) fn ensure_split_pane_tab_ready(&mut self, tab_id: &str, window: &Window) {
        let Some((needs_wake, url)) = self.tabs.iter().find(|t| t.id == tab_id).map(|t| {
            (
                t.is_hibernated
                    || t.is_suspended
                    || self.tab_state.pending_env_migration_tabs.contains(tab_id),
                t.url.clone(),
            )
        }) else {
            return;
        };
        if needs_wake {
            self.wake_tab(tab_id, window);
        } else if !url.starts_with(INTERNAL_PROTOCOL)
            && !self.tab_state.tab_webviews.contains_key(tab_id)
        {
            self.ensure_tab_webview(tab_id, &url, window);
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
                let (left_ws, left_private, fallback_right) = resolve_split_fallback_right(
                    &self.tabs,
                    &self.tab_state.workspaces,
                    Some(&left_id),
                    &self.tab_state.active_workspace_id,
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
                for id in [&left_id, &right_id] {
                    self.ensure_split_pane_tab_ready(id, window);
                }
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
                self.tab_state.split_view = SplitViewState {
                    enabled,
                    left_tab_id: Some(left_id),
                    right_tab_id: Some(right_id),
                    active_pane,
                    ratio: self.tab_state.split_view.ratio,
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
            "split:set-pane-tab" => {
                let pane = arg_str(args, 0);
                let tab_id = arg_str(args, 1);
                let selected_id = match assign_split_pane_tab(
                    &mut self.tab_state.split_view,
                    &self.tabs,
                    &pane,
                    &tab_id,
                ) {
                    Ok(id) => id,
                    Err(err) => return Some(Err(err)),
                };
                if self.html_fullscreen {
                    self.exit_html_fullscreen_if_active(window);
                }
                let now = now_millis();
                super::stamp_outgoing_active_tab(
                    &mut self.tabs,
                    self.tab_state.active_tab_id.as_deref(),
                    &selected_id,
                    now,
                );
                self.tab_state.active_tab_id = Some(selected_id.clone());
                let is_internal =
                    if let Some(t) = self.tabs.iter_mut().find(|t| t.id == selected_id) {
                        t.last_active_at = now;
                        t.url.starts_with(INTERNAL_PROTOCOL)
                    } else {
                        false
                    };
                for id in [
                    self.tab_state.split_view.left_tab_id.clone(),
                    self.tab_state.split_view.right_tab_id.clone(),
                ]
                .into_iter()
                .flatten()
                {
                    self.ensure_split_pane_tab_ready(&id, window);
                }
                self.layout_webviews(window);
                self.apply_eco_throttle_all();
                self.sync_window_title(window);
                self.sync_telemetry_active();
                self.emit_tabs_now();
                self.emit_autofill_state_for_active_tab(false);
                self.emit("event:split-view-updated", json!(self.tab_state.split_view));
                self.persist_session();
                if !is_internal {
                    self.focus_active_tab();
                } else {
                    self.focus_chrome_ui();
                }
                Ok(json!(self.tab_state.split_view))
            }
            "split:set-active-pane" => {
                let pane = arg_str(args, 0);
                if pane == "left" || pane == "right" {
                    self.tab_state.split_view.active_pane = pane.clone();
                    let next_active = if pane == "left" {
                        self.tab_state.split_view.left_tab_id.clone()
                    } else {
                        self.tab_state.split_view.right_tab_id.clone()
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
                        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                            t.last_active_at = now;
                            focus_is_internal = Some(t.url.starts_with(INTERNAL_PROTOCOL));
                        }
                    }
                    if self.tab_state.split_view.enabled {
                        for id in [
                            self.tab_state.split_view.left_tab_id.clone(),
                            self.tab_state.split_view.right_tab_id.clone(),
                        ]
                        .into_iter()
                        .flatten()
                        {
                            self.ensure_split_pane_tab_ready(&id, window);
                        }
                        self.layout_webviews(window);
                        self.apply_eco_throttle_all();
                        self.sync_telemetry_active();
                    }
                    if focus_is_internal.is_some() {
                        self.sync_window_title(window);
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
            _ => return None,
        })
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
}
