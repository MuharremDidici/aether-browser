//! Fullscreen transition state machine and `BrowserEngine` fullscreen handlers.

use super::super::{clamp_window_to_monitor, BrowserEngine, FocusOwner};
use crate::webview2_hooks;
use serde_json::json;
use tao::window::{Fullscreen, Window};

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

    pub(in crate::browser) fn enter_borderless_fullscreen(&mut self, window: &Window) {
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

    pub(in crate::browser) fn exit_borderless_fullscreen(
        &mut self,
        window: &Window,
        restore_maximized: bool,
    ) {
        crate::window_subclass::exit_borderless_fullscreen_win32(window, restore_maximized);
        clamp_window_to_monitor(window);
        self.emit("event:fullscreen-changed", json!({ "fullscreen": false }));
    }

    pub(in crate::browser) fn toggle_fullscreen(&mut self, window: &Window) {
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
}
