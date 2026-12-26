//! Global accelerator & keyboard shortcut dispatch for `BrowserEngine`.

use super::BrowserEngine;
use crate::webview2_hooks;
use serde_json::json;
use tao::window::Window;

impl BrowserEngine {
    pub fn handle_shortcut(&mut self, shortcut_id: &str, window: &Window) {
        match shortcut_id {
            "window.fullscreen" => {
                self.toggle_fullscreen(window);
            }
            "nav.escape" => {
                if self.html_fullscreen {
                    self.exit_html_fullscreen_if_active(window);
                    if !self.overlay_visible && !self.overlay_interactive {
                        self.focus_active_tab();
                    }
                } else if should_emit_page_escape_for_chrome(
                    self.html_fullscreen,
                    self.f11_fullscreen,
                ) {
                    self.emit("event:shortcut-triggered", json!(shortcut_id));
                }
            }
            "tools.devTools" => {
                if let Some(id) = self.tab_state.active_tab_id.clone() {
                    if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                        webview2_hooks::toggle_devtools(wv);
                    }
                }
            }
            "nav.reload" | "nav.hardReload" => {
                let hard = shortcut_id == "nav.hardReload";
                if let Some(id) = self.tab_state.active_tab_id.clone() {
                    let _ = self.arm_reload_zoom_guard_for_tab(&id);
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                        if tab.is_suspended {
                            tab.is_suspended = false;
                            if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                                webview2_hooks::resume_webview(wv);
                            }
                        }
                    }
                    if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                        webview2_hooks::reload(wv, hard);
                    } else {
                        self.wake_tab(&id, window);
                    }
                }
            }
            "nav.back" => {
                if let Some(id) = self.tab_state.active_tab_id.clone() {
                    self.go_back_tab(&id, window);
                }
            }
            "nav.forward" => {
                if let Some(id) = self.tab_state.active_tab_id.clone() {
                    self.go_forward_tab(&id, window);
                }
            }
            "nav.home" => {
                if let Some(id) = self.tab_state.active_tab_id.clone() {
                    let home = self.storage_lock().settings().homepage_url;
                    self.navigate(&id, &home, window);
                }
            }
            "tools.print" => {
                if let Some(id) = self.tab_state.active_tab_id.clone() {
                    if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                        let _ = wv.evaluate_script("window.print()");
                    }
                }
            }
            "tools.viewSource" => {
                if let Some(tab) = self
                    .tab_state
                    .active_tab_id
                    .as_deref()
                    .and_then(|id| self.tabs.iter().find(|t| t.id == id))
                    .cloned()
                {
                    if can_view_source_url(&tab.url) {
                        let vs = format!("view-source:{}", tab.url.trim());
                        self.create_tab(
                            Some(vs),
                            Some(tab.workspace_id),
                            tab.group_id,
                            true,
                            false,
                            Some(tab.is_private),
                            Some(tab.id),
                            window,
                        );
                    }
                }
            }
            "view.zoomIn" | "view.zoomOut" | "view.zoomReset" => {
                if let Some(id) = self.tab_state.active_tab_id.clone() {
                    if let Some(current_zoom) =
                        self.tabs.iter().find(|t| t.id == id).map(|t| t.zoom_factor)
                    {
                        let default_zoom = {
                            let z = self.storage_lock().settings_ref().default_zoom_factor;
                            if z.is_finite() {
                                z.clamp(0.25, 3.0)
                            } else {
                                1.0
                            }
                        };
                        let next = match shortcut_id {
                            "view.zoomIn" => (current_zoom + 0.1).min(3.0),
                            "view.zoomOut" => (current_zoom - 0.1).max(0.25),
                            _ => default_zoom,
                        };
                        let _ = self.apply_explicit_tab_zoom(&id, next);
                    }
                }
            }
            _ => {
                if shortcut_requires_chrome_focus(shortcut_id) {
                    // Synchronously focus the Chrome WebView2 BEFORE emitting the shortcut
                    // so Ctrl+L / Ctrl+T / Ctrl+K / Ctrl+F and Chrome panels accept keystrokes immediately.
                    self.focus_chrome_ui();
                }
                self.emit("event:shortcut-triggered", json!(shortcut_id));
            }
        }
    }
}

pub(crate) fn can_view_source_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
        || trimmed
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
}

pub(crate) fn should_emit_page_escape_for_chrome(
    html_fullscreen: bool,
    f11_fullscreen: bool,
) -> bool {
    html_fullscreen || f11_fullscreen
}

pub(crate) fn shortcut_requires_chrome_focus(shortcut_id: &str) -> bool {
    matches!(
        shortcut_id,
        "tab.new"
            | "tab.reopen"
            | "tab.hibernateAll"
            | "nav.focusOmnibox"
            | "nav.focusSearch"
            | "view.commandPalette"
            | "ui.toggle-zen-mode"
            | "tools.findInPage"
            | "tools.findNext"
            | "tools.findPrev"
            | "tools.globalLauncher"
            | "tab.search"
            | "tab.visual-switcher"
            | "privacy.clear-data"
            | "privacy.shieldPanel"
            | "app.settings"
            | "tools.bookmarks"
            | "tools.bookmark"
            | "tools.history"
            | "tools.downloads"
            | "tools.screenshot"
            | "view.readerMode"
            | "view.sidebar"
            | "view.splitView"
            | "view.bookmarksBar"
            | "view.verticalTabs"
            | "view.compactSidebar"
            | "view.glance"
            | "workspace.lock"
    )
}

#[cfg(test)]
mod tests {
    use super::{shortcut_requires_chrome_focus, should_emit_page_escape_for_chrome};

    #[test]
    fn shortcut_requires_chrome_focus_distinguishes_ui_and_page_actions() {
        for ui_shortcut in [
            "tab.new",
            "tab.reopen",
            "tab.hibernateAll",
            "nav.focusOmnibox",
            "nav.focusSearch",
            "view.commandPalette",
            "ui.toggle-zen-mode",
            "tools.findInPage",
            "tools.findNext",
            "tools.findPrev",
            "tools.globalLauncher",
            "privacy.clear-data",
            "app.settings",
            "tools.screenshot",
            "view.sidebar",
            "view.splitView",
            "view.bookmarksBar",
            "view.verticalTabs",
            "view.compactSidebar",
            "view.glance",
            "workspace.lock",
        ] {
            assert!(
                shortcut_requires_chrome_focus(ui_shortcut),
                "expected {ui_shortcut} to focus chrome UI"
            );
        }

        for page_shortcut in [
            "nav.reload",
            "nav.hardReload",
            "nav.back",
            "nav.forward",
            "window.fullscreen",
            "view.zoomIn",
            "view.zoomReset",
            "unknown.shortcut",
        ] {
            assert!(
                !shortcut_requires_chrome_focus(page_shortcut),
                "expected {page_shortcut} not to steal page focus"
            );
        }

        assert!(!should_emit_page_escape_for_chrome(false, false));
        assert!(should_emit_page_escape_for_chrome(true, false));
        assert!(should_emit_page_escape_for_chrome(false, true));
        assert!(should_emit_page_escape_for_chrome(true, true));
    }

    #[test]
    fn view_source_and_legacy_shortcut_arms_are_strictly_gated() {
        assert!(super::can_view_source_url("https://example.com/page"));
        assert!(super::can_view_source_url("HTTP://example.com"));
        assert!(!super::can_view_source_url("file:///C:/secret.txt"));
        assert!(!super::can_view_source_url("aether://settings"));
        assert!(!super::can_view_source_url(
            "view-source:https://example.com"
        ));
        assert!(!super::can_view_source_url("data:text/html,hi"));
        assert!(!super::can_view_source_url("about:blank"));

        for removed in [
            "app.bookmarks",
            "app.history",
            "app.downloads",
            "tab.find",
            "nav.focus-omnibox",
            "ui.command-palette",
            "security.shieldPopover",
        ] {
            assert!(!shortcut_requires_chrome_focus(removed));
        }
    }
}
