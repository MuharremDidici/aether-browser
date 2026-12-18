use super::build_site_boost_script;
use super::security_cert::{
    map_web_error_status_code, should_suppress_error_page_for_http_response,
};
use crate::app_runtime::SharedShield;
use crate::events::UserEvent;
use aether_core::models::INTERNAL_ERROR_URL;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tao::event_loop::EventLoopProxy;
use tao::window::WindowId;

type LocalFileSlot = Arc<Mutex<Option<String>>>;

const RECENT_BACKGROUND_CLICK_TTL: Duration = Duration::from_millis(900);

static TAB_WORKSPACE_IDS: LazyLock<Mutex<HashMap<String, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static TAB_LOCAL_FILE_SLOTS: LazyLock<Mutex<HashMap<String, LocalFileSlot>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static RECENT_BACKGROUND_LINK_CLICKS: LazyLock<Mutex<HashMap<String, (bool, Instant)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn record_recent_background_link_click(tab_id: &str, shift_held: bool) {
    record_recent_background_link_click_at(tab_id, shift_held, Instant::now());
}

pub(crate) fn record_recent_background_link_click_at(tab_id: &str, shift_held: bool, now: Instant) {
    if tab_id.is_empty() {
        return;
    }
    if let Ok(mut map) = RECENT_BACKGROUND_LINK_CLICKS.lock() {
        map.retain(|_, (_, ts)| now.saturating_duration_since(*ts) <= RECENT_BACKGROUND_CLICK_TTL);
        map.insert(tab_id.to_string(), (shift_held, now));
    }
}

pub fn take_recent_background_link_click(tab_id: &str) -> Option<bool> {
    take_recent_background_link_click_at(tab_id, Instant::now())
}

pub(crate) fn take_recent_background_link_click_at(tab_id: &str, now: Instant) -> Option<bool> {
    if tab_id.is_empty() {
        return None;
    }
    let entry = RECENT_BACKGROUND_LINK_CLICKS
        .lock()
        .ok()
        .and_then(|mut map| map.remove(tab_id));
    entry.and_then(|(shift_held, recorded_at)| {
        if now.saturating_duration_since(recorded_at) <= RECENT_BACKGROUND_CLICK_TTL {
            Some(shift_held)
        } else {
            None
        }
    })
}

pub fn clear_recent_background_link_click(tab_id: &str) {
    if tab_id.is_empty() {
        return;
    }
    if let Ok(mut map) = RECENT_BACKGROUND_LINK_CLICKS.lock() {
        map.remove(tab_id);
    }
}

pub fn register_tab_workspace_id(tab_id: &str, workspace_id: &str) {
    if let Ok(mut map) = TAB_WORKSPACE_IDS.lock() {
        map.insert(tab_id.to_string(), workspace_id.to_string());
    }
}

pub fn workspace_id_for_tab(tab_id: &str) -> Option<String> {
    TAB_WORKSPACE_IDS
        .lock()
        .ok()
        .and_then(|map| map.get(tab_id).cloned())
}

pub fn unregister_tab_workspace_id(tab_id: &str) {
    if let Ok(mut map) = TAB_WORKSPACE_IDS.lock() {
        map.remove(tab_id);
    }
}

pub fn get_or_create_local_file_slot(
    tab_id: &str,
    initial: Option<String>,
) -> Arc<Mutex<Option<String>>> {
    let slot = TAB_LOCAL_FILE_SLOTS
        .lock()
        .ok()
        .map(|mut map| {
            Arc::clone(
                map.entry(tab_id.to_string())
                    .or_insert_with(|| Arc::new(Mutex::new(None))),
            )
        })
        .unwrap_or_else(|| Arc::new(Mutex::new(None)));
    if let Some(val) = initial {
        if let Ok(mut g) = slot.lock() {
            *g = Some(val);
        }
    }
    slot
}

pub fn set_allowed_local_file_for_tab(tab_id: &str, url: Option<String>) {
    let slot = get_or_create_local_file_slot(tab_id, None);
    if let Ok(mut g) = slot.lock() {
        *g = url;
    };
}

/// Resets the allowed `file://` URI for an existing tab slot without removing the shared `Arc`,
/// so active `NavigationStarting` closures immediately lose local-file permission on `http(s):` nav.
pub fn reset_allowed_local_file_for_tab(tab_id: &str) {
    let existing = TAB_LOCAL_FILE_SLOTS
        .lock()
        .ok()
        .and_then(|map| map.get(tab_id).cloned());
    if let Some(slot) = existing {
        if let Ok(mut g) = slot.lock() {
            *g = None;
        }
    }
}

pub fn clear_allowed_local_file_for_tab(tab_id: &str) {
    let removed = TAB_LOCAL_FILE_SLOTS
        .lock()
        .ok()
        .and_then(|mut map| map.remove(tab_id));
    if let Some(slot) = removed {
        if let Ok(mut g) = slot.lock() {
            *g = None;
        }
    }
}

#[cfg(target_os = "windows")]
mod oauth_popups {
    use super::*;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2Deferral, ICoreWebView2NewWindowRequestedEventArgs,
    };

    struct PendingOAuthPopup {
        source_tab_id: String,
        args: ICoreWebView2NewWindowRequestedEventArgs,
        deferral: ICoreWebView2Deferral,
    }

    // SAFETY: WebView2 COM pointers belong to the UI STA thread and are only resolved/cancelled
    // on the UI thread event loop.
    unsafe impl Send for PendingOAuthPopup {}

    static PENDING_OAUTH_POPUPS: LazyLock<Mutex<HashMap<String, PendingOAuthPopup>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));

    pub(super) fn store_pending_oauth_popup(
        request_id: String,
        source_tab_id: String,
        args: ICoreWebView2NewWindowRequestedEventArgs,
        deferral: ICoreWebView2Deferral,
    ) -> bool {
        PENDING_OAUTH_POPUPS
            .lock()
            .map(|mut map| {
                map.insert(
                    request_id,
                    PendingOAuthPopup {
                        source_tab_id,
                        args,
                        deferral,
                    },
                );
                true
            })
            .unwrap_or(false)
    }

    pub fn complete_oauth_popup(request_id: &str, core_webview: Option<&ICoreWebView2>) -> bool {
        let pending = PENDING_OAUTH_POPUPS
            .lock()
            .ok()
            .and_then(|mut map| map.remove(request_id));
        let Some(entry) = pending else {
            return false;
        };
        // SAFETY: `entry.args` and `entry.deferral` are valid WebView2 COM objects captured
        // on the UI STA thread, and `complete_oauth_popup` is invoked on the same UI STA thread.
        unsafe {
            let mut attached = false;
            if let Some(core) = core_webview {
                if entry.args.SetNewWindow(core).is_ok() {
                    attached = true;
                }
            }
            let _ = entry.args.SetHandled(true);
            let _ = entry.deferral.Complete();
            attached
        }
    }

    pub fn cancel_pending_oauth_popups_for_tab(tab_id: &str) {
        let cancelled: Vec<PendingOAuthPopup> = PENDING_OAUTH_POPUPS
            .lock()
            .ok()
            .map(|mut map| {
                let ids: Vec<String> = map
                    .iter()
                    .filter(|(_, p)| p.source_tab_id == tab_id)
                    .map(|(k, _)| k.clone())
                    .collect();
                ids.into_iter().filter_map(|id| map.remove(&id)).collect()
            })
            .unwrap_or_default();
        for entry in cancelled {
            // SAFETY: Cancels deferred WebView2 popup requests on the UI STA thread that owns them.
            unsafe {
                let _ = entry.args.SetHandled(true);
                let _ = entry.deferral.Complete();
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod oauth_popups {
    pub fn complete_oauth_popup(_request_id: &str, _core_webview: Option<&()>) -> bool {
        false
    }
    pub fn cancel_pending_oauth_popups_for_tab(_tab_id: &str) {}
}

pub use oauth_popups::{cancel_pending_oauth_popups_for_tab, complete_oauth_popup};

/// Returns `true` when `raw_url` is an `https://` interactive OAuth / SSO sign-in popup URL
/// whose `window.opener` and cookie flow must stay intact.
pub(crate) fn is_trusted_oauth_popup_url(raw_url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw_url) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    let host = parsed
        .host_str()
        .unwrap_or("")
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let path = parsed.path().to_ascii_lowercase();

    match host.as_str() {
        "accounts.google.com"
        | "appleid.apple.com"
        | "login.microsoftonline.com"
        | "login.live.com" => true,
        "github.com" => path.starts_with("/login/oauth") || path.starts_with("/sessions/"),
        "x.com" | "api.x.com" | "twitter.com" | "api.twitter.com" => {
            path.starts_with("/i/oauth")
                || path.starts_with("/oauth/")
                || path.starts_with("/i/flow/")
        }
        _ => false,
    }
}

/// Builds a canonical `aether://error?url=...&kind=...&code=...` display URL.
pub fn build_aether_error_url(failed_url: &str, kind: &str, code: &str) -> String {
    let enc_url: String = url::form_urlencoded::byte_serialize(failed_url.as_bytes()).collect();
    let enc_kind: String = url::form_urlencoded::byte_serialize(kind.as_bytes()).collect();
    let enc_code: String = url::form_urlencoded::byte_serialize(code.as_bytes()).collect();
    format!("{INTERNAL_ERROR_URL}?url={enc_url}&kind={enc_kind}&code={enc_code}")
}

/// Returns `true` when a failed `NavigationCompleted` event belongs to an older `nav_id`
/// that has already been superseded by a newer `NavigationStarting` (such as WebView2's
/// automatic authenticated retry after `407 Proxy Authentication Required`).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn should_ignore_superseded_nav_failure(
    completed_nav_id: u64,
    latest_nav_id: u64,
) -> bool {
    completed_nav_id != 0 && latest_nav_id != 0 && latest_nav_id != completed_nav_id
}

pub(crate) fn is_file_scheme_uri(uri: &str) -> bool {
    uri.split(':')
        .next()
        .is_some_and(|s| s.eq_ignore_ascii_case("file"))
}

/// Returns `true` when `uri` targets the privileged `aether-chrome` scheme or its rewritten
/// `aether-chrome.localhost` origin (including nested `blob:` / `view-source:` wrappers).
/// Untrusted web tabs must ALWAYS reject these URIs regardless of Shield configuration.
pub fn is_chrome_scheme_uri(uri: &str) -> bool {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("aether-chrome:")
        || lower.starts_with("blob:aether-chrome:")
        || lower.starts_with("view-source:aether-chrome:")
    {
        return true;
    }
    if let Ok(parsed) = url::Url::parse(trimmed) {
        if parsed.scheme().eq_ignore_ascii_case("aether-chrome") {
            return true;
        }
        if matches!(parsed.scheme(), "http" | "https")
            && parsed
                .host_str()
                .is_some_and(|h| h.eq_ignore_ascii_case("aether-chrome.localhost"))
        {
            return true;
        }
        if parsed.scheme() == "blob" {
            if let Some(inner) = lower.strip_prefix("blob:") {
                return is_chrome_scheme_uri(inner);
            }
        }
        if parsed.scheme() == "view-source" {
            if let Some(inner) = lower.strip_prefix("view-source:") {
                return is_chrome_scheme_uri(inner);
            }
        }
    }
    false
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn is_allowed_local_file_uri(uri: &str, expected_slot: Option<&str>) -> bool {
    let uri_base = uri.split('#').next().unwrap_or(uri);
    expected_slot.is_some_and(|expected| {
        let exp_base = expected.split('#').next().unwrap_or(expected);
        exp_base.eq_ignore_ascii_case(uri_base) && aether_shield::is_safe_local_file_url(uri)
    })
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Wraps per-site Shield cosmetic/scriptlet delta JS with host verification and a
/// closure-private `WeakMap` + `Symbol` guard so zero `window.__aether*` page-visible globals
/// are ever created (preserving the anti-fingerprinting guarantee).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn wrap_site_delta_script(url: &str, site_js: &str) -> String {
    if site_js.trim().is_empty() {
        return String::new();
    }
    let host = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()));
    let Some(host) = host else {
        return site_js.to_string();
    };
    let key = format!("{host}:{:016x}", fnv1a_64(site_js.as_bytes()));
    let host_json = serde_json::to_string(&host).unwrap_or_else(|_| "\"\"".into());
    let key_json = serde_json::to_string(&key).unwrap_or_else(|_| "\"\"".into());
    format!(
        "(() => {{ try {{ const h = (location.hostname || '').toLowerCase(); if (h !== {host_json}) return; const doc = document; if (!doc) return; const guardKey = Symbol.for({key_json}); if (doc[guardKey]) return; Object.defineProperty(doc, guardKey, {{ value: 1, configurable: false, enumerable: false }}); {site_js} }} catch (_) {{}} }})();"
    )
}

/// Tracks the last `(normalized_url, nav_generation, shield_generation)` evaluated for a tab so
/// `site_cosmetic_delta_script()` runs at most ONCE per navigation across `NavigationStarting`,
/// `SourceChanged`, and `DOMContentLoaded` (while still re-running on SPA URL transitions,
/// reloads, or Shield cosmetic generation changes).
#[derive(Debug, Default)]
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) struct SiteDeltaTracker {
    nav_generation: u64,
    last_injected: Option<(String, u64, u64)>,
}

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
impl SiteDeltaTracker {
    fn normalize_url(url: &str) -> String {
        url.split('#').next().unwrap_or(url).trim().to_string()
    }

    pub(crate) fn begin_navigation(&mut self, url: &str, shield_generation: u64) -> u64 {
        self.nav_generation = self.nav_generation.wrapping_add(1);
        let norm = Self::normalize_url(url);
        self.last_injected = Some((norm, self.nav_generation, shield_generation));
        self.nav_generation
    }

    pub(crate) fn should_inject_for_event(&mut self, url: &str, shield_generation: u64) -> bool {
        let norm = Self::normalize_url(url);
        if norm.is_empty() {
            return false;
        }
        if let Some((ref last_url, last_nav_gen, last_shield_gen)) = self.last_injected {
            if last_nav_gen == self.nav_generation
                && last_shield_gen == shield_generation
                && last_url == &norm
            {
                return false;
            }
        }
        self.last_injected = Some((norm, self.nav_generation, shield_generation));
        true
    }
}

/// Decides how `NewWindowRequested` should route a popup/new-window request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NewWindowPolicy {
    Block,
    AllowOAuthOpener,
    OpenInManagedWindow {
        url: String,
        width: Option<u32>,
        height: Option<u32>,
    },
    OpenInManagedTab {
        url: String,
        activate: bool,
    },
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn should_open_new_window_in_background(
    recent_shift_at_click: Option<bool>,
    ctrl: bool,
    middle: bool,
    shift: bool,
) -> bool {
    recent_shift_at_click.is_some_and(|shift_at_click| !shift_at_click)
        || ((ctrl || middle) && !shift)
}

pub(crate) fn decide_new_window_policy(
    raw_url: &str,
    is_popup: bool,
    popup_width: Option<u32>,
    popup_height: Option<u32>,
    open_in_background: bool,
    user_initiated: bool,
) -> NewWindowPolicy {
    if raw_url.eq_ignore_ascii_case("about:blank") || raw_url.trim().is_empty() {
        return NewWindowPolicy::Block;
    }
    if open_in_background {
        return NewWindowPolicy::OpenInManagedTab {
            url: raw_url.to_string(),
            activate: false,
        };
    }
    if user_initiated && is_trusted_oauth_popup_url(raw_url) {
        return NewWindowPolicy::AllowOAuthOpener;
    }
    if is_popup {
        NewWindowPolicy::OpenInManagedWindow {
            url: raw_url.to_string(),
            width: popup_width.map(|w| w.clamp(480, 1600)),
            height: popup_height.map(|h| h.clamp(360, 1200)),
        }
    } else {
        NewWindowPolicy::OpenInManagedTab {
            url: raw_url.to_string(),
            activate: true,
        }
    }
}

/// Returns `true` when `uri` is a safe external OS protocol URI (such as `sslauncher://`,
/// `zoommtg://`, `mailto:`) that should pass through `NavigationStarting` / `NewWindowRequested`
/// without triggering `aether://error` or opening a blank tab.
pub(crate) fn should_passthrough_external_navigation(uri: &str) -> bool {
    super::permissions::is_launchable_external_protocol_uri(uri)
}

/// Attaches navigation, source-change, DOM-content-loaded, and new-window handlers to a tab WebView2.
///
/// # Safety
/// Must be called on the UI STA thread owning `core` while `core` is a valid initialized `ICoreWebView2`.
#[cfg(target_os = "windows")]
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn attach_navigation_handlers(
    core: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2,
    tab_id: &str,
    window_id: WindowId,
    workspace_id: String,
    is_private: bool,
    initial_scroll_y: Option<u32>,
    allowed_user_local_file: Option<String>,
    shield: Arc<SharedShield>,
    boost_css_map: Arc<Mutex<HashMap<String, String>>>,
    current_top_url: Arc<Mutex<String>>,
    pending_main_nav: Arc<Mutex<super::resource_filter::PendingMainFrameNav>>,
    main_nav_active: Arc<AtomicBool>,
    https_loop_guard: Arc<Mutex<super::resource_filter::HttpsUpgradeLoopGuard>>,
    proxy: EventLoopProxy<UserEvent>,
) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2NavigationCompletedEventArgs2, ICoreWebView2_2,
        COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN,
    };
    use webview2_com::{
        take_pwstr, AddScriptToExecuteOnDocumentCreatedCompletedHandler,
        DOMContentLoadedEventHandler, NavigationCompletedEventHandler,
        NavigationStartingEventHandler, NewWindowRequestedEventHandler, SourceChangedEventHandler,
    };
    use windows::core::{Interface, HSTRING, PWSTR};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, VK_CONTROL, VK_MBUTTON, VK_SHIFT,
    };

    #[derive(Default)]
    struct NavScriptState {
        generation: u64,
        script_id: Option<String>,
    }

    register_tab_workspace_id(tab_id, &workspace_id);
    let pending_nav: Arc<Mutex<(u64, String)>> = Arc::new(Mutex::new((0, String::new())));
    let local_file_slot = get_or_create_local_file_slot(tab_id, allowed_user_local_file);
    let site_delta_tracker: Arc<Mutex<SiteDeltaTracker>> =
        Arc::new(Mutex::new(SiteDeltaTracker::default()));

    // NavigationStarting
    {
        enum NavOutcome {
            Disallow,
            Threat { kind: String, rule: Option<String> },
            Redirect(String),
            Allow { is_http: bool, site_js: String },
        }

        let shield_nav = shield.clone();
        let proxy_nav = proxy.clone();
        let tab_id_nav = tab_id.to_string();
        let top_url_nav = current_top_url.clone();
        let pending_nav_start = pending_nav.clone();
        let pending_main_start = pending_main_nav.clone();
        let main_nav_active_start = main_nav_active.clone();
        let delta_tracker_nav = site_delta_tracker.clone();
        let https_guard = https_loop_guard;
        let nav_script_state = Arc::new(Mutex::new(NavScriptState::default()));

        let nav_handler = NavigationStartingEventHandler::create(Box::new(move |sender, args| {
            let (Some(sender), Some(args)) = (sender, args) else {
                return Ok(());
            };
            let mut uri_raw = PWSTR::null();
            if args.Uri(&mut uri_raw).is_err() {
                return Ok(());
            }
            let uri = take_pwstr(uri_raw);
            if is_chrome_scheme_uri(&uri) {
                let _ = args.SetCancel(true);
                return Ok(());
            }
            if uri.is_empty() || uri.eq_ignore_ascii_case("about:blank") {
                return Ok(());
            }
            if should_passthrough_external_navigation(&uri) {
                let mut nav_id = 0u64;
                let _ = args.NavigationId(&mut nav_id);
                if let Ok(mut pending) = pending_nav_start.lock() {
                    *pending = (nav_id, uri);
                }
                return Ok(());
            }

            let mut nav_id = 0u64;
            let _ = args.NavigationId(&mut nav_id);
            if let Ok(mut pending) = pending_nav_start.lock() {
                *pending = (nav_id, uri.clone());
            }
            let mut is_redirected = windows::core::BOOL(0);
            let _ = args.IsRedirected(&mut is_redirected);
            if let Ok(mut pending_main) = pending_main_start.lock() {
                pending_main.start_navigation(
                    &uri,
                    is_redirected.as_bool(),
                    std::time::Instant::now(),
                );
            }
            main_nav_active_start.store(true, Ordering::Release);

            // Allow ONLY user-initiated safe local file:// URL (and #fragment / reloads on that same file);
            // explicitly disallow any other file: URI rather than falling through to is_url_allowed.
            let outcome = if is_file_scheme_uri(&uri) {
                let allowed_local = local_file_slot
                    .lock()
                    .ok()
                    .map(|g| is_allowed_local_file_uri(&uri, g.as_deref()))
                    .unwrap_or(false);
                if allowed_local {
                    NavOutcome::Allow {
                        is_http: false,
                        site_js: String::new(),
                    }
                } else {
                    NavOutcome::Disallow
                }
            } else {
                let is_http = uri
                    .get(..7)
                    .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
                    || uri
                        .get(..8)
                        .is_some_and(|p| p.eq_ignore_ascii_case("https://"));
                let is_oauth = is_http && is_trusted_oauth_popup_url(&uri);

                shield_nav
                    .lock()
                    .map(|mut g| {
                        if !g.is_url_allowed(&uri) {
                            return NavOutcome::Disallow;
                        }
                        if is_http {
                            if let Some(t) = g.check_main_frame_threat(&uri) {
                                return NavOutcome::Threat {
                                    kind: t.kind,
                                    rule: t.rule,
                                };
                            }
                            if !is_oauth && g.config().enabled {
                                let (clean, stripped) = g.sanitize_url_with_count(&uri);
                                let upgraded_https = uri
                                    .get(..7)
                                    .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
                                    && clean
                                        .get(..8)
                                        .is_some_and(|p| p.eq_ignore_ascii_case("https://"));
                                let allow_upgrade = if upgraded_https {
                                    https_guard
                                        .lock()
                                        .map(|mut hg| {
                                            hg.allow_upgrade_at(&uri, std::time::Instant::now())
                                        })
                                        .unwrap_or(true)
                                } else {
                                    true
                                };
                                if allow_upgrade
                                    && (stripped > 0 || upgraded_https)
                                    && clean != uri
                                    && clean != "about:blank"
                                {
                                    return NavOutcome::Redirect(clean);
                                }
                            }
                            let site_js = g.site_cosmetic_delta_script(&uri);
                            return NavOutcome::Allow {
                                is_http: true,
                                site_js,
                            };
                        }
                        NavOutcome::Allow {
                            is_http: false,
                            site_js: String::new(),
                        }
                    })
                    .unwrap_or(NavOutcome::Disallow)
            };

            match outcome {
                NavOutcome::Disallow => {
                    let _ = args.SetCancel(true);
                    if let Ok(mut pending_main) = pending_main_start.lock() {
                        pending_main.clear();
                    }
                    main_nav_active_start.store(false, Ordering::Release);
                }
                NavOutcome::Threat { kind, rule } => {
                    let _ = args.SetCancel(true);
                    if let Ok(mut pending_main) = pending_main_start.lock() {
                        pending_main.clear();
                    }
                    main_nav_active_start.store(false, Ordering::Release);
                    let _ = proxy_nav.send_event(UserEvent::ShieldBlockedRequest {
                        tab_id: tab_id_nav.clone(),
                        url: uri.clone(),
                        resource_type: "document".to_string(),
                        category: kind,
                        rule_matched: rule.unwrap_or_else(|| "aether:safe-browsing".to_string()),
                        timestamp: aether_core::models::now_millis(),
                    });
                    super::resource_filter::emit_shield_stats_changed_coalesced(&proxy_nav);
                    let _ = proxy_nav.send_event(UserEvent::TabNavigationError {
                        tab_id: tab_id_nav.clone(),
                        url: uri,
                        kind: "blocked".to_string(),
                        code: "SAFE_BROWSING".to_string(),
                    });
                }
                NavOutcome::Redirect(clean_url) => {
                    let _ = args.SetCancel(true);
                    if let Ok(mut pending_main) = pending_main_start.lock() {
                        pending_main.start_navigation(&clean_url, true, std::time::Instant::now());
                    }
                    main_nav_active_start.store(true, Ordering::Release);
                    let _ = sender.Navigate(&HSTRING::from(clean_url));
                    super::resource_filter::emit_shield_stats_changed_coalesced(&proxy_nav);
                }
                NavOutcome::Allow { is_http, site_js } => {
                    if !is_file_scheme_uri(&uri) {
                        if let Ok(mut g) = local_file_slot.lock() {
                            *g = None;
                        }
                    }
                    if is_http {
                        if let Ok(mut top) = top_url_nav.lock() {
                            *top = uri.clone();
                        }
                        let shield_gen =
                            super::resource_filter::current_shield_cosmetic_generation();
                        if let Ok(mut tracker) = delta_tracker_nav.lock() {
                            tracker.begin_navigation(&uri, shield_gen);
                        }
                        let (my_gen, old_id) = nav_script_state
                            .lock()
                            .map(|mut st| {
                                st.generation = st.generation.wrapping_add(1);
                                (st.generation, st.script_id.take())
                            })
                            .unwrap_or((0, None));
                        if let Some(old) = old_id {
                            let _ =
                                sender.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(old));
                        }
                        let wrapped_js = wrap_site_delta_script(&uri, &site_js);
                        if !wrapped_js.is_empty() {
                            let h = HSTRING::from(wrapped_js);
                            let st_cb = nav_script_state.clone();
                            let sender_cb = sender.clone();
                            let done = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(
                                Box::new(move |_hr, id_str| {
                                    if !id_str.is_empty() {
                                        let stale = st_cb
                                            .lock()
                                            .map(|mut st| {
                                                if st.generation == my_gen {
                                                    st.script_id = Some(id_str.clone());
                                                    false
                                                } else {
                                                    true
                                                }
                                            })
                                            .unwrap_or(true);
                                        if stale {
                                            let _ = sender_cb
                                                .RemoveScriptToExecuteOnDocumentCreated(
                                                    &HSTRING::from(id_str),
                                                );
                                        }
                                    }
                                    Ok(())
                                }),
                            );
                            let _ = sender.AddScriptToExecuteOnDocumentCreated(&h, &done);
                        }
                    }
                    let _ = proxy_nav.send_event(UserEvent::TabNavigated {
                        tab_id: tab_id_nav.clone(),
                        url: uri,
                    });
                }
            }
            Ok(())
        }));
        let mut token = 0i64;
        let _ = core.add_NavigationStarting(&nav_handler, &mut token);
    }

    // NavigationCompleted
    {
        let tab_id_nc = tab_id.to_string();
        let proxy_nc = proxy.clone();
        let top_url_nc = current_top_url.clone();
        let pending_nav_done = pending_nav;
        let pending_main_done = pending_main_nav;
        let main_nav_active_done = main_nav_active;
        let pending_scroll = Arc::new(Mutex::new(initial_scroll_y.filter(|&y| y > 0)));
        let nav_completed_handler = NavigationCompletedEventHandler::create(Box::new(
            move |sender, args| {
                let (Some(sender), Some(args)) = (sender, args) else {
                    return Ok(());
                };
                let mut completed_nav_id = 0u64;
                let _ = args.NavigationId(&mut completed_nav_id);
                let (is_superseded, pending_url) = pending_nav_done
                    .lock()
                    .ok()
                    .map(|mut g| {
                        let superseded =
                            should_ignore_superseded_nav_failure(completed_nav_id, g.0);
                        let url = if !superseded && g.0 == completed_nav_id && !g.1.is_empty() {
                            std::mem::take(&mut g.1)
                        } else {
                            String::new()
                        };
                        (superseded, url)
                    })
                    .unwrap_or((false, String::new()));
                let mut is_success = windows::core::BOOL(0);
                let _ = args.IsSuccess(&mut is_success);
                if is_superseded && !is_success.as_bool() {
                    // A newer navigation (such as WebView2's automatic 407 proxy-auth retry or a
                    // redirect) has already started; do not abort the active load or wipe pending state.
                    return Ok(());
                }
                if let Ok(mut pending_main) = pending_main_done.lock() {
                    pending_main.clear();
                }
                main_nav_active_done.store(false, Ordering::Release);
                if should_passthrough_external_navigation(&pending_url) {
                    return Ok(());
                }
                if is_success.as_bool() {
                    let completed_url = if !pending_url.is_empty() {
                        pending_url
                    } else {
                        let mut src_raw = PWSTR::null();
                        if sender.Source(&mut src_raw).is_ok() {
                            take_pwstr(src_raw)
                        } else {
                            String::new()
                        }
                    };
                    if !completed_url.is_empty()
                        && !completed_url.eq_ignore_ascii_case("about:blank")
                    {
                        if let Some(y) = pending_scroll.lock().ok().and_then(|mut g| g.take()) {
                            let script = format!(
                                "(() => {{ try {{ requestAnimationFrame(() => window.scrollTo(0, {y})); setTimeout(() => window.scrollTo(0, {y}), 120); }} catch (_) {{}} }})()"
                            );
                            let _ = sender.ExecuteScript(&HSTRING::from(script), None);
                        }
                    }
                    return Ok(());
                }
                let mut status = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
                let _ = args.WebErrorStatus(&mut status);
                let mut http_status: i32 = 0;
                if let Ok(args2) = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
                    let _ = args2.HttpStatusCode(&mut http_status);
                }
                if should_suppress_error_page_for_http_response(status.0, http_status) {
                    return Ok(());
                }
                let Some((kind, code)) = map_web_error_status_code(status.0) else {
                    return Ok(());
                };
                let mut src_raw = PWSTR::null();
                let src_url = if sender.Source(&mut src_raw).is_ok() {
                    take_pwstr(src_raw)
                } else {
                    String::new()
                };
                let failed_url = if !pending_url.is_empty() {
                    pending_url
                } else if !src_url.is_empty()
                    && !src_url.eq_ignore_ascii_case("about:blank")
                    && !src_url.starts_with("data:")
                {
                    src_url
                } else {
                    top_url_nc.lock().map(|g| g.clone()).unwrap_or_default()
                };
                if failed_url.is_empty()
                    || failed_url.eq_ignore_ascii_case("about:blank")
                    || failed_url.starts_with(aether_core::models::INTERNAL_PROTOCOL)
                    || should_passthrough_external_navigation(&failed_url)
                {
                    return Ok(());
                }
                let _ = proxy_nc.send_event(UserEvent::TabNavigationError {
                    tab_id: tab_id_nc.clone(),
                    url: failed_url,
                    kind: kind.to_string(),
                    code: code.to_string(),
                });
                Ok(())
            },
        ));
        let mut token = 0i64;
        let _ = core.add_NavigationCompleted(&nav_completed_handler, &mut token);
    }

    // SourceChanged (SPA pushState/replaceState URL changes)
    {
        let shield_src = shield.clone();
        let top_url_src = current_top_url;
        let tab_id_src = tab_id.to_string();
        let proxy_src = proxy.clone();
        let delta_tracker_src = site_delta_tracker.clone();
        let src_handler = SourceChangedEventHandler::create(Box::new(move |sender, _args| {
            let Some(sender) = sender else {
                return Ok(());
            };
            let mut src_raw = PWSTR::null();
            if sender.Source(&mut src_raw).is_ok() {
                let current_url = take_pwstr(src_raw);
                if current_url
                    .get(..7)
                    .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
                    || current_url
                        .get(..8)
                        .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
                {
                    let changed = if let Ok(mut top) = top_url_src.lock() {
                        if *top != current_url {
                            *top = current_url.clone();
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if changed {
                        let _ = proxy_src.send_event(UserEvent::TabNavigated {
                            tab_id: tab_id_src.clone(),
                            url: current_url.clone(),
                        });
                    }
                    let shield_gen = super::resource_filter::current_shield_cosmetic_generation();
                    let should_inject = delta_tracker_src
                        .lock()
                        .map(|mut t| t.should_inject_for_event(&current_url, shield_gen))
                        .unwrap_or(false);
                    if should_inject {
                        let site_js = shield_src
                            .read()
                            .map(|g| g.site_cosmetic_delta_script(&current_url))
                            .unwrap_or_default();
                        let wrapped_js = wrap_site_delta_script(&current_url, &site_js);
                        if !wrapped_js.is_empty() {
                            let _ = sender.ExecuteScript(&HSTRING::from(wrapped_js), None);
                        }
                    }
                }
            }
            Ok(())
        }));
        let mut token = 0i64;
        let _ = core.add_SourceChanged(&src_handler, &mut token);
    }

    // DOMContentLoaded (site cosmetics fallback + Site Boost CSS)
    if let Ok(core2) = core.cast::<ICoreWebView2_2>() {
        let shield_dom = shield.clone();
        let boosts_dom = boost_css_map;
        let delta_tracker_dom = site_delta_tracker;
        let dom_handler = DOMContentLoadedEventHandler::create(Box::new(move |sender, _args| {
            let Some(sender) = sender else {
                return Ok(());
            };
            let mut src_raw = PWSTR::null();
            if sender.Source(&mut src_raw).is_ok() {
                let current_url = take_pwstr(src_raw);
                if !current_url.is_empty() {
                    let is_http = current_url
                        .get(..7)
                        .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
                        || current_url
                            .get(..8)
                            .is_some_and(|p| p.eq_ignore_ascii_case("https://"));
                    if is_http {
                        let shield_gen =
                            super::resource_filter::current_shield_cosmetic_generation();
                        let should_inject = delta_tracker_dom
                            .lock()
                            .map(|mut t| t.should_inject_for_event(&current_url, shield_gen))
                            .unwrap_or(false);
                        if should_inject {
                            if let Ok(guard) = shield_dom.read() {
                                let site_js = guard.site_cosmetic_delta_script(&current_url);
                                let wrapped_js = wrap_site_delta_script(&current_url, &site_js);
                                if !wrapped_js.is_empty() {
                                    let _ = sender.ExecuteScript(&HSTRING::from(wrapped_js), None);
                                }
                            }
                        }
                    }
                    if let Ok(parsed) = url::Url::parse(&current_url) {
                        let origin = parsed.origin().ascii_serialization();
                        let boost_css =
                            boosts_dom.lock().ok().and_then(|m| m.get(&origin).cloned());
                        if let Some(css) = boost_css {
                            if !css.trim().is_empty() {
                                let boost_js = build_site_boost_script(&css);
                                let _ = sender.ExecuteScript(&HSTRING::from(boost_js), None);
                            }
                        }
                    }
                }
            }
            Ok(())
        }));
        let mut token = 0i64;
        let _ = core2.add_DOMContentLoaded(&dom_handler, &mut token);
    }

    // NewWindowRequested: never SetHandled(false) for arbitrary popups; manage in Aether tabs/windows
    {
        let tab_id_nw = tab_id.to_string();
        let proxy_nw = proxy;
        let shield_nw = shield;
        let nw_handler = NewWindowRequestedEventHandler::create(Box::new(move |sender, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut uri_raw = PWSTR::null();
            if args.Uri(&mut uri_raw).is_ok() {
                let raw_url = take_pwstr(uri_raw);
                if is_chrome_scheme_uri(&raw_url) {
                    let _ = args.SetHandled(true);
                    return Ok(());
                }
                if raw_url.is_empty() {
                    let _ = args.SetHandled(true);
                    return Ok(());
                }
                if should_passthrough_external_navigation(&raw_url) {
                    let _ = args.SetHandled(true);
                    if let Some(ref core_sender) = sender {
                        let mut src_raw = PWSTR::null();
                        let source_url = if core_sender.Source(&mut src_raw).is_ok() {
                            take_pwstr(src_raw)
                        } else {
                            String::new()
                        };
                        super::permissions::handle_external_uri_from_new_window(
                            core_sender.as_raw() as usize,
                            &source_url,
                            &raw_url,
                            is_private,
                        );
                    }
                    return Ok(());
                }

                let allowed = shield_nw
                    .read()
                    .map(|g| g.is_url_allowed(&raw_url))
                    .unwrap_or(false);
                if !allowed {
                    let _ = args.SetHandled(true);
                    return Ok(());
                }

                let popup_threat = shield_nw
                    .read()
                    .ok()
                    .and_then(|g| g.check_main_frame_threat(&raw_url));
                if let Some(t) = popup_threat {
                    let _ = args.SetHandled(true);
                    let _ = proxy_nw.send_event(UserEvent::ShieldBlockedRequest {
                        tab_id: tab_id_nw.clone(),
                        url: raw_url,
                        resource_type: "document".to_string(),
                        category: t.kind,
                        rule_matched: t.rule.unwrap_or_else(|| "aether:safe-browsing".to_string()),
                        timestamp: aether_core::models::now_millis(),
                    });
                    super::resource_filter::emit_shield_stats_changed_coalesced(&proxy_nw);
                    return Ok(());
                }

                let mut user_initiated = windows::core::BOOL(0);
                let _ = args.IsUserInitiated(&mut user_initiated);
                let is_user_initiated = user_initiated.as_bool();
                if !is_user_initiated {
                    let block_popup = shield_nw
                        .read()
                        .map(|g| {
                            if g.config().enabled && g.config().block_popups {
                                g.record_popup_blocked();
                                true
                            } else {
                                false
                            }
                        })
                        .unwrap_or(false);
                    if block_popup {
                        let _ = args.SetHandled(true);
                        super::resource_filter::emit_shield_stats_changed_coalesced(&proxy_nw);
                        return Ok(());
                    }
                }

                let mut is_popup = false;
                let mut popup_w = None;
                let mut popup_h = None;
                if let Ok(features) = args.WindowFeatures() {
                    let mut has_size = windows::core::BOOL(0);
                    let mut has_pos = windows::core::BOOL(0);
                    let _ = features.HasSize(&mut has_size);
                    let _ = features.HasPosition(&mut has_pos);
                    is_popup = has_size.as_bool() || has_pos.as_bool();
                    if has_size.as_bool() {
                        let (mut w, mut h) = (0u32, 0u32);
                        if features.Width(&mut w).is_ok() && w > 0 {
                            popup_w = Some(w);
                        }
                        if features.Height(&mut h).is_ok() && h > 0 {
                            popup_h = Some(h);
                        }
                    }
                }

                let clean_url = shield_nw
                    .lock()
                    .map(|mut g| g.sanitize_url(&raw_url))
                    .unwrap_or(raw_url);
                let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
                let middle = (GetKeyState(VK_MBUTTON.0 as i32) as u16 & 0x8000) != 0;
                let recent = take_recent_background_link_click(&tab_id_nw);
                let open_in_background =
                    should_open_new_window_in_background(recent, ctrl, middle, shift);

                match decide_new_window_policy(
                    &clean_url,
                    is_popup,
                    popup_w,
                    popup_h,
                    open_in_background,
                    is_user_initiated,
                ) {
                    NewWindowPolicy::AllowOAuthOpener => {
                        if let Ok(deferral) = args.GetDeferral() {
                            let request_id = uuid::Uuid::new_v4().to_string();
                            if oauth_popups::store_pending_oauth_popup(
                                request_id.clone(),
                                tab_id_nw.clone(),
                                args.clone(),
                                deferral,
                            ) {
                                if proxy_nw
                                    .send_event(UserEvent::OpenOAuthPopup {
                                        request_id: request_id.clone(),
                                        source_tab_id: tab_id_nw.clone(),
                                        url: clean_url,
                                    })
                                    .is_err()
                                {
                                    let _ = complete_oauth_popup(&request_id, None);
                                }
                            } else {
                                let _ = args.SetHandled(true);
                            }
                        } else {
                            let _ = args.SetHandled(true);
                            let _ = proxy_nw.send_event(UserEvent::OpenNewTab {
                                url: clean_url,
                                source_tab_id: tab_id_nw.clone(),
                                activate: true,
                            });
                        }
                    }
                    NewWindowPolicy::Block => {
                        let _ = args.SetHandled(true);
                    }
                    NewWindowPolicy::OpenInManagedWindow { url, width, height } => {
                        let _ = args.SetHandled(true);
                        let current_ws = workspace_id_for_tab(&tab_id_nw)
                            .unwrap_or_else(|| workspace_id.clone());
                        let _ = proxy_nw.send_event(UserEvent::CreateWindow {
                            payload: crate::browser::DetachedWindowPayload {
                                url: Some(url),
                                workspace_id: Some(current_ws),
                                is_private: Some(is_private),
                                width,
                                height,
                                size_is_logical: true,
                                ..Default::default()
                            },
                            source_window_id: Some(
                                crate::webview2_hooks::accelerators::window_id_for_tab(&tab_id_nw)
                                    .unwrap_or(window_id),
                            ),
                        });
                    }
                    NewWindowPolicy::OpenInManagedTab { url, activate } => {
                        let _ = args.SetHandled(true);
                        let _ = proxy_nw.send_event(UserEvent::OpenNewTab {
                            url,
                            source_tab_id: tab_id_nw.clone(),
                            activate,
                        });
                    }
                }
            }
            Ok(())
        }));
        let mut token = 0i64;
        let _ = core.add_NewWindowRequested(&nw_handler, &mut token);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_window_policy_never_passes_arbitrary_popups_to_unhooked_edge() {
        assert_eq!(
            decide_new_window_policy(
                "https://evil.example/pop",
                true,
                Some(500),
                Some(400),
                false,
                true
            ),
            NewWindowPolicy::OpenInManagedWindow {
                url: "https://evil.example/pop".into(),
                width: Some(500),
                height: Some(400),
            }
        );
        assert_eq!(
            decide_new_window_policy("about:blank", true, Some(500), Some(400), false, true),
            NewWindowPolicy::Block
        );
        assert_eq!(
            decide_new_window_policy(
                "https://accounts.google.com/o/oauth2/v2/auth",
                true,
                Some(500),
                Some(600),
                false,
                true
            ),
            NewWindowPolicy::AllowOAuthOpener
        );
        // Non-user-initiated OAuth popups must NEVER get AllowOAuthOpener
        assert_eq!(
            decide_new_window_policy(
                "https://accounts.google.com/o/oauth2/v2/auth",
                true,
                Some(500),
                Some(600),
                false,
                false
            ),
            NewWindowPolicy::OpenInManagedWindow {
                url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
                width: Some(500),
                height: Some(600),
            }
        );
    }

    #[test]
    fn file_scheme_gate_requires_matching_local_file_slot() {
        assert!(is_file_scheme_uri("file:///C:/Users/test/doc.html"));
        assert!(is_file_scheme_uri("FILE:/C:/Windows/win.ini"));
        assert!(!is_file_scheme_uri("https://example.com/file://test"));

        assert!(!is_allowed_local_file_uri(
            "file:///C:/Users/test/doc.html",
            None
        ));
        assert!(!is_allowed_local_file_uri(
            "file:///C:/Users/test/other.html",
            Some("file:///C:/Users/test/doc.html")
        ));
        assert!(is_allowed_local_file_uri(
            "file:///C:/Users/test/doc.html#section2",
            Some("file:///C:/Users/test/doc.html")
        ));
    }

    #[test]
    fn wrap_site_delta_script_guards_host_with_zero_page_visible_globals() {
        assert!(wrap_site_delta_script("https://example.com", "   ").is_empty());
        let wrapped =
            wrap_site_delta_script("https://WWW.Example.com/watch?v=1", "console.log(1);");
        assert!(wrapped.contains("if (h !== \"www.example.com\") return;"));
        assert!(wrapped.contains("Symbol.for("));
        assert!(wrapped.contains("if (doc[guardKey]) return;"));
        assert!(wrapped.contains("Object.defineProperty(doc, guardKey"));
        assert!(!wrapped.contains("new WeakMap()"));
        assert!(wrapped.contains("console.log(1);"));
        assert!(!wrapped.contains("window.__aether"));
        assert!(!wrapped.contains("__aetherSiteDeltaKey"));
        assert!(!wrapped.contains("__aether"));

        let same_again = wrap_site_delta_script("https://www.example.com/other", "console.log(1);");
        assert_eq!(wrapped, same_again);
    }

    #[test]
    fn site_delta_tracker_deduplicates_across_nav_source_and_dom_ready() {
        let mut tracker = SiteDeltaTracker::default();
        let gen1 = tracker.begin_navigation("https://www.youtube.com/watch?v=1", 1);
        assert_eq!(gen1, 1);

        // SourceChanged and DOMContentLoaded for the same navigation & generation skip injection.
        assert!(!tracker.should_inject_for_event("https://www.youtube.com/watch?v=1", 1));
        assert!(!tracker.should_inject_for_event("https://www.youtube.com/watch?v=1#t=30", 1));

        // SPA URL transition triggers a single injection for the new URL, then deduplicates.
        assert!(tracker.should_inject_for_event("https://www.youtube.com/watch?v=2", 1));
        assert!(!tracker.should_inject_for_event("https://www.youtube.com/watch?v=2", 1));

        // Shield cosmetic config generation bump triggers a fresh injection once.
        assert!(tracker.should_inject_for_event("https://www.youtube.com/watch?v=2", 2));
        assert!(!tracker.should_inject_for_event("https://www.youtube.com/watch?v=2", 2));

        // Reload / new NavigationStarting bumps nav generation and deduplicates follow-up events.
        let gen2 = tracker.begin_navigation("https://www.youtube.com/watch?v=2", 2);
        assert_eq!(gen2, 2);
        assert!(!tracker.should_inject_for_event("https://www.youtube.com/watch?v=2", 2));
    }

    #[test]
    fn reset_allowed_local_file_clears_slot_while_preserving_shared_arc() {
        let tab_id = format!("tab-local-reset-{}", uuid::Uuid::new_v4());
        let shared_slot = super::get_or_create_local_file_slot(
            &tab_id,
            Some("file:///C:/Users/test/doc.html".to_string()),
        );
        assert!(is_allowed_local_file_uri(
            "file:///C:/Users/test/doc.html",
            shared_slot.lock().unwrap().as_deref()
        ));

        // Navigating to https:// clears the slot in place so the existing NavigationStarting
        // closure's Arc immediately rejects subsequent file:// navigations.
        super::reset_allowed_local_file_for_tab(&tab_id);
        assert!(!is_allowed_local_file_uri(
            "file:///C:/Users/test/doc.html",
            shared_slot.lock().unwrap().as_deref()
        ));

        // Subsequent explicit user file:// open updates the same shared Arc
        super::set_allowed_local_file_for_tab(
            &tab_id,
            Some("file:///C:/Users/test/next.html".to_string()),
        );
        assert!(is_allowed_local_file_uri(
            "file:///C:/Users/test/next.html",
            shared_slot.lock().unwrap().as_deref()
        ));

        super::clear_allowed_local_file_for_tab(&tab_id);
        assert!(shared_slot.lock().unwrap().is_none());
    }

    #[test]
    fn superseded_nav_failure_guard_ignores_stale_pre_retry_navigations() {
        // Stale nav_id=3 superseded by nav_id=4 retry must NOT emit TabNavigationError
        assert!(super::should_ignore_superseded_nav_failure(3, 4));
        // Current active navigation failing emits TabNavigationError normally
        assert!(!super::should_ignore_superseded_nav_failure(4, 4));
        // Zero/untracked navigation IDs never suppress real error pages
        assert!(!super::should_ignore_superseded_nav_failure(0, 4));
        assert!(!super::should_ignore_superseded_nav_failure(3, 0));
    }

    #[test]
    fn is_chrome_scheme_uri_blocks_privileged_chrome_origins_and_wrappers() {
        assert!(is_chrome_scheme_uri("aether-chrome://localhost/index.html"));
        assert!(is_chrome_scheme_uri("AETHER-CHROME://localhost/settings"));
        assert!(is_chrome_scheme_uri("  aether-chrome:index.html "));
        assert!(is_chrome_scheme_uri(
            "https://aether-chrome.localhost/index.html"
        ));
        assert!(is_chrome_scheme_uri("http://aether-chrome.localhost/"));
        assert!(is_chrome_scheme_uri("blob:aether-chrome://localhost/123"));
        assert!(is_chrome_scheme_uri(
            "view-source:aether-chrome://localhost/index.html"
        ));

        assert!(!is_chrome_scheme_uri("https://example.com/"));
        assert!(!is_chrome_scheme_uri(
            "https://aether-chrome.localhost.evil.com/index.html"
        ));
        assert!(!is_chrome_scheme_uri(
            "https://evil.com/?redirect=aether-chrome://localhost/index.html"
        ));
        assert!(!is_chrome_scheme_uri("aether://newtab"));
        assert!(!is_chrome_scheme_uri("about:blank"));
        assert!(!is_chrome_scheme_uri(""));
    }

    #[test]
    fn external_navigation_passthrough_allows_safe_protocols_and_rejects_web_or_blocked() {
        assert!(should_passthrough_external_navigation(
            "sslauncher://launch?token=abc"
        ));
        assert!(should_passthrough_external_navigation(
            "zoommtg://zoom.us/join?confno=123"
        ));
        assert!(should_passthrough_external_navigation(
            "mailto:user@example.com"
        ));

        assert!(!should_passthrough_external_navigation(
            "https://example.com"
        ));
        assert!(!should_passthrough_external_navigation(
            "http://localhost:8080"
        ));
        assert!(!should_passthrough_external_navigation(
            "file:///C:/Windows/win.ini"
        ));
        assert!(!should_passthrough_external_navigation("ms-msdt:/id"));
        assert!(!should_passthrough_external_navigation(
            "javascript:alert(1)"
        ));
        assert!(!should_passthrough_external_navigation(
            "aether-chrome://localhost/index.html"
        ));
    }

    #[test]
    fn recent_background_link_click_tracks_shift_consumes_once_expires_and_clears() {
        let tab_id = format!("tab-bg-click-{}", uuid::Uuid::new_v4());
        let t0 = Instant::now();

        // Record middle-click without shift, then consume within 900ms TTL.
        super::record_recent_background_link_click_at(&tab_id, false, t0);
        assert_eq!(
            super::take_recent_background_link_click_at(&tab_id, t0 + Duration::from_millis(120)),
            Some(false)
        );
        // Consumed once -> second take returns None.
        assert_eq!(
            super::take_recent_background_link_click_at(&tab_id, t0 + Duration::from_millis(130)),
            None
        );

        // Shift+middle-click records shift_held = true.
        super::record_recent_background_link_click_at(&tab_id, true, t0);
        assert_eq!(
            super::take_recent_background_link_click_at(&tab_id, t0 + Duration::from_millis(900)),
            Some(true)
        );

        // Expired after >900ms returns None.
        super::record_recent_background_link_click_at(&tab_id, false, t0);
        assert_eq!(
            super::take_recent_background_link_click_at(&tab_id, t0 + Duration::from_millis(901)),
            None
        );

        // clear_recent_background_link_click removes pending click immediately.
        super::record_recent_background_link_click_at(&tab_id, false, t0);
        super::clear_recent_background_link_click(&tab_id);
        assert_eq!(
            super::take_recent_background_link_click_at(&tab_id, t0 + Duration::from_millis(10)),
            None
        );
    }

    #[test]
    fn background_link_click_and_policy_force_background_tab_even_for_oauth_or_popup() {
        // Middle-click released before NewWindowRequested: VK_MBUTTON is false, recent is Some(false).
        assert!(super::should_open_new_window_in_background(
            Some(false),
            false,
            false,
            false
        ));
        // Shift+middle-click opens in foreground even after button release.
        assert!(!super::should_open_new_window_in_background(
            Some(true),
            false,
            false,
            false
        ));
        // Normal left click without modifiers opens in foreground.
        assert!(!super::should_open_new_window_in_background(
            None, false, false, false
        ));
        // Direct Ctrl+click fallback still works.
        assert!(super::should_open_new_window_in_background(
            None, true, false, false
        ));

        // OAuth-looking URL opened in background must NOT hijack focus via AllowOAuthOpener.
        assert_eq!(
            decide_new_window_policy(
                "https://accounts.google.com/o/oauth2/v2/auth",
                true,
                Some(500),
                Some(600),
                true,
                true
            ),
            NewWindowPolicy::OpenInManagedTab {
                url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
                activate: false,
            }
        );

        // Popup window request with open_in_background=true also opens as a background tab.
        assert_eq!(
            decide_new_window_policy(
                "https://example.com/article",
                true,
                Some(640),
                Some(480),
                true,
                true
            ),
            NewWindowPolicy::OpenInManagedTab {
                url: "https://example.com/article".into(),
                activate: false,
            }
        );
    }
}
