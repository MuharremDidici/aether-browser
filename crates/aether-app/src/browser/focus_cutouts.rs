//! Focus owner tracking (`ChromeUi | ContentTab`) and dismissible vs persistent cutout preservation.

use super::BrowserEngine;
use crate::webview2_hooks;
use aether_core::layout::compute_single_bounds;
use aether_core::models::{now_millis, INTERNAL_PROTOCOL};
use aether_shell_native::compute_split_bounds_n;
use aether_shell_native::layout::SPLIT_DIVIDER_WIDTH;
use serde_json::json;
use std::time::{Duration, Instant};
use tao::window::Window;

const CHROME_FOCUS_SUPPRESS_WINDOW: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusOwner {
    #[default]
    ChromeUi,
    ContentTab,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FocusRestoreTarget {
    Skip,
    ChromeUi,
    ContentTab,
}

pub(crate) fn should_ignore_chrome_focus(
    now: Instant,
    suppress_until: Option<Instant>,
    focus_owner: FocusOwner,
    overlay_visible: bool,
    overlay_interactive: bool,
) -> bool {
    suppress_until.is_some_and(|until| now < until)
        && focus_owner == FocusOwner::ContentTab
        && !overlay_visible
        && !overlay_interactive
}

pub(crate) fn decide_focus_restore_target(
    window_visible: bool,
    window_minimized: bool,
    window_focused: bool,
    overlay_visible: bool,
    overlay_interactive: bool,
    focus_owner: FocusOwner,
    active_tab_is_live_web: bool,
) -> FocusRestoreTarget {
    if !window_visible || window_minimized || !window_focused {
        return FocusRestoreTarget::Skip;
    }
    if overlay_visible || overlay_interactive || focus_owner == FocusOwner::ChromeUi {
        FocusRestoreTarget::ChromeUi
    } else if active_tab_is_live_web {
        FocusRestoreTarget::ContentTab
    } else {
        FocusRestoreTarget::ChromeUi
    }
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

/// Returns the effective outer viewport GDI corner radius (in logical pixels) for cutout
/// application: `0` when fullscreen or maximized (preserving Windows 11 Hardware MPO /
/// Independent Flip scanout), otherwise `viewport_corner_radius.max(0)`.
#[inline]
pub(crate) fn effective_cutout_corner_radius(
    is_fullscreen: bool,
    is_maximized: bool,
    viewport_corner_radius: i32,
) -> i32 {
    if is_fullscreen || is_maximized {
        0
    } else {
        viewport_corner_radius.max(0)
    }
}

/// Drops transient cutout rects (popovers, menus, centered interactive switcher) while keeping
/// persistent banners/toasts. Returns `true` if at least one dismissible cutout was cleared.
pub(super) fn retain_persistent_cutouts(
    cutouts: &mut Vec<webview2_hooks::OverlayCutoutRect>,
) -> bool {
    let prev_len = cutouts.len();
    cutouts.retain(|r| r.persistent || r.kind.as_deref() == Some("persistent"));
    cutouts.len() != prev_len
}

impl BrowserEngine {
    pub fn focus_chrome_ui(&self) {
        self.chrome.suppress_chrome_focus_until.set(None);
        self.chrome.focus_owner.set(FocusOwner::ChromeUi);
        if let Some(ref wv) = self.chrome.chrome_webview {
            webview2_hooks::focus_webview(wv);
        }
    }

    pub fn focus_active_tab(&self) {
        if self.overlay_visible || self.overlay_interactive {
            return;
        }
        if let Some(ref active_id) = self.tab_state.active_tab_id {
            if self.is_live_web_tab(active_id) {
                if let Some(wv) = self.tab_state.tab_webviews.get(active_id) {
                    self.chrome.focus_owner.set(FocusOwner::ContentTab);
                    self.chrome
                        .suppress_chrome_focus_until
                        .set(Some(Instant::now() + CHROME_FOCUS_SUPPRESS_WINDOW));
                    webview2_hooks::focus_webview(wv);
                }
            }
        }
    }

    pub fn mark_window_activated(&self) {
        self.chrome
            .suppress_chrome_focus_until
            .set(Some(Instant::now() + CHROME_FOCUS_SUPPRESS_WINDOW));
    }

    pub fn on_chrome_webview_focused(&self) {
        if should_ignore_chrome_focus(
            Instant::now(),
            self.chrome.suppress_chrome_focus_until.get(),
            self.chrome.focus_owner.get(),
            self.overlay_visible,
            self.overlay_interactive,
        ) {
            return;
        }
        self.chrome.focus_owner.set(FocusOwner::ChromeUi);
    }

    pub fn on_window_focused(&self) {
        if self.overlay_visible
            || self.overlay_interactive
            || self.chrome.focus_owner.get() == FocusOwner::ChromeUi
        {
            self.focus_chrome_ui();
            return;
        }
        let is_web_tab = self
            .tab_state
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

    pub fn restore_window_focus(&self, window: &Window) {
        let active_is_live_web = self
            .tab_state
            .active_tab_id
            .as_deref()
            .is_some_and(|id| self.is_live_web_tab(id));
        match decide_focus_restore_target(
            window.is_visible(),
            window.is_minimized(),
            window.is_focused(),
            self.overlay_visible,
            self.overlay_interactive,
            self.chrome.focus_owner.get(),
            active_is_live_web,
        ) {
            FocusRestoreTarget::Skip => {}
            FocusRestoreTarget::ChromeUi => self.focus_chrome_ui(),
            FocusRestoreTarget::ContentTab => self.focus_active_tab(),
        }
    }

    pub(super) fn is_live_web_tab(&self, tab_id: &str) -> bool {
        self.tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| !t.is_hibernated && !t.url.starts_with(INTERNAL_PROTOCOL))
            .unwrap_or(false)
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_cutout_to_tab(
        &self,
        tab_id: &str,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        scale: f64,
        is_maximized: bool,
    ) {
        if !self.is_live_web_tab(tab_id) {
            return;
        }
        let is_fullscreen = self.html_fullscreen || self.f11_fullscreen;
        let effective_radius = effective_cutout_corner_radius(
            is_fullscreen,
            is_maximized,
            self.chrome.viewport_corner_radius,
        );
        let cutouts =
            effective_cutouts_for_mode(self.html_fullscreen, &self.chrome.overlay_cutouts);
        if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
            webview2_hooks::apply_webview_cutouts(wv, x, y, w, h, scale, cutouts, effective_radius);
        }
    }

    pub(crate) fn apply_cutouts_to_visible(&self, window: &Window) {
        if self.overlay_visible {
            return;
        }
        let phys_size = window.inner_size();
        if self.html_fullscreen || self.f11_fullscreen {
            if let Some(active_id) = self.tab_state.active_tab_id.as_deref() {
                let (phys_w, phys_h) = crate::window_subclass::get_fullscreen_monitor_size(window)
                    .unwrap_or((phys_size.width.max(1), phys_size.height.max(1)));
                let scale = self.effective_chrome_scale(window, phys_w);
                self.apply_cutout_to_tab(
                    active_id,
                    0.0,
                    0.0,
                    (phys_w.max(1) as f64) / scale,
                    (phys_h.max(1) as f64) / scale,
                    scale,
                    true,
                );
            }
            return;
        }

        let phys_w = phys_size.width.max(1);
        let phys_h = phys_size.height.max(1);
        let scale = self.effective_chrome_scale(window, phys_w);
        let is_maximized = window.is_maximized();
        let effective_radius =
            effective_cutout_corner_radius(false, is_maximized, self.chrome.viewport_corner_radius);
        let logical_w = (phys_w as f64 / scale).round() as i32;
        let logical_h = (phys_h as f64 / scale).round() as i32;
        let (eff_insets, sidebar_rect) =
            self.effective_insets_and_sidebar_bounds(logical_w, logical_h);
        if self.is_split_view_visible() && !self.f11_fullscreen && !self.html_fullscreen {
            let bounds_n = compute_split_bounds_n(
                logical_w,
                logical_h,
                eff_insets,
                self.tab_state.split_view.layout,
                self.tab_state.split_view.ratio,
                self.tab_state.split_view.secondary_ratio,
                self.tab_state.split_view.cross_ratio,
                SPLIT_DIVIDER_WIDTH as i32,
                self.is_ui_rtl(),
            );
            let pane_ids = self.split_pane_tab_ids();
            for (id, rect) in pane_ids.iter().zip(bounds_n.panes.iter()) {
                self.apply_cutout_to_tab(
                    id,
                    rect.x as f64,
                    rect.y as f64,
                    rect.width as f64,
                    rect.height as f64,
                    scale,
                    is_maximized,
                );
            }
        } else if let Some(active_id) = self.tab_state.active_tab_id.as_deref() {
            let rect = compute_single_bounds(logical_w, logical_h, eff_insets);
            self.apply_cutout_to_tab(
                active_id,
                rect.x as f64,
                rect.y as f64,
                rect.width as f64,
                rect.height as f64,
                scale,
                is_maximized,
            );
        }
        if let Some(sb_rect) = sidebar_rect {
            if let Some(ref swv) = self.sidebar.webview {
                let cutouts = effective_cutouts_for_mode(false, &self.chrome.overlay_cutouts);
                webview2_hooks::apply_webview_cutouts(
                    swv,
                    sb_rect.x as f64,
                    sb_rect.y as f64,
                    sb_rect.width as f64,
                    sb_rect.height as f64,
                    scale,
                    cutouts,
                    effective_radius,
                );
            }
        }
        self.apply_cutouts_to_glance_webview(logical_w, logical_h, scale, is_maximized);
    }

    pub fn on_tab_webview_focused(&mut self, tab_id: String, window: &Window) {
        self.chrome.focus_owner.set(FocusOwner::ContentTab);
        // Only dismiss transient popovers/menus — preserve persistent banners/toasts so active
        // PermissionPromptBanner / UpdateBanner / ToastContainer cutouts are never wiped.
        let cleared_dismissible = retain_persistent_cutouts(&mut self.chrome.overlay_cutouts);
        if self.overlay_interactive || cleared_dismissible {
            // Always release interactive focus lock when the user focuses the web page;
            // any remaining persistent banners/toasts keep their cutout holes without trapping focus.
            self.overlay_interactive = false;
            self.apply_cutouts_to_visible(window);
            self.emit("event:dismiss-overlays", json!({ "keepPersistent": true }));
        }
        if self.is_split_view_visible() && !self.f11_fullscreen && !self.html_fullscreen {
            let pane_ids = self.split_pane_tab_ids();
            if let Some(idx) = pane_ids.iter().position(|id| id == &tab_id) {
                let pane = if idx == 1 { "right" } else { "left" };
                if self.tab_state.split_view.active_pane_index != idx
                    || self.tab_state.split_view.active_pane != pane
                    || self.tab_state.active_tab_id.as_deref() != Some(&tab_id)
                {
                    let now = now_millis();
                    super::stamp_outgoing_active_tab(
                        &mut self.tabs,
                        self.tab_state.active_tab_id.as_deref(),
                        &tab_id,
                        now,
                    );
                    self.tab_state.split_view.active_pane = pane.into();
                    self.tab_state.split_view.active_pane_index = idx;
                    self.tab_state.active_tab_id = Some(tab_id.clone());
                    if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                        t.last_active_at = now;
                    }
                    self.sync_window_title(window);
                    self.emit("event:split-view-updated", json!(self.tab_state.split_view));
                    self.emit_tabs_now();
                    self.emit_autofill_state_for_active_tab(false);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        decide_focus_restore_target, should_ignore_chrome_focus, FocusOwner, FocusRestoreTarget,
    };
    use std::time::{Duration, Instant};

    #[test]
    fn chrome_focus_suppression_grace_blocks_spurious_got_focus_only_for_content_tab() {
        let now = Instant::now();
        let active_grace = Some(now + Duration::from_millis(150));
        let expired_grace = Some(now - Duration::from_millis(1));

        // Within grace window while ContentTab owns focus and no overlay is active: ignore GotFocus
        assert!(should_ignore_chrome_focus(
            now,
            active_grace,
            FocusOwner::ContentTab,
            false,
            false
        ));

        // Expired or absent grace window: allow ChromeUi focus transition
        assert!(!should_ignore_chrome_focus(
            now,
            expired_grace,
            FocusOwner::ContentTab,
            false,
            false
        ));
        assert!(!should_ignore_chrome_focus(
            now,
            None,
            FocusOwner::ContentTab,
            false,
            false
        ));

        // When ChromeUi already owns focus or an overlay is visible/interactive: do not suppress
        assert!(!should_ignore_chrome_focus(
            now,
            active_grace,
            FocusOwner::ChromeUi,
            false,
            false
        ));
        assert!(!should_ignore_chrome_focus(
            now,
            active_grace,
            FocusOwner::ContentTab,
            true,
            false
        ));
        assert!(!should_ignore_chrome_focus(
            now,
            active_grace,
            FocusOwner::ContentTab,
            false,
            true
        ));
    }

    #[test]
    fn focus_restore_target_preserves_content_tab_across_alttab_and_respects_overlays() {
        // Hidden, minimized, or unfocused windows must skip focus restoration
        assert_eq!(
            decide_focus_restore_target(
                false,
                false,
                true,
                false,
                false,
                FocusOwner::ContentTab,
                true
            ),
            FocusRestoreTarget::Skip
        );
        assert_eq!(
            decide_focus_restore_target(
                true,
                true,
                true,
                false,
                false,
                FocusOwner::ContentTab,
                true
            ),
            FocusRestoreTarget::Skip
        );
        assert_eq!(
            decide_focus_restore_target(
                true,
                false,
                false,
                false,
                false,
                FocusOwner::ContentTab,
                true
            ),
            FocusRestoreTarget::Skip
        );

        // Live web tab with ContentTab ownership restores ContentTab
        assert_eq!(
            decide_focus_restore_target(
                true,
                false,
                true,
                false,
                false,
                FocusOwner::ContentTab,
                true
            ),
            FocusRestoreTarget::ContentTab
        );

        // Internal/hibernated tab or ChromeUi ownership restores ChromeUi
        assert_eq!(
            decide_focus_restore_target(
                true,
                false,
                true,
                false,
                false,
                FocusOwner::ContentTab,
                false
            ),
            FocusRestoreTarget::ChromeUi
        );
        assert_eq!(
            decide_focus_restore_target(
                true,
                false,
                true,
                false,
                false,
                FocusOwner::ChromeUi,
                true
            ),
            FocusRestoreTarget::ChromeUi
        );

        // Active overlays always keep focus in ChromeUi
        assert_eq!(
            decide_focus_restore_target(
                true,
                false,
                true,
                true,
                false,
                FocusOwner::ContentTab,
                true
            ),
            FocusRestoreTarget::ChromeUi
        );
        assert_eq!(
            decide_focus_restore_target(
                true,
                false,
                true,
                false,
                true,
                FocusOwner::ContentTab,
                true
            ),
            FocusRestoreTarget::ChromeUi
        );
    }

    #[test]
    fn retain_persistent_cutouts_clears_interactive_switcher_but_keeps_persistent_banners() {
        use super::retain_persistent_cutouts;
        use crate::webview2_hooks::OverlayCutoutRect;

        let mut cutouts = vec![
            OverlayCutoutRect {
                x: 192.0,
                y: 72.0,
                width: 896.0,
                height: 656.0,
                radius: 16.0,
                persistent: false,
                kind: None,
            },
            OverlayCutoutRect {
                x: 20.0,
                y: 20.0,
                width: 320.0,
                height: 48.0,
                radius: 12.0,
                persistent: true,
                kind: None,
            },
            OverlayCutoutRect {
                x: 920.0,
                y: 720.0,
                width: 300.0,
                height: 52.0,
                radius: 12.0,
                persistent: false,
                kind: Some("persistent".into()),
            },
        ];

        assert!(retain_persistent_cutouts(&mut cutouts));
        assert_eq!(cutouts.len(), 2);
        assert!(cutouts.iter().all(|c| c.width < 400.0));
        // Second pass with only persistent cutouts reports nothing cleared.
        assert!(!retain_persistent_cutouts(&mut cutouts));
    }

    #[test]
    fn maximized_and_fullscreen_cutout_corner_radius_is_zero_to_preserve_mpo() {
        use super::effective_cutout_corner_radius;

        assert_eq!(effective_cutout_corner_radius(false, true, 12), 0);
        assert_eq!(effective_cutout_corner_radius(true, false, 12), 0);
        assert_eq!(effective_cutout_corner_radius(true, true, 12), 0);
        assert_eq!(effective_cutout_corner_radius(false, false, 12), 12);
        assert_eq!(effective_cutout_corner_radius(false, false, -4), 0);
    }
}
