//! `BrowserEngine` Split View IPC handlers and workspace/tab lifecycle coordination.

use super::super::{
    arg_str, record_tab_activation_in_history, stamp_outgoing_active_tab, BrowserEngine,
};
use super::split_logic::{
    build_pane_slot, is_split_visible_for_active_tab, resolve_split_fallback_right_with_history,
    swap_split_panes, validate_split_pair, validate_split_panes,
};
use aether_core::models::{
    now_millis, SplitLayoutPreset, SplitPaneSlot, SplitViewState, INTERNAL_PROTOCOL,
};
use serde_json::{json, Value};
use tao::window::Window;

impl BrowserEngine {
    pub(in crate::browser) fn is_split_view_visible(&self) -> bool {
        let pane_ids = self.split_pane_tab_ids();
        is_split_visible_for_active_tab(
            self.tab_state.split_view.enabled,
            &pane_ids,
            self.tab_state.active_tab_id.as_deref(),
        )
    }

    pub(in crate::browser) fn ensure_split_panes_ready(
        &mut self,
        pane_ids: &[String],
        window: &Window,
    ) {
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

    pub(in crate::browser) fn handle_split_ipc(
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
                    stamp_outgoing_active_tab(
                        &mut self.tabs,
                        self.tab_state.active_tab_id.as_deref(),
                        &selected_tab_id,
                        now,
                    );
                    self.tab_state.active_tab_id = Some(selected_tab_id.clone());
                    record_tab_activation_in_history(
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
                self.persist_session();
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
                self.persist_session();
                Ok(json!(self.tab_state.split_view))
            }
            "split:set-ratio" => {
                let r = args
                    .first()
                    .and_then(|v| v.as_f64())
                    .filter(|v| v.is_finite())
                    .unwrap_or(0.5);
                self.tab_state.split_view.ratio = r.clamp(0.2, 0.8);
                self.layout_webviews(window);
                self.emit("event:split-view-updated", json!(self.tab_state.split_view));
                self.persist_session();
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
                self.persist_session();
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
                        stamp_outgoing_active_tab(
                            &mut self.tabs,
                            self.tab_state.active_tab_id.as_deref(),
                            &id,
                            now,
                        );
                        self.tab_state.active_tab_id = Some(id.clone());
                        record_tab_activation_in_history(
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
                    self.persist_session();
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
                self.persist_session();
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
                    stamp_outgoing_active_tab(
                        &mut self.tabs,
                        self.tab_state.active_tab_id.as_deref(),
                        &selected_tab_id,
                        now,
                    );
                    self.tab_state.active_tab_id = Some(selected_tab_id.clone());
                    record_tab_activation_in_history(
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
                self.persist_session();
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
                self.persist_session();
                Ok(json!(self.tab_state.split_view))
            }
            _ => return None,
        })
    }

    /// Returns ordered active split pane tab IDs (preferring `panes`, falling back to `left`/`right`).
    pub(in crate::browser) fn split_pane_tab_ids(&self) -> Vec<String> {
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

    pub(in crate::browser) fn is_ui_rtl(&self) -> bool {
        matches!(
            self.storage_lock().settings_ref().language.as_str(),
            "ar" | "he" | "fa" | "ur"
        )
    }

    pub(in crate::browser) fn handle_removed_tabs_in_split(&mut self, removed_ids: &[&str]) {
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
        self.persist_session();
    }

    /// Preserves valid cross-workspace splits during `workspace:switch`, tearing down
    /// only if a pane tab is missing or `is_private` parity mismatches.
    pub(in crate::browser) fn validate_split_during_workspace_switch(&mut self) {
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
        self.persist_session();
    }
}
