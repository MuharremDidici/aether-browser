//! Tab health handlers: process crash recovery, TLS certificates, navigation errors, and zoom sync.

use super::{ipc_vault, BrowserEngine};
use crate::webview2_hooks;
use aether_core::models::{CertificateSummary, INTERNAL_PROTOCOL};
use serde_json::json;
use tao::window::Window;

impl BrowserEngine {
    pub fn on_tab_process_failed(&mut self, tab_id: &str, code: &str, window: &Window) {
        if code == "ERR_TAB_UNRESPONSIVE" {
            self.emit(
                "event:tab-unresponsive",
                json!({ "tabId": tab_id, "unresponsive": true }),
            );
            return;
        }
        if code == "ERR_BROWSER_PROCESS_EXITED" {
            self.exit_html_fullscreen_if_active(window);
            let crashed_scope = self
                .tabs
                .iter()
                .find(|t| t.id == tab_id)
                .map(|t| (t.is_private, t.workspace_id.clone()));
            let sibling_ids: Vec<String> = self
                .tabs
                .iter()
                .filter(|t| {
                    !t.is_hibernated
                        && !t.url.starts_with(INTERNAL_PROTOCOL)
                        && match &crashed_scope {
                            Some((true, _)) => t.is_private,
                            Some((false, ws_id)) => !t.is_private && t.workspace_id == *ws_id,
                            None => t.id == tab_id,
                        }
                })
                .map(|t| t.id.clone())
                .collect();
            for tid in sibling_ids {
                if self.tab_state.active_tab_id.as_deref() == Some(tid.as_str()) {
                    self.exit_html_fullscreen_if_active(window);
                }
                self.security.tab_certificates.remove(&tid);
                self.remove_tab_webview(&tid);
                let (can_back, can_fwd) = self.compute_error_tab_nav_flags(&tid);
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tid) {
                    t.is_loading = false;
                    t.is_audible = false;
                    t.media_paused = false;
                    t.is_suspended = false;
                    t.is_hibernated = false;
                    t.is_pip = false;
                    t.memory_kb = 0;
                    t.cpu_percent = 0.0;
                    t.can_go_back = can_back;
                    t.can_go_forward = can_fwd;
                    if !t.url.starts_with(INTERNAL_PROTOCOL) {
                        t.url = webview2_hooks::build_aether_error_url(&t.url, "crash", code);
                    }
                }
            }
        } else {
            if self.tab_state.active_tab_id.as_deref() == Some(tab_id) {
                self.exit_html_fullscreen_if_active(window);
            }
            self.security.tab_certificates.remove(tab_id);
            self.remove_tab_webview(tab_id);
            let (can_back, can_fwd) = self.compute_error_tab_nav_flags(tab_id);
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                tab.is_loading = false;
                tab.is_audible = false;
                tab.media_paused = false;
                tab.is_suspended = false;
                tab.is_hibernated = false;
                tab.is_pip = false;
                tab.memory_kb = 0;
                tab.cpu_percent = 0.0;
                tab.can_go_back = can_back;
                tab.can_go_forward = can_fwd;
                if !tab.url.starts_with(INTERNAL_PROTOCOL) {
                    tab.url = webview2_hooks::build_aether_error_url(&tab.url, "crash", code);
                }
            }
        }
        self.layout_webviews(window);
        self.sync_window_title(window);
        self.sync_telemetry_active();
        self.emit_tabs_now();
    }

    pub fn on_tab_certificate_updated(
        &mut self,
        tab_id: String,
        url: String,
        certificate: CertificateSummary,
    ) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id) else {
            return;
        };
        if !url.is_empty() && !tab.url.is_empty() && !tab.url.starts_with(INTERNAL_PROTOCOL) {
            if let (Some(tab_orig), Some(cert_orig)) = (
                super::extract_origin_strict(&tab.url),
                super::extract_origin_strict(&url),
            ) {
                if tab_orig != cert_orig {
                    return;
                }
            }
        }
        self.security.tab_certificates.insert(tab_id, certificate);
    }

    pub fn on_tab_navigation_error(
        &mut self,
        tab_id: String,
        url: String,
        kind: String,
        code: String,
        window: &Window,
    ) {
        if self.tab_state.active_tab_id.as_deref() == Some(tab_id.as_str()) {
            self.exit_html_fullscreen_if_active(window);
        }
        let (can_back, can_fwd) = self.compute_error_tab_nav_flags_for_url(&tab_id, &url);
        let error_url = webview2_hooks::build_aether_error_url(&url, &kind, &code);
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.url = error_url;
            tab.is_loading = false;
            tab.is_audible = false;
            tab.media_paused = false;
            tab.is_pip = false;
            tab.is_suspended = false;
            tab.is_hibernated = false;
            tab.memory_kb = 0;
            tab.cpu_percent = 0.0;
            tab.can_go_back = can_back;
            tab.can_go_forward = can_fwd;
            tab.title = "Page Error".into();
        }
        self.security.tab_certificates.remove(&tab_id);
        self.remove_tab_webview(&tab_id);
        self.layout_webviews(window);
        self.sync_window_title(window);
        self.sync_telemetry_active();
        self.emit_tabs_now();
    }

    fn compute_error_tab_nav_flags(&self, tab_id: &str) -> (bool, bool) {
        let prev_url = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.url.as_str())
            .unwrap_or("");
        self.compute_error_tab_nav_flags_for_url(tab_id, prev_url)
    }

    fn compute_error_tab_nav_flags_for_url(&self, tab_id: &str, failed_url: &str) -> (bool, bool) {
        let Some(stack) = self.tab_state.tab_nav_history.get(tab_id) else {
            return (false, false);
        };
        let can_back = stack.can_go_back()
            || stack
                .current_url()
                .is_some_and(|cur| !failed_url.is_empty() && cur != failed_url);
        (can_back, stack.can_go_forward())
    }

    pub fn on_tab_zoom_changed(&mut self, tab_id: String, factor: f64) {
        let clamped = (factor.clamp(0.25, 3.0) * 100.0).round() / 100.0;
        let tab_info = if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            if (tab.zoom_factor - clamped).abs() <= 0.005 {
                return;
            }
            tab.zoom_factor = clamped;
            Some((tab.url.clone(), tab.is_private))
        } else {
            None
        };
        if let Some((url, is_private)) = tab_info {
            let forgetful_domains = if is_private {
                Vec::new()
            } else {
                self.storage_lock()
                    .settings_ref()
                    .shield
                    .forgetful_domains
                    .clone()
            };
            if super::forgetful::should_persist_origin_zoom(is_private, &url, &forgetful_domains) {
                if let Some(origin) = ipc_vault::extract_origin_strict(&url) {
                    let _ = self.runtime.set_origin_zoom(&origin, clamped);
                }
            }
            self.emit_tabs_now();
        }
    }
}
