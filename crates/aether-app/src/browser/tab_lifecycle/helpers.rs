//! Pure tab thumbnail debounce and privacy-inheritance helpers.

use aether_core::models::INTERNAL_PROTOCOL;
use std::time::{Duration, Instant};

pub(super) const THUMB_CAPTURE_GLOBAL_DEBOUNCE: Duration = Duration::from_millis(350);
pub(super) const THUMB_CAPTURE_TAB_DEBOUNCE: Duration = Duration::from_millis(1200);

pub(crate) fn format_tab_thumbnail_url(tab_id: &str, seq: u64) -> String {
    format!("aether-chrome://localhost/thumb/{tab_id}?v={seq}")
}

pub(crate) fn should_capture_tab_thumbnail_on_deactivate(
    is_private: bool,
    is_hibernated: bool,
    is_suspended: bool,
    url: &str,
    last_global: Option<Instant>,
    last_tab: Option<Instant>,
    now: Instant,
) -> bool {
    if is_private
        || is_hibernated
        || is_suspended
        || url.is_empty()
        || url == "about:blank"
        || url.starts_with(INTERNAL_PROTOCOL)
    {
        return false;
    }
    if last_global.is_some_and(|t| now.saturating_duration_since(t) < THUMB_CAPTURE_GLOBAL_DEBOUNCE)
    {
        return false;
    }
    if last_tab.is_some_and(|t| now.saturating_duration_since(t) < THUMB_CAPTURE_TAB_DEBOUNCE) {
        return false;
    }
    true
}

/// Determines whether a newly created tab must be private.
/// Tabs inside a private workspace are ALWAYS private regardless of explicit flag or active tab.
pub(crate) fn resolve_new_tab_private(
    explicit: Option<bool>,
    target_ws_is_private: bool,
    active_tab_in_same_ws_is_private: bool,
) -> bool {
    if target_ws_is_private {
        true
    } else {
        explicit.unwrap_or(active_tab_in_same_ws_is_private)
    }
}

pub(crate) fn resolve_new_tab_private_with_tor(
    explicit: Option<bool>,
    target_ws_is_private: bool,
    active_tab_in_same_ws_is_private: bool,
    tor_ephemeral_private_active: bool,
) -> bool {
    if tor_ephemeral_private_active {
        true
    } else {
        resolve_new_tab_private(
            explicit,
            target_ws_is_private,
            active_tab_in_same_ws_is_private,
        )
    }
}
