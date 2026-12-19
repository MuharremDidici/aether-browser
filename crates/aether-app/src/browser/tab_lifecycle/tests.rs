//! Unit tests for tab privacy inheritance and thumbnail capture throttling.

use super::helpers::{
    format_tab_thumbnail_url, resolve_new_tab_private, resolve_new_tab_private_with_tor,
    should_capture_tab_thumbnail_on_deactivate, THUMB_CAPTURE_GLOBAL_DEBOUNCE,
    THUMB_CAPTURE_TAB_DEBOUNCE,
};
use std::time::Instant;

#[test]
fn private_workspace_always_forces_private_tab() {
    assert!(resolve_new_tab_private(None, true, false));
    assert!(resolve_new_tab_private(Some(false), true, false));
    assert!(resolve_new_tab_private(Some(true), true, false));
}

#[test]
fn normal_workspace_respects_explicit_and_same_workspace_active_tab() {
    assert!(!resolve_new_tab_private(None, false, false));
    assert!(resolve_new_tab_private(None, false, true));
    assert!(!resolve_new_tab_private(Some(false), false, true));
    assert!(resolve_new_tab_private(Some(true), false, false));
}

#[test]
fn tor_ephemeral_private_forces_private_even_when_explicit_false() {
    assert!(resolve_new_tab_private_with_tor(
        Some(false),
        false,
        false,
        true
    ));
    assert!(!resolve_new_tab_private_with_tor(
        Some(false),
        false,
        false,
        false
    ));
}

#[test]
fn thumbnail_capture_throttle_and_url_formatting() {
    let now = Instant::now();
    assert_eq!(
        format_tab_thumbnail_url("tab-42", 7),
        "aether-chrome://localhost/thumb/tab-42?v=7"
    );
    assert!(should_capture_tab_thumbnail_on_deactivate(
        false,
        false,
        false,
        "https://example.com",
        None,
        None,
        now
    ));
    assert!(!should_capture_tab_thumbnail_on_deactivate(
        true,
        false,
        false,
        "https://example.com",
        None,
        None,
        now
    ));
    assert!(!should_capture_tab_thumbnail_on_deactivate(
        false,
        true,
        false,
        "https://example.com",
        None,
        None,
        now
    ));
    assert!(!should_capture_tab_thumbnail_on_deactivate(
        false,
        false,
        false,
        "aether://newtab",
        None,
        None,
        now
    ));
    assert!(!should_capture_tab_thumbnail_on_deactivate(
        false,
        false,
        false,
        "https://example.com",
        Some(now),
        None,
        now
    ));
    assert!(!should_capture_tab_thumbnail_on_deactivate(
        false,
        false,
        false,
        "https://example.com",
        None,
        Some(now),
        now + THUMB_CAPTURE_GLOBAL_DEBOUNCE
    ));
    assert!(should_capture_tab_thumbnail_on_deactivate(
        false,
        false,
        false,
        "https://example.com",
        None,
        Some(now),
        now + THUMB_CAPTURE_TAB_DEBOUNCE
    ));
}
