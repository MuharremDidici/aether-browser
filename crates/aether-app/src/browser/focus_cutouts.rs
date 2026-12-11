//! Focus owner tracking (`ChromeUi | ContentTab`) and dismissible vs persistent cutout preservation.

use super::BrowserEngine;
use crate::webview2_hooks;
use aether_core::layout::{compute_single_bounds, compute_split_bounds};
use aether_core::models::{now_millis, INTERNAL_PROTOCOL};
use serde_json::json;
use tao::window::Window;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusOwner {
    #[default]
    ChromeUi,
    ContentTab,
}

/// Returns an empty slice when HTML5 fullscreen is active so no floating toast, status pill,
/// or popover carves a transparent cutout hole over a fullscreen video.
pub(super) fn effective_cutouts_for_mode(
    html_fullscreen: bool,
    cutouts: &[webview2_hooks::OverlayCutoutRect],
) -> &[webview2_hooks::OverlayCutoutRect] {
    if html_fullscreen {
        &[]
    } else {
        cutouts
    }
}

impl BrowserEngine {
    pub fn focus_chrome_ui(&self) {
        self.focus_owner.set(FocusOwner::ChromeUi);
        if let Some(ref wv) = self.chrome_webview {
            webview2_hooks::focus_webview(wv);
        }
    }

    pub fn focus_active_tab(&self) {
        if self.overlay_visible || self.overlay_interactive {
            return;
        }
        if let Some(ref active_id) = self.active_tab_id {
            if self.is_live_web_tab(active_id) {
                if let Some(wv) = self.tab_webviews.get(active_id) {
                    self.focus_owner.set(FocusOwner::ContentTab);
                    webview2_hooks::focus_webview(wv);
                }
            }
        }
    }

    pub fn on_chrome_webview_focused(&self) {
        self.focus_owner.set(FocusOwner::ChromeUi);
    }

    pub fn on_window_focused(&self) {
        if self.overlay_visible
            || self.overlay_interactive
            || self.focus_owner.get() == FocusOwner::ChromeUi
        {
            self.focus_chrome_ui();
            return;
        }
        let is_web_tab = self
            .active_tab_id
            .as_deref()
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .map(|t| !t.url.starts_with(INTERNAL_PROTOCOL) && !t.is_hibernated)
            .unwrap_or(false);
        if is_web_tab {
            self.focus_active_tab();
        } else {
            self.focus_chrome_ui();
        }
    }

    pub(super) fn is_live_web_tab(&self, tab_id: &str) -> bool {
        self.tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| !t.is_hibernated && !t.url.starts_with(INTERNAL_PROTOCOL))
            .unwrap_or(false)
    }

    fn apply_cutout_to_tab(&self, tab_id: &str, x: f64, y: f64, w: f64, h: f64, scale: f64) {
        if !self.is_live_web_tab(tab_id) {
            return;
        }
        let is_fullscreen = self.html_fullscreen || self.f11_fullscreen;
        let effective_radius = if is_fullscreen {
            0
        } else {
            self.viewport_corner_radius
        };
        let cutouts = effective_cutouts_for_mode(is_fullscreen, &self.overlay_cutouts);
        if let Some(wv) = self.tab_webviews.get(tab_id) {
            webview2_hooks::apply_webview_cutouts(
                wv,
                x,
                y,
                w,
                h,
                scale,
                cutouts,
                effective_radius,
            );
        }
    }

    pub(super) fn apply_cutouts_to_visible(&self, window: &Window) {
        if self.overlay_visible {
            return;
        }
        let raw_scale = window.scale_factor();
        let scale = if raw_scale.is_finite() && raw_scale > 0.0 {
            raw_scale
        } else {
            1.0
        };
        if self.html_fullscreen || self.f11_fullscreen {
            if let Some(active_id) = self.active_tab_id.as_deref() {
                let (phys_w, phys_h) = crate::window_subclass::get_fullscreen_monitor_size(window)
                    .unwrap_or_else(|| {
                        let phys = window.inner_size();
                        (phys.width.max(1), phys.height.max(1))
                    });
                self.apply_cutout_to_tab(
                    active_id,
                    0.0,
                    0.0,
                    (phys_w.max(1) as f64) / scale,
                    (phys_h.max(1) as f64) / scale,
                    scale,
                );
            }
            return;
        }

        let size = window.inner_size().to_logical::<i32>(scale);
        if self.split_view.enabled && !self.f11_fullscreen && !self.html_fullscreen {
            let split =
                compute_split_bounds(size.width, size.height, self.insets, self.split_view.ratio, 6);
            for (opt_id, rect) in [
                (&self.split_view.left_tab_id, split.left),
                (&self.split_view.right_tab_id, split.right),
            ] {
                if let Some(id) = opt_id.as_deref() {
                    self.apply_cutout_to_tab(
                        id,
                        rect.x as f64,
                        rect.y as f64,
                        rect.width as f64,
                        rect.height as f64,
                        scale,
                    );
                }
            }
        } else if let Some(active_id) = self.active_tab_id.as_deref() {
            let rect = compute_single_bounds(size.width, size.height, self.insets);
            self.apply_cutout_to_tab(
                active_id,
                rect.x as f64,
                rect.y as f64,
                rect.width as f64,
                rect.height as f64,
                scale,
            );
        }
    }

    pub fn on_tab_webview_focused(&mut self, tab_id: String, window: &Window) {
        self.focus_owner.set(FocusOwner::ContentTab);
        // Only dismiss transient popovers/menus — preserve persistent banners/toasts so active
        // PermissionPromptBanner / UpdateBanner / ToastContainer cutouts are never wiped.
        let prev_len = self.overlay_cutouts.len();
        self.overlay_cutouts
            .retain(|r| r.persistent || r.kind.as_deref() == Some("persistent"));
        let cleared_dismissible = self.overlay_cutouts.len() != prev_len;
        if self.overlay_interactive || cleared_dismissible {
            // Always release interactive focus lock when the user focuses the web page;
            // any remaining persistent banners/toasts keep their cutout holes without trapping focus.
            self.overlay_interactive = false;
            self.apply_cutouts_to_visible(window);
            self.emit("event:dismiss-overlays", json!({ "keepPersistent": true }));
        }
        if self.split_view.enabled && !self.f11_fullscreen && !self.html_fullscreen {
            let new_pane = if self.split_view.left_tab_id.as_deref() == Some(&tab_id) {
                Some("left")
            } else if self.split_view.right_tab_id.as_deref() == Some(&tab_id) {
                Some("right")
            } else {
                None
            };
            if let Some(pane) = new_pane {
                if self.split_view.active_pane != pane
                    || self.active_tab_id.as_deref() != Some(&tab_id)
                {
                    let now = now_millis();
                    super::stamp_outgoing_active_tab(
                        &mut self.tabs,
                        self.active_tab_id.as_deref(),
                        &tab_id,
                        now,
                    );
                    self.split_view.active_pane = pane.into();
                    self.active_tab_id = Some(tab_id.clone());
                    if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                        t.last_active_at = now;
                    }
                    self.sync_window_title(window);
                    self.emit("event:split-view-updated", json!(self.split_view));
                    self.emit_tabs_now();
                    self.emit_autofill_state_for_active_tab(false);
                }
            }
        }
    }
}
