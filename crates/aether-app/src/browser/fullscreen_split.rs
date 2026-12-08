//! Borderless / HTML fullscreen transitions and Split View IPC / pane management.

use super::{arg_str, clamp_window_to_monitor, BrowserEngine};
use aether_core::models::{now_millis, SplitViewState, Tab, Workspace};
use serde_json::{json, Value};
use tao::window::{Fullscreen, Window};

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

impl BrowserEngine {
    pub(super) fn enter_borderless_fullscreen(&mut self, window: &Window) {
        crate::window_subclass::set_window_fullscreen_flag(window, true);
        if window.fullscreen().is_none() {
            let mon = window.current_monitor().or_else(|| window.primary_monitor());
            window.set_fullscreen(Some(Fullscreen::Borderless(mon)));
        }
        crate::window_subclass::sync_borderless_fullscreen_bounds(window);
        self.emit("event:fullscreen-changed", json!({ "fullscreen": true }));
    }

    pub(super) fn exit_borderless_fullscreen(&mut self, window: &Window) {
        crate::window_subclass::set_window_fullscreen_flag(window, false);
        if window.fullscreen().is_some() {
            window.set_fullscreen(None);
        }
        crate::window_subclass::refresh_window_frame_after_fullscreen_exit(window);
        clamp_window_to_monitor(window);
        self.emit("event:fullscreen-changed", json!({ "fullscreen": false }));
    }

    pub fn exit_html_fullscreen_if_active(&mut self, window: &Window) {
        if !self.html_fullscreen {
            return;
        }
        self.html_fullscreen = false;
        if let Some(active_id) = self.active_tab_id.clone() {
            if let Some(wv) = self.tab_webviews.get(&active_id) {
                let _ = wv.evaluate_script(
                    "if (document.fullscreenElement) { document.exitFullscreen().catch(() => {}); }",
                );
            }
        }
        if !self.f11_fullscreen {
            self.exit_borderless_fullscreen(window);
        }
        self.layout_webviews(window);
        let st = self.window_state(window);
        self.emit("event:window-state-updated", json!(st));
    }

    pub fn on_html_fullscreen_changed(
        &mut self,
        tab_id: String,
        is_fullscreen: bool,
        window: &Window,
    ) {
        if self.active_tab_id.as_deref() != Some(&tab_id) || self.html_fullscreen == is_fullscreen {
            return;
        }
        self.html_fullscreen = is_fullscreen;
        if is_fullscreen {
            self.overlay_cutouts
                .retain(|r| r.persistent || r.kind.as_deref() == Some("persistent"));
            self.overlay_interactive = false;
            self.emit("event:dismiss-overlays", json!({ "keepPersistent": true }));
            self.enter_borderless_fullscreen(window);
        } else if !self.f11_fullscreen {
            self.exit_borderless_fullscreen(window);
        }
        self.layout_webviews(window);
        if !is_fullscreen {
            self.apply_cutouts_to_visible(window);
        }
        if !self.overlay_visible && !self.overlay_interactive {
            self.focus_active_tab();
        }
        let st = self.window_state(window);
        self.emit("event:window-state-updated", json!(st));
    }

    pub(super) fn handle_split_ipc(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        Some(match channel {
            "split:enable" => {
                let left = args
                    .first()
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.active_tab_id.clone());
                let (left_ws, left_private, fallback_right) = resolve_split_fallback_right(
                    &self.tabs,
                    &self.workspaces,
                    left.as_deref(),
                    &self.active_workspace_id,
                );
                let requested_right = args
                    .get(1)
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .filter(|r| Some(r.as_str()) != left.as_deref());
                let right = requested_right.or(fallback_right).or_else(|| {
                    Some(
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
                        .id,
                    )
                });
                for id in left.iter().chain(right.iter()) {
                    let needs_wake = self
                        .tabs
                        .iter()
                        .find(|t| t.id == *id)
                        .map(|t| t.is_hibernated || t.is_suspended)
                        .unwrap_or(false);
                    if needs_wake {
                        self.wake_tab(id, window);
                    }
                }
                self.split_view = SplitViewState {
                    enabled: left.is_some() && right.is_some() && left != right,
                    left_tab_id: left,
                    right_tab_id: right,
                    active_pane: "left".into(),
                    ratio: self.split_view.ratio,
                };
                self.layout_webviews(window);
                self.apply_eco_throttle_all();
                self.emit("event:split-view-updated", json!(self.split_view));
                Ok(json!(self.split_view))
            }
            "split:disable" => {
                self.split_view = SplitViewState {
                    enabled: false,
                    left_tab_id: None,
                    right_tab_id: None,
                    active_pane: "left".into(),
                    ratio: self.split_view.ratio,
                };
                self.layout_webviews(window);
                self.apply_eco_throttle_all();
                self.emit("event:split-view-updated", json!(self.split_view));
                Ok(json!(self.split_view))
            }
            "split:set-ratio" => {
                let r = args.first().and_then(|v| v.as_f64()).unwrap_or(0.5);
                self.split_view.ratio = r.clamp(0.2, 0.8);
                self.layout_webviews(window);
                self.emit("event:split-view-updated", json!(self.split_view));
                Ok(json!(self.split_view))
            }
            "split:swap" => {
                std::mem::swap(
                    &mut self.split_view.left_tab_id,
                    &mut self.split_view.right_tab_id,
                );
                self.layout_webviews(window);
                self.apply_eco_throttle_all();
                self.emit("event:split-view-updated", json!(self.split_view));
                Ok(json!(self.split_view))
            }
            "split:set-active-pane" => {
                let pane = arg_str(args, 0);
                if pane == "left" || pane == "right" {
                    self.split_view.active_pane = pane.clone();
                    let next_active = if pane == "left" {
                        self.split_view.left_tab_id.clone()
                    } else {
                        self.split_view.right_tab_id.clone()
                    };
                    if let Some(id) = next_active {
                        let now = now_millis();
                        super::stamp_outgoing_active_tab(
                            &mut self.tabs,
                            self.active_tab_id.as_deref(),
                            &id,
                            now,
                        );
                        self.active_tab_id = Some(id.clone());
                        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                            t.last_active_at = now;
                        }
                        self.sync_window_title(window);
                        self.emit_tabs_now();
                        self.emit_autofill_state_for_active_tab(false);
                    }
                    self.emit("event:split-view-updated", json!(self.split_view));
                }
                Ok(json!(self.split_view))
            }
            _ => return None,
        })
    }
}
