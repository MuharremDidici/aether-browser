//! Tab health handlers: process crash recovery, TLS certificates, navigation errors, and zoom sync.

use super::{extract_origin_strict, BrowserEngine};
use crate::webview2_hooks;
use aether_core::models::{CertificateSummary, INTERNAL_PROTOCOL};
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tao::window::Window;

const RELOAD_ZOOM_GUARD_TTL: Duration = Duration::from_secs(15);
const RELOAD_ZOOM_SETTLE_TTL: Duration = Duration::from_millis(450);
const TRANSIENT_STARTUP_RETRY_WINDOW: Duration = Duration::from_secs(6);
const TRANSIENT_STARTUP_RETRY_MIN_INTERVAL: Duration = Duration::from_millis(350);
const MAX_TRANSIENT_STARTUP_RETRIES: u8 = 2;

const TRANSIENT_STARTUP_ERROR_CODES: &[&str] = &[
    "ERR_ADDRESS_UNREACHABLE",
    "ERR_TIMED_OUT",
    "ERR_CONNECTION_RESET",
    "ERR_INTERNET_DISCONNECTED",
    "ERR_CONNECTION_FAILED",
    "ERR_NAME_NOT_RESOLVED",
];

#[derive(Debug, Clone, Copy)]
struct TabStartupHealthState {
    created_at: Instant,
    transient_retries: u8,
    last_retry_at: Option<Instant>,
}

static RELOAD_ZOOM_GUARDS: OnceLock<Mutex<HashMap<String, (f64, Instant)>>> = OnceLock::new();
static TAB_STARTUP_HEALTH: OnceLock<Mutex<HashMap<String, TabStartupHealthState>>> =
    OnceLock::new();

fn reload_zoom_guards() -> &'static Mutex<HashMap<String, (f64, Instant)>> {
    RELOAD_ZOOM_GUARDS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn tab_startup_health() -> &'static Mutex<HashMap<String, TabStartupHealthState>> {
    TAB_STARTUP_HEALTH.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn record_tab_webview_created(tab_id: &str) {
    let mut map = tab_startup_health()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    map.insert(
        tab_id.to_string(),
        TabStartupHealthState {
            created_at: Instant::now(),
            transient_retries: 0,
            last_retry_at: None,
        },
    );
}

pub(super) fn clear_tab_startup_health(tab_id: &str) {
    let mut map = tab_startup_health()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    map.remove(tab_id);
}

pub(crate) fn is_transient_startup_error_code(code: &str) -> bool {
    let upper = code.trim().to_ascii_uppercase();
    TRANSIENT_STARTUP_ERROR_CODES.contains(&upper.as_str())
}

fn should_retry_transient_startup_error_at(
    state: &mut TabStartupHealthState,
    code: &str,
    url: &str,
    now: Instant,
) -> bool {
    let trimmed_url = url.trim();
    if trimmed_url.is_empty()
        || trimmed_url == "about:blank"
        || trimmed_url.starts_with(INTERNAL_PROTOCOL)
    {
        return false;
    }
    if !is_transient_startup_error_code(code) {
        return false;
    }
    if now.saturating_duration_since(state.created_at) > TRANSIENT_STARTUP_RETRY_WINDOW {
        return false;
    }
    if state.transient_retries >= MAX_TRANSIENT_STARTUP_RETRIES {
        return false;
    }
    if state.last_retry_at.is_some_and(|prev| {
        now.saturating_duration_since(prev) < TRANSIENT_STARTUP_RETRY_MIN_INTERVAL
    }) {
        return false;
    }
    state.transient_retries = state.transient_retries.saturating_add(1);
    state.last_retry_at = Some(now);
    true
}

fn should_short_circuit_after_retry_load(load_result: Result<(), String>) -> bool {
    load_result.is_ok()
}

fn take_transient_startup_retry(tab_id: &str, code: &str, url: &str) -> bool {
    let mut map = tab_startup_health()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let Some(state) = map.get_mut(tab_id) else {
        return false;
    };
    should_retry_transient_startup_error_at(state, code, url, Instant::now())
}

pub(super) fn normalize_zoom_factor(factor: f64) -> f64 {
    if !factor.is_finite() {
        return 1.0;
    }
    (factor.clamp(0.25, 3.0) * 100.0).round() / 100.0
}

pub(super) fn arm_reload_zoom_guard_with_ttl(tab_id: &str, expected_zoom: f64, ttl: Duration) {
    let normalized = normalize_zoom_factor(expected_zoom);
    let mut guards = reload_zoom_guards()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if (normalized - 1.0).abs() <= 0.005 {
        guards.remove(tab_id);
    } else {
        guards.insert(tab_id.to_string(), (normalized, Instant::now() + ttl));
    }
}

pub(super) fn arm_reload_zoom_guard(tab_id: &str, expected_zoom: f64) {
    arm_reload_zoom_guard_with_ttl(tab_id, expected_zoom, RELOAD_ZOOM_GUARD_TTL);
}

pub(super) fn arm_reload_zoom_guard_settle(tab_id: &str, expected_zoom: f64) {
    arm_reload_zoom_guard_with_ttl(tab_id, expected_zoom, RELOAD_ZOOM_SETTLE_TTL);
}

pub(super) fn clear_reload_zoom_guard(tab_id: &str) {
    let mut guards = reload_zoom_guards()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guards.remove(tab_id);
}

pub(super) fn active_reload_zoom_guard(tab_id: &str) -> Option<f64> {
    let mut guards = reload_zoom_guards()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    match guards.get(tab_id).copied() {
        Some((zoom, expires_at)) if Instant::now() <= expires_at => Some(zoom),
        Some(_) => {
            guards.remove(tab_id);
            None
        }
        None => None,
    }
}

pub(crate) fn should_ignore_transient_default_zoom(
    current_tab_zoom: f64,
    incoming_factor: f64,
    is_loading: bool,
    reload_guard_zoom: Option<f64>,
) -> Option<f64> {
    if !incoming_factor.is_finite() || (incoming_factor - 1.0).abs() > 0.005 {
        return None;
    }
    if let Some(guard_zoom) = reload_guard_zoom {
        let normalized_guard = normalize_zoom_factor(guard_zoom);
        if (normalized_guard - 1.0).abs() > 0.005 {
            return Some(normalized_guard);
        }
    }
    if is_loading && current_tab_zoom.is_finite() {
        let normalized_current = normalize_zoom_factor(current_tab_zoom);
        if (normalized_current - 1.0).abs() > 0.005 {
            return Some(normalized_current);
        }
    }
    None
}

pub(crate) fn resolve_navigation_zoom_with_default(
    origin_changed: bool,
    is_internal: bool,
    current_tab_zoom: f64,
    persisted_origin_zoom: Option<f64>,
    allow_persisted_same_origin_lookup: bool,
    default_zoom_factor: f64,
) -> f64 {
    let default_zoom = normalize_zoom_factor(default_zoom_factor);
    let raw = if is_internal {
        1.0
    } else if !origin_changed {
        if current_tab_zoom.is_finite() && (current_tab_zoom - 1.0).abs() > 0.005 {
            current_tab_zoom
        } else if allow_persisted_same_origin_lookup {
            persisted_origin_zoom.unwrap_or(default_zoom)
        } else {
            1.0
        }
    } else {
        persisted_origin_zoom.unwrap_or(default_zoom)
    };
    normalize_zoom_factor(raw)
}

#[cfg(test)]
pub(crate) fn resolve_navigation_zoom(
    origin_changed: bool,
    is_internal: bool,
    current_tab_zoom: f64,
    persisted_origin_zoom: Option<f64>,
    allow_persisted_same_origin_lookup: bool,
) -> f64 {
    resolve_navigation_zoom_with_default(
        origin_changed,
        is_internal,
        current_tab_zoom,
        persisted_origin_zoom,
        allow_persisted_same_origin_lookup,
        1.0,
    )
}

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
                clear_reload_zoom_guard(&tid);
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
            clear_reload_zoom_guard(tab_id);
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
        if kind != "tunnel-connecting"
            && kind != "webview-init"
            && self.tab_state.tab_webviews.contains_key(&tab_id)
            && take_transient_startup_retry(&tab_id, &code, &url)
        {
            let retry_res = self
                .tab_state
                .tab_webviews
                .get(&tab_id)
                .map(|wv| wv.load_url(&url))
                .unwrap_or_else(|| Err("tab webview missing".to_string()));
            if should_short_circuit_after_retry_load(retry_res) {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.is_loading = true;
                }
                self.emit_tabs_now();
                return;
            }
        }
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
        clear_reload_zoom_guard(&tab_id);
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

    pub(super) fn persist_tab_origin_zoom(&self, is_private: bool, url: &str, factor: f64) {
        let forgetful_domains = if is_private {
            Vec::new()
        } else {
            self.storage_lock()
                .settings_ref()
                .shield
                .forgetful_domains
                .clone()
        };
        if super::forgetful::should_persist_origin_zoom(is_private, url, &forgetful_domains) {
            if let Some(origin) = extract_origin_strict(url) {
                let _ = self.runtime.set_origin_zoom(&origin, factor);
            }
        }
    }

    pub(super) fn arm_reload_zoom_guard_for_tab(&mut self, tab_id: &str) -> Option<f64> {
        let tab_snapshot = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| (t.zoom_factor, t.is_private, t.url.clone()))?;
        let (current_zoom, is_private, url) = tab_snapshot;
        let normalized_current = normalize_zoom_factor(current_zoom);
        if (normalized_current - 1.0).abs() > 0.005 {
            arm_reload_zoom_guard(tab_id, normalized_current);
            return Some(normalized_current);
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
        if super::forgetful::should_persist_origin_zoom(is_private, &url, &forgetful_domains) {
            if let Some(persisted) = extract_origin_strict(&url)
                .and_then(|o| self.runtime.get_origin_zoom(&o))
                .map(normalize_zoom_factor)
                .filter(|&z| (z - 1.0).abs() > 0.005)
            {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.zoom_factor = persisted;
                }
                arm_reload_zoom_guard(tab_id, persisted);
                return Some(persisted);
            }
        }
        None
    }

    pub(super) fn apply_explicit_tab_zoom(&mut self, tab_id: &str, factor: f64) -> f64 {
        clear_reload_zoom_guard(tab_id);
        let clamped = normalize_zoom_factor(factor);
        let tab_info = if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.zoom_factor = clamped;
            Some((tab.is_private, tab.url.clone()))
        } else {
            None
        };
        if let Some((is_private, url)) = tab_info {
            self.persist_tab_origin_zoom(is_private, &url, clamped);
        }
        if let Some(wv) = self.tab_state.tab_webviews.get(tab_id) {
            webview2_hooks::set_zoom_factor(wv, clamped);
        }
        self.emit_tabs_now();
        clamped
    }

    pub fn on_tab_zoom_changed(&mut self, tab_id: String, factor: f64) {
        if !factor.is_finite() {
            return;
        }
        let clamped = normalize_zoom_factor(factor);
        let reload_guard_zoom = active_reload_zoom_guard(&tab_id);
        let ignored_desired = self.tabs.iter().find(|t| t.id == tab_id).and_then(|tab| {
            should_ignore_transient_default_zoom(
                tab.zoom_factor,
                clamped,
                tab.is_loading,
                reload_guard_zoom,
            )
        });
        if let Some(desired_zoom) = ignored_desired {
            if let Some(wv) = self.tab_state.tab_webviews.get(&tab_id) {
                webview2_hooks::set_zoom_factor(wv, desired_zoom);
            }
            return;
        }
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
            if (clamped - 1.0).abs() <= 0.005 {
                clear_reload_zoom_guard(&tab_id);
            } else if reload_guard_zoom.is_some() {
                arm_reload_zoom_guard(&tab_id, clamped);
            }
            self.persist_tab_origin_zoom(is_private, &url, clamped);
            self.emit_tabs_now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        active_reload_zoom_guard, arm_reload_zoom_guard, arm_reload_zoom_guard_with_ttl,
        clear_reload_zoom_guard, clear_tab_startup_health, is_transient_startup_error_code,
        record_tab_webview_created, resolve_navigation_zoom, should_ignore_transient_default_zoom,
        should_retry_transient_startup_error_at, take_transient_startup_retry,
        TabStartupHealthState, MAX_TRANSIENT_STARTUP_RETRIES, TRANSIENT_STARTUP_RETRY_WINDOW,
    };
    use std::time::{Duration, Instant};

    #[test]
    fn transient_default_zoom_is_ignored_when_loading_or_guarded() {
        // Reloading with guard armed protects non-default zoom against 1.0 reset.
        assert_eq!(
            should_ignore_transient_default_zoom(1.5, 1.0, true, Some(1.5)),
            Some(1.5)
        );
        // Settle window after loading=false still ignores late 1.0 while guard is active.
        assert_eq!(
            should_ignore_transient_default_zoom(1.5, 1.0, false, Some(1.5)),
            Some(1.5)
        );
        // In-page refresh during loading ignores transient 1.0 even without pre-armed guard.
        assert_eq!(
            should_ignore_transient_default_zoom(1.25, 1.0, true, None),
            Some(1.25)
        );
        // Intentional non-1.0 zoom change while loading is never ignored.
        assert_eq!(
            should_ignore_transient_default_zoom(1.25, 1.4, true, Some(1.25)),
            None
        );
        // Outside loading and without an active guard, 1.0 is accepted.
        assert_eq!(
            should_ignore_transient_default_zoom(1.5, 1.0, false, None),
            None
        );
        // When tab is already at 1.0 and guard is cleared, incoming 1.0 is not ignored.
        assert_eq!(
            should_ignore_transient_default_zoom(1.0, 1.0, true, None),
            None
        );
    }

    #[test]
    fn explicit_reset_clears_reload_zoom_guard_immediately() {
        let tab_id = "test-explicit-reset-clears-guard";
        arm_reload_zoom_guard(tab_id, 1.5);
        assert_eq!(active_reload_zoom_guard(tab_id), Some(1.5));

        // Explicit reset clears guard so subsequent 1.0 is accepted even while loading.
        clear_reload_zoom_guard(tab_id);
        assert_eq!(active_reload_zoom_guard(tab_id), None);
        assert_eq!(
            should_ignore_transient_default_zoom(1.0, 1.0, true, active_reload_zoom_guard(tab_id)),
            None
        );

        // Arming with 1.0 also clears any existing guard.
        arm_reload_zoom_guard(tab_id, 1.3);
        assert_eq!(active_reload_zoom_guard(tab_id), Some(1.3));
        arm_reload_zoom_guard(tab_id, 1.0);
        assert_eq!(active_reload_zoom_guard(tab_id), None);
    }

    #[test]
    fn reload_zoom_guard_expires_after_ttl() {
        let tab_id = "test-guard-ttl-expiry";
        arm_reload_zoom_guard_with_ttl(tab_id, 1.4, Duration::from_millis(10));
        assert_eq!(active_reload_zoom_guard(tab_id), Some(1.4));
        std::thread::sleep(Duration::from_millis(25));
        assert_eq!(active_reload_zoom_guard(tab_id), None);
    }

    #[test]
    fn navigation_zoom_preserves_same_origin_and_looks_up_cross_origin() {
        // Same-origin reload preserves active non-default zoom (even if persisted lookup is None, e.g. private/forgetful).
        assert_eq!(resolve_navigation_zoom(false, false, 1.5, None, false), 1.5);
        // Same-origin navigation with default tab zoom picks up persisted origin zoom when allowed.
        assert_eq!(
            resolve_navigation_zoom(false, false, 1.0, Some(1.25), true),
            1.25
        );
        // Cross-origin navigation uses the new origin's persisted zoom (or 1.0 if none).
        assert_eq!(
            resolve_navigation_zoom(true, false, 1.5, Some(1.3), true),
            1.3
        );
        assert_eq!(resolve_navigation_zoom(true, false, 1.5, None, true), 1.0);
        // Internal pages always reset to 1.0.
        assert_eq!(
            resolve_navigation_zoom(true, true, 1.5, Some(1.3), true),
            1.0
        );
        // Cross-origin navigation without per-origin zoom uses configured default zoom.
        assert_eq!(
            super::resolve_navigation_zoom_with_default(true, false, 1.0, None, true, 1.25),
            1.25
        );
        // Persisted per-origin zoom still overrides default zoom.
        assert_eq!(
            super::resolve_navigation_zoom_with_default(true, false, 1.0, Some(0.9), true, 1.25),
            0.9
        );
        // Internal pages stay 1.0 even when default zoom is customized.
        assert_eq!(
            super::resolve_navigation_zoom_with_default(true, true, 1.25, Some(1.3), true, 1.25),
            1.0
        );
    }

    #[test]
    fn transient_startup_error_retries_within_window_and_caps_at_two() {
        for code in [
            "ERR_ADDRESS_UNREACHABLE",
            "ERR_TIMED_OUT",
            "ERR_CONNECTION_RESET",
            "ERR_INTERNET_DISCONNECTED",
            "ERR_CONNECTION_FAILED",
            "ERR_NAME_NOT_RESOLVED",
        ] {
            assert!(is_transient_startup_error_code(code));
        }
        assert!(!is_transient_startup_error_code(
            "ERR_CERT_AUTHORITY_INVALID"
        ));
        assert!(!is_transient_startup_error_code("ERR_BLOCKED_BY_CLIENT"));

        let created_at = Instant::now();
        let mut state = TabStartupHealthState {
            created_at,
            transient_retries: 0,
            last_retry_at: None,
        };
        let url = "https://example.com/";
        assert!(should_retry_transient_startup_error_at(
            &mut state,
            "ERR_CONNECTION_RESET",
            url,
            created_at + Duration::from_millis(500),
        ));
        // Zero-delay / rapid back-to-back ERR_NAME_NOT_RESOLVED (< 350ms) must NOT spin.
        assert!(!should_retry_transient_startup_error_at(
            &mut state,
            "ERR_NAME_NOT_RESOLVED",
            url,
            created_at + Duration::from_millis(520),
        ));
        assert_eq!(state.transient_retries, 1);
        assert!(should_retry_transient_startup_error_at(
            &mut state,
            "ERR_NAME_NOT_RESOLVED",
            url,
            created_at + Duration::from_secs(2),
        ));
        assert_eq!(state.transient_retries, MAX_TRANSIENT_STARTUP_RETRIES);
        assert!(!should_retry_transient_startup_error_at(
            &mut state,
            "ERR_TIMED_OUT",
            url,
            created_at + Duration::from_secs(3),
        ));

        let mut expired = TabStartupHealthState {
            created_at,
            transient_retries: 0,
            last_retry_at: None,
        };
        assert!(!should_retry_transient_startup_error_at(
            &mut expired,
            "ERR_TIMED_OUT",
            url,
            created_at + TRANSIENT_STARTUP_RETRY_WINDOW + Duration::from_millis(1),
        ));

        let mut internal_state = TabStartupHealthState {
            created_at,
            transient_retries: 0,
            last_retry_at: None,
        };
        assert!(!should_retry_transient_startup_error_at(
            &mut internal_state,
            "ERR_TIMED_OUT",
            "aether://newtab",
            created_at + Duration::from_millis(100),
        ));

        assert!(super::should_short_circuit_after_retry_load(Ok(())));
        assert!(!super::should_short_circuit_after_retry_load(Err(
            "webview closed".into()
        )));

        let tab_id = "test-startup-health-cleanup";
        record_tab_webview_created(tab_id);
        assert!(take_transient_startup_retry(
            tab_id,
            "ERR_ADDRESS_UNREACHABLE",
            url
        ));
        clear_tab_startup_health(tab_id);
        assert!(!take_transient_startup_retry(
            tab_id,
            "ERR_ADDRESS_UNREACHABLE",
            url
        ));
    }
}
