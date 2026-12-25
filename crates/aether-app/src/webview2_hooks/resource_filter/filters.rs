//! Request classification, Shield stats coalescing, HTTPS upgrade loop guard, and nav tracking.

use crate::events::UserEvent;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tao::event_loop::EventLoopProxy;

pub(super) static GLOBAL_SHIELD_ENABLED: AtomicBool = AtomicBool::new(true);
static SHIELD_COSMETIC_GENERATION: AtomicU64 = AtomicU64::new(1);

/// Narrow `WebResourceRequested` URI filters so `data:`, `blob:`, and `about:` subresources
/// never cross the Chromium-to-Rust COM STA boundary.
///
/// # WebView2 COM Limitation
/// `ICoreWebView2::AddWebResourceRequestedFilter` only reliably intercepts `http://`, `https://`,
/// and registered custom schemes; `ws://` / `wss://` WebSocket upgrade traffic is not exposed
/// across all WebView2 runtimes and cannot be reliably filtered or stripped here. WebSocket
/// leak/exfiltration protection on tunneled lanes relies on the local proxy layer and CSP rules.
pub(crate) const WEB_RESOURCE_FILTER_PATTERNS: &[&str] =
    &["http://*", "https://*", "aether-chrome://*"];

/// Coalescing window matching `BrowserEngine`'s `COALESCE_WINDOW` (250 ms).
pub(crate) const SHIELD_STATS_COALESCE_WINDOW: Duration = Duration::from_millis(250);

/// Two-shot coalescer for `UserEvent::ShieldStatsChanged`: emits immediately on the first event
/// in a window, emits at most one trailing event to arm `BrowserEngine`'s dirty-flag flush, and
/// drops all intermediate burst notifications during the same 250 ms window.
#[derive(Debug, Default)]
pub(crate) struct ShieldStatsCoalescer {
    window_start: Option<Instant>,
    trailing_armed: bool,
}

impl ShieldStatsCoalescer {
    pub(crate) fn should_emit_at(&mut self, now: Instant) -> bool {
        match self.window_start {
            Some(start) if now.saturating_duration_since(start) < SHIELD_STATS_COALESCE_WINDOW => {
                if !self.trailing_armed {
                    self.trailing_armed = true;
                    true
                } else {
                    false
                }
            }
            _ => {
                self.window_start = Some(now);
                self.trailing_armed = false;
                true
            }
        }
    }
}

static SHIELD_STATS_COALESCER: LazyLock<Mutex<ShieldStatsCoalescer>> =
    LazyLock::new(|| Mutex::new(ShieldStatsCoalescer::default()));

#[cfg(target_os = "windows")]
pub(crate) fn emit_shield_stats_changed_coalesced(proxy: &EventLoopProxy<UserEvent>) {
    let should_send = SHIELD_STATS_COALESCER
        .lock()
        .map(|mut c| c.should_emit_at(Instant::now()))
        .unwrap_or(true);
    if should_send {
        let _ = proxy.send_event(UserEvent::ShieldStatsChanged);
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn current_shield_cosmetic_generation() -> u64 {
    SHIELD_COSMETIC_GENERATION.load(Ordering::Acquire)
}

#[cfg(target_os = "windows")]
pub(crate) fn bump_shield_cosmetic_generation() {
    SHIELD_COSMETIC_GENERATION.fetch_add(1, Ordering::AcqRel);
}

pub fn set_shield_enabled_hint(enabled: bool) {
    GLOBAL_SHIELD_ENABLED.store(enabled, Ordering::Release);
}

#[cfg(test)]
pub fn shield_enabled_hint() -> bool {
    GLOBAL_SHIELD_ENABLED.load(Ordering::Acquire)
}

/// Returns `true` for `data:`, `blob:`, and `about:` URIs that never hit the network
/// and can bypass `WebResourceRequested` COM header/source inspection.
pub(crate) fn is_fast_bypass_uri(uri: &str) -> bool {
    let bytes = uri.as_bytes();
    let starts_icase = |prefix: &[u8]| -> bool {
        bytes.len() >= prefix.len() && bytes[..prefix.len()].eq_ignore_ascii_case(prefix)
    };
    starts_icase(b"data:") || starts_icase(b"blob:") || starts_icase(b"about:")
}

/// Returns `true` when a subresource request is heavy media/video eligible for Eco `block_heavy_media`.
pub(crate) fn is_heavy_media_request(res_type: &str, uri: &str) -> bool {
    if res_type == "media" {
        return true;
    }
    if !matches!(res_type, "fetch" | "xhr" | "other") {
        return false;
    }
    let path_end = uri.find(['?', '#']).unwrap_or(uri.len());
    let lower = uri[..path_end].to_ascii_lowercase();
    matches!(
        lower.rsplit('.').next(),
        Some("mp4" | "webm" | "m3u8" | "mpd" | "m4s" | "m4v" | "mov" | "mkv" | "avi" | "flv")
    )
}

/// Breaks `http://` -> `https://` -> `http://` 307 downgrade loops within a short window.
#[derive(Debug, Default)]
pub(crate) struct HttpsUpgradeLoopGuard {
    recent: HashMap<String, (u32, Instant)>,
}

impl HttpsUpgradeLoopGuard {
    pub(crate) fn allow_upgrade_at(&mut self, uri: &str, now: Instant) -> bool {
        let key = uri
            .split('#')
            .next()
            .unwrap_or(uri)
            .trim()
            .to_ascii_lowercase();
        self.recent
            .retain(|_, (_, ts)| now.saturating_duration_since(*ts) <= Duration::from_secs(10));
        let entry = self.recent.entry(key).or_insert((0, now));
        if now.saturating_duration_since(entry.1) > Duration::from_secs(10) {
            *entry = (1, now);
            return true;
        }
        if entry.0 >= 2 {
            return false;
        }
        entry.0 += 1;
        true
    }
}

/// Tracks in-flight main-frame navigation URLs and HTTP 3xx redirect targets for a tab so
/// `WebResourceRequested` accurately identifies cross-site main-frame redirects before
/// `NavigationStarting` updates `current_top_url`.
#[derive(Debug, Default)]
pub(crate) struct PendingMainFrameNav {
    urls: VecDeque<(String, Instant)>,
}

impl PendingMainFrameNav {
    fn normalize_key(uri: &str) -> &str {
        uri.split('#').next().unwrap_or(uri).trim()
    }

    pub(crate) fn start_navigation(&mut self, uri: &str, is_redirected: bool, now: Instant) {
        self.urls
            .retain(|(_, ts)| now.saturating_duration_since(*ts) <= Duration::from_secs(30));
        if !is_redirected {
            self.urls.clear();
        }
        let key = Self::normalize_key(uri);
        if key.is_empty() {
            return;
        }
        if !self.urls.iter().any(|(existing, _)| existing == key) {
            if self.urls.len() >= 16 {
                self.urls.pop_front();
            }
            self.urls.push_back((key.to_string(), now));
        }
    }

    pub(crate) fn is_main_frame_candidate(
        &self,
        req_uri: &str,
        current_top_url: &str,
        now: Instant,
    ) -> bool {
        let req_key = Self::normalize_key(req_uri);
        if req_key.is_empty() {
            return false;
        }
        let top_key = Self::normalize_key(current_top_url);
        if !top_key.is_empty() && req_key == top_key {
            return true;
        }
        self.urls.iter().any(|(u, ts)| {
            now.saturating_duration_since(*ts) <= Duration::from_secs(30) && u == req_key
        })
    }

    pub(crate) fn record_redirect_if_main_frame(
        &mut self,
        req_uri: &str,
        current_top_url: &str,
        location: &str,
        now: Instant,
    ) -> Option<String> {
        self.urls
            .retain(|(_, ts)| now.saturating_duration_since(*ts) <= Duration::from_secs(30));
        let req_key = Self::normalize_key(req_uri);
        let top_key = Self::normalize_key(current_top_url);
        let is_main = (!top_key.is_empty() && req_key == top_key)
            || self.urls.iter().any(|(u, _)| u == req_key);
        if !is_main {
            return None;
        }
        let loc_trimmed = location.trim();
        if loc_trimmed.is_empty() {
            return None;
        }
        let resolved = url::Url::parse(req_uri)
            .ok()
            .and_then(|base| base.join(loc_trimmed).ok())
            .map(|u| u.to_string())?;
        let target_key = Self::normalize_key(&resolved).to_string();
        if target_key.is_empty() {
            return None;
        }
        self.start_navigation(&target_key, true, now);
        Some(target_key)
    }

    pub(crate) fn contains(&mut self, uri: &str, now: Instant) -> bool {
        self.urls
            .retain(|(_, ts)| now.saturating_duration_since(*ts) <= Duration::from_secs(30));
        let key = Self::normalize_key(uri);
        self.urls.iter().any(|(u, _)| u == key)
    }

    pub(crate) fn clear(&mut self) {
        self.urls.clear();
    }
}

/// Determines whether a `WebResourceRequested` request belongs to the top-level main document
/// (including cross-site HTTP 302 main-frame redirects) vs an embedded `subdocument`/iframe.
pub(crate) fn classify_document_is_main_frame(
    res_type: &str,
    uri_no_frag: &str,
    nav_top_no_frag: &str,
    pending_main_nav_hit: bool,
    referer: Option<&str>,
    source_no_frag: Option<&str>,
) -> bool {
    if res_type != "document" {
        return false;
    }
    if !nav_top_no_frag.is_empty() && uri_no_frag == nav_top_no_frag {
        return true;
    }
    if pending_main_nav_hit {
        return true;
    }
    if referer.is_none() {
        let src = source_no_frag.unwrap_or("");
        return src.is_empty() || src == "about:blank" || src == uri_no_frag;
    }
    false
}

