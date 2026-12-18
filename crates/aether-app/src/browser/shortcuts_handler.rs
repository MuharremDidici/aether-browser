//! Global accelerator & keyboard shortcut dispatch for `BrowserEngine`.

use super::{ipc_vault, BrowserEngine};
use crate::webview2_hooks;
use aether_core::models::INTERNAL_PROTOCOL;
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
                } else {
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
                    if !tab.url.starts_with(INTERNAL_PROTOCOL)
                        && !tab.url.starts_with("view-source:")
                    {
                        let vs = format!("view-source:{}", tab.url);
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
                    let tab_info = if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                        let next = match shortcut_id {
                            "view.zoomIn" => (tab.zoom_factor + 0.1).min(3.0),
                            "view.zoomOut" => (tab.zoom_factor - 0.1).max(0.25),
                            _ => 1.0,
                        };
                        let rounded = (next * 100.0).round() / 100.0;
                        tab.zoom_factor = rounded;
                        Some((tab.url.clone(), tab.is_private, rounded))
                    } else {
                        None
                    };
                    if let Some((url, is_private, rounded)) = tab_info {
                        if let Some(wv) = self.tab_state.tab_webviews.get(&id) {
                            webview2_hooks::set_zoom_factor(wv, rounded);
                        }
                        let forgetful_domains = if is_private {
                            Vec::new()
                        } else {
                            self.storage_lock()
                                .settings_ref()
                                .shield
                                .forgetful_domains
                                .clone()
                        };
                        if super::forgetful::should_persist_origin_zoom(
                            is_private,
                            &url,
                            &forgetful_domains,
                        ) {
                            if let Some(origin) = ipc_vault::extract_origin_strict(&url) {
                                let _ = self.runtime.set_origin_zoom(&origin, rounded);
                            }
                        }
                        self.emit_tabs_now();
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

pub(crate) fn shortcut_requires_chrome_focus(shortcut_id: &str) -> bool {
    matches!(
        shortcut_id,
        "tab.new"
            | "nav.focusOmnibox"
            | "nav.focus-omnibox"
            | "nav.focusSearch"
            | "view.commandPalette"
            | "ui.command-palette"
            | "tools.findInPage"
            | "tab.find"
            | "tab.search"
            | "tab.visual-switcher"
            | "privacy.clear-data"
            | "privacy.shieldPanel"
            | "app.settings"
            | "app.bookmarks"
            | "app.history"
            | "app.downloads"
            | "tools.bookmarks"
            | "tools.bookmark"
            | "tools.history"
            | "tools.downloads"
            | "tools.screenshot"
            | "security.shieldPopover"
            | "view.readerMode"
            | "view.sidebar"
    )
}

#[cfg(test)]
mod tests {
    use super::shortcut_requires_chrome_focus;

    #[test]
    fn shortcut_requires_chrome_focus_distinguishes_ui_and_page_actions() {
        for ui_shortcut in [
            "tab.new",
            "nav.focusOmnibox",
            "nav.focusSearch",
            "view.commandPalette",
            "tools.findInPage",
            "privacy.clear-data",
            "app.settings",
            "tools.screenshot",
            "view.sidebar",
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
    }
}
