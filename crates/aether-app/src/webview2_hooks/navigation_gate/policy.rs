use aether_core::models::INTERNAL_ERROR_URL;
use std::time::{Duration, Instant};

/// `COREWEBVIEW2_WEB_ERROR_STATUS_VALID_PROXY_AUTHENTICATION_REQUIRED`.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) const WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED: i32 = 18;

#[cfg(target_os = "windows")]
const _: () = assert!(
    WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED
        == webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_WEB_ERROR_STATUS_VALID_PROXY_AUTHENTICATION_REQUIRED.0
);

/// Maximum window after the first answered local proxy 407 challenge in which WebView2's
/// transient `VALID_PROXY_AUTHENTICATION_REQUIRED` completion is suppressed while its
/// automatic authenticated retry completes. This window is fixed from the first answer
/// and does not slide on repeated challenges.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) const LOCAL_PROXY_AUTH_SUPPRESS_WINDOW: Duration = Duration::from_secs(5);

/// Bounded fallback timeout after suppressing a transient 407 completion so the tab never
/// hangs indefinitely if WebView2 never fires a follow-up `NavigationStarting` or `NavigationCompleted`.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) const LOCAL_PROXY_AUTH_FALLBACK_TIMEOUT: Duration = Duration::from_millis(2500);

/// Bounded cap of suppressed transient 407 completions per answered challenge window
/// so rejected or looping credentials always fail closed to the error page.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) const MAX_SUPPRESSED_PROXY_AUTH_COMPLETIONS: u8 = 2;

/// Tracks answered local-proxy `BasicAuthenticationRequested` challenges so WebView2's
/// transient `NavigationCompleted(WebErrorStatus=18)` on the initial 407 attempt does not
/// tear down the WebView2 controller (especially ephemeral InPrivate profiles) before the
/// automatic authenticated retry completes, while still failing closed on real auth failures.
#[derive(Debug, Default)]
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) struct LocalProxyAuthRetryState {
    window_started_at: Option<Instant>,
    active_nav_id: Option<u64>,
    pending_nav_id: Option<u64>,
    suppressed_in_window: u8,
}

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
impl LocalProxyAuthRetryState {
    pub(crate) fn reset(&mut self) {
        self.window_started_at = None;
        self.active_nav_id = None;
        self.pending_nav_id = None;
        self.suppressed_in_window = 0;
    }

    pub(crate) fn note_main_frame_nav_starting(&mut self, nav_id: u64, is_user_initiated: bool) {
        if is_user_initiated {
            // Fresh user-initiated navigation gets a clean suppression budget (no retry starvation).
            self.reset();
        }
        self.active_nav_id = (nav_id != 0).then_some(nav_id);
    }

    /// Arms suppression only when a main-frame navigation is currently active, ignoring
    /// background subresource-only 407 challenges for unrelated navigations.
    pub(crate) fn record_answered_for_active_nav(&mut self) -> bool {
        self.record_answered_for_active_nav_at(Instant::now())
    }

    pub(crate) fn record_answered_for_active_nav_at(&mut self, now: Instant) -> bool {
        let Some(active_nav_id) = self.active_nav_id else {
            return false;
        };
        self.record_answered_scoped_at(Some(active_nav_id), now);
        true
    }

    #[cfg(test)]
    pub(crate) fn record_answered_at(&mut self, now: Instant) {
        self.record_answered_scoped_at(self.active_nav_id, now);
    }

    fn record_answered_scoped_at(&mut self, nav_id: Option<u64>, now: Instant) {
        let window_expired = self
            .window_started_at
            .is_none_or(|start| now.saturating_duration_since(start) > LOCAL_PROXY_AUTH_SUPPRESS_WINDOW);
        if window_expired {
            self.window_started_at = Some(now);
            self.suppressed_in_window = 0;
            self.pending_nav_id = nav_id;
        } else if self.pending_nav_id.is_none() {
            self.pending_nav_id = nav_id;
        }
    }

    #[cfg(test)]
    pub(crate) fn should_suppress_nav_failure_at(
        &mut self,
        web_error_status_raw: i32,
        now: Instant,
    ) -> bool {
        self.should_suppress_nav_failure_for_nav_at(web_error_status_raw, None, now)
    }

    pub(crate) fn should_suppress_nav_failure_for_nav(
        &mut self,
        web_error_status_raw: i32,
        completed_nav_id: u64,
    ) -> bool {
        let cid = (completed_nav_id != 0).then_some(completed_nav_id);
        self.should_suppress_nav_failure_for_nav_at(web_error_status_raw, cid, Instant::now())
    }

    pub(crate) fn should_suppress_nav_failure_for_nav_at(
        &mut self,
        web_error_status_raw: i32,
        completed_nav_id: Option<u64>,
        now: Instant,
    ) -> bool {
        if web_error_status_raw != WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED {
            // Reset on any terminal non-407 failure so stale retry state cannot linger.
            self.reset();
            return false;
        }
        let Some(window_started_at) = self.window_started_at else {
            return false;
        };
        if now.saturating_duration_since(window_started_at) > LOCAL_PROXY_AUTH_SUPPRESS_WINDOW {
            self.reset();
            return false;
        }
        if let (Some(scoped_nav_id), Some(cid)) = (self.pending_nav_id, completed_nav_id) {
            if scoped_nav_id != cid {
                return false;
            }
        }
        if self.suppressed_in_window >= MAX_SUPPRESSED_PROXY_AUTH_COMPLETIONS {
            return false;
        }
        self.suppressed_in_window = self.suppressed_in_window.saturating_add(1);
        true
    }

    pub(crate) fn note_navigation_succeeded(&mut self) {
        self.reset();
    }

    pub(crate) fn note_navigation_finished(&mut self) {
        self.reset();
    }
}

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
    uri.trim()
        .split(':')
        .next()
        .is_some_and(|s| s.eq_ignore_ascii_case("file"))
}

/// Returns `true` when `uri` targets a privileged or local scheme (`file://`, `aether://`,
/// `aether-chrome://`, or `blob:`/`view-source:`/`filesystem:` wrappers around them) that must
/// ALWAYS be blocked inside subframes.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn is_blocked_subframe_scheme(uri: &str) -> bool {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return false;
    }
    if is_chrome_scheme_uri(trimmed) || is_file_scheme_uri(trimmed) {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("aether:") {
        return true;
    }
    if let Some(inner) = lower
        .strip_prefix("blob:")
        .or_else(|| lower.strip_prefix("view-source:"))
        .or_else(|| lower.strip_prefix("filesystem:"))
    {
        return is_blocked_subframe_scheme(inner);
    }
    false
}

/// Returns `true` when `uri` targets the privileged `aether-chrome` scheme or its rewritten
/// `aether-chrome.localhost` origin (including nested `blob:` / `view-source:` / `filesystem:`
/// wrappers). Untrusted web tabs must ALWAYS reject these URIs regardless of Shield configuration.
pub fn is_chrome_scheme_uri(uri: &str) -> bool {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("aether-chrome:")
        || lower.starts_with("blob:aether-chrome:")
        || lower.starts_with("view-source:aether-chrome:")
        || lower.starts_with("filesystem:aether-chrome:")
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
        if let Some(inner) = lower
            .strip_prefix("blob:")
            .or_else(|| lower.strip_prefix("view-source:"))
            .or_else(|| lower.strip_prefix("filesystem:"))
        {
            return is_chrome_scheme_uri(inner);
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

fn site_delta_process_salt() -> &'static str {
    static SALT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SALT.get_or_init(|| uuid::Uuid::new_v4().simple().to_string())
        .as_str()
}

/// Wraps per-site Shield cosmetic/scriptlet delta JS with host verification and a
/// process-salted CSPRNG non-enumerable guard key so neither `Symbol.for(...)` nor any
/// `window.__aether*` page-visible global is ever created (preserving anti-fingerprinting).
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
    let salted = format!("{}:{host}:{}", site_delta_process_salt(), site_js);
    let key = format!("_d{:016x}", fnv1a_64(salted.as_bytes()));
    let host_json = serde_json::to_string(&host).unwrap_or_else(|_| "\"\"".into());
    let key_json = serde_json::to_string(&key).unwrap_or_else(|_| "\"\"".into());
    format!(
        "(() => {{ try {{ const h = (location.hostname || '').toLowerCase(); if (h !== {host_json}) return; const doc = document; if (!doc) return; const guardKey = {key_json}; if (Object.prototype.hasOwnProperty.call(doc, guardKey)) return; Object.defineProperty(doc, guardKey, {{ value: 1, configurable: false, enumerable: false }}); {site_js} }} catch (_) {{}} }})();"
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
    super::super::permissions::is_launchable_external_protocol_uri(uri)
}
