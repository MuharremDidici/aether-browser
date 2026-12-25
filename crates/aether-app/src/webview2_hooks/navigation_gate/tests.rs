use super::*;
use std::time::{Duration, Instant};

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
    let wrapped = wrap_site_delta_script("https://WWW.Example.com/watch?v=1", "console.log(1);");
    assert!(wrapped.contains("if (h !== \"www.example.com\") return;"));
    assert!(!wrapped.contains("Symbol.for("));
    assert!(wrapped.contains("Object.prototype.hasOwnProperty.call(doc, guardKey)"));
    assert!(wrapped.contains("Object.defineProperty(doc, guardKey"));
    assert!(wrapped.contains("enumerable: false"));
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
    assert!(is_chrome_scheme_uri(
        "filesystem:aether-chrome://localhost/persistent/x"
    ));
    assert!(is_chrome_scheme_uri(
        "filesystem:https://aether-chrome.localhost/persistent/x"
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
        "zoommtg://zoom.us/join?confno=123"
    ));
    assert!(should_passthrough_external_navigation(
        "mailto:user@example.com"
    ));

    assert!(!should_passthrough_external_navigation(
        "sslauncher://launch?token=abc"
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

#[test]
fn bounce_tracker_state_flags_protects_gestures_and_drains_due_origins() {
    let tab_id = format!("tab-bounce-{}", uuid::Uuid::new_v4());
    let protected_host = format!("sso-{}.example", uuid::Uuid::new_v4().simple());
    let tracker_host = format!("bounce-{}.example", uuid::Uuid::new_v4().simple());

    // Ungestured fast hop A -> tracker -> C flags tracker
    assert!(
        super::record_bounce_navigation(&tab_id, "https://news.example/", 10_000, true).is_none()
    );
    assert!(super::record_bounce_navigation(
        &tab_id,
        &format!("https://{tracker_host}/hop"),
        10_100,
        false
    )
    .is_none());
    let flagged =
        super::record_bounce_navigation(&tab_id, "https://shop.example/item", 10_300, false);
    assert_eq!(
        flagged.as_deref(),
        Some(format!("https://{tracker_host}").as_str())
    );

    let status_before = super::bounce_tracker_status();
    assert!(status_before
        .recent_flagged
        .contains(&format!("https://{tracker_host}")));

    // Protected origin is never flagged
    super::add_bounce_protected_origin(&protected_host);
    let tab_sso = format!("tab-bounce-sso-{}", uuid::Uuid::new_v4());
    super::record_bounce_navigation(&tab_sso, "https://app.example/", 20_000, true);
    super::record_bounce_navigation(
        &tab_sso,
        &format!("https://{protected_host}/oauth"),
        20_100,
        false,
    );
    assert!(
        super::record_bounce_navigation(&tab_sso, "https://app.example/cb", 20_250, false)
            .is_none()
    );
    assert!(super::remove_bounce_protected_origin(&protected_host));

    // User gesture on intermediate hop prevents flagging
    let tab_gest = format!("tab-bounce-gest-{}", uuid::Uuid::new_v4());
    let gest_host = format!("consent-{}.example", uuid::Uuid::new_v4().simple());
    super::record_bounce_navigation(&tab_gest, "https://a.example/", 30_000, true);
    super::record_bounce_navigation(&tab_gest, &format!("https://{gest_host}/ok"), 30_050, false);
    super::record_bounce_user_gesture(&tab_gest, &format!("https://{gest_host}/ok"));
    assert!(
        super::record_bounce_navigation(&tab_gest, "https://c.example/", 30_150, false).is_none()
    );

    let drained = super::take_due_bounce_purges(25_000, 10_000);
    assert!(drained.contains(&format!("https://{tracker_host}")));
    super::prune_bounce_tab(&tab_id);
    super::prune_bounce_tab(&tab_sso);
    super::prune_bounce_tab(&tab_gest);
}

#[test]
fn local_proxy_auth_retry_state_suppresses_bounded_407_and_fails_closed() {
    let mut state = super::LocalProxyAuthRetryState::default();
    let t0 = Instant::now();

    // Never suppress before a local proxy 407 challenge has been answered.
    assert!(!state.should_suppress_nav_failure_at(super::WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED, t0));

    state.record_answered_at(t0);

    // Non-407 WebErrorStatus codes are NEVER suppressed AND reset retry state on terminal failure.
    for non_proxy_err in [0, 10, 12, 13, 17] {
        state.record_answered_at(t0);
        assert!(
            !state.should_suppress_nav_failure_at(non_proxy_err, t0 + Duration::from_millis(10)),
            "expected non-proxy error {non_proxy_err} not to be suppressed"
        );
        // Following a terminal non-407 failure, a stale 407 must NOT be suppressed.
        assert!(!state.should_suppress_nav_failure_at(
            super::WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED,
            t0 + Duration::from_millis(20)
        ));
    }

    // Bounded suppression allows up to MAX_SUPPRESSED_PROXY_AUTH_COMPLETIONS (2) within window.
    state.record_answered_at(t0);
    for i in 0..super::MAX_SUPPRESSED_PROXY_AUTH_COMPLETIONS {
        assert!(
            state.should_suppress_nav_failure_at(
                super::WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED,
                t0 + Duration::from_millis(20 + u64::from(i) * 10)
            ),
            "expected attempt {i} to be suppressed"
        );
    }
    // 3rd attempt fails closed against auth loops.
    assert!(!state.should_suppress_nav_failure_at(
        super::WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED,
        t0 + Duration::from_millis(100)
    ));

    // Expiry past LOCAL_PROXY_AUTH_SUPPRESS_WINDOW returns false even with fresh answered timestamp.
    let t_exp = t0 + super::LOCAL_PROXY_AUTH_SUPPRESS_WINDOW + Duration::from_millis(1);
    state.record_answered_at(t_exp);
    assert!(!state.should_suppress_nav_failure_at(
        super::WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED,
        t_exp + super::LOCAL_PROXY_AUTH_SUPPRESS_WINDOW + Duration::from_millis(1)
    ));

    // note_navigation_succeeded() resets state so subsequent unrelated web_err=18 returns false,
    // and a fresh record_answered_at restores the full suppression budget.
    let t_ok = t_exp + Duration::from_secs(1);
    state.record_answered_at(t_ok);
    assert!(state.should_suppress_nav_failure_at(
        super::WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED,
        t_ok + Duration::from_millis(10)
    ));
    state.note_navigation_succeeded();
    assert!(!state.should_suppress_nav_failure_at(
        super::WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED,
        t_ok + Duration::from_millis(20)
    ));

    let t_next = t_ok + Duration::from_millis(50);
    state.record_answered_at(t_next);
    for i in 0..super::MAX_SUPPRESSED_PROXY_AUTH_COMPLETIONS {
        assert!(state.should_suppress_nav_failure_at(
            super::WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED,
            t_next + Duration::from_millis(10 + u64::from(i) * 10)
        ));
    }
    assert!(!state.should_suppress_nav_failure_at(
        super::WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED,
        t_next + Duration::from_millis(40)
    ));
}

#[test]
fn local_proxy_auth_retry_uses_fixed_window_and_scopes_by_nav_id() {
    let mut state = super::LocalProxyAuthRetryState::default();
    let t0 = Instant::now();

    // Subresource-only 407 answer with no active main-frame nav must NOT arm suppression.
    assert!(!state.record_answered_for_active_nav_at(t0));
    assert!(!state.should_suppress_nav_failure_for_nav_at(
        super::WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED,
        Some(10),
        t0 + Duration::from_millis(10)
    ));

    // Main-frame nav 10 arms suppression inside a fixed window; repeated answers must NOT
    // slide window_started_at forward or reset suppressed_in_window.
    state.note_main_frame_nav_starting(10, true);
    assert!(state.record_answered_for_active_nav_at(t0));
    assert!(state.should_suppress_nav_failure_for_nav_at(
        super::WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED,
        Some(10),
        t0 + Duration::from_millis(500)
    ));
    assert!(state.record_answered_for_active_nav_at(t0 + Duration::from_secs(4)));
    // Past t0 + 5s (even though only 1.1s after the second answer), fixed window expires.
    assert!(!state.should_suppress_nav_failure_for_nav_at(
        super::WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED,
        Some(10),
        t0 + super::LOCAL_PROXY_AUTH_SUPPRESS_WINDOW + Duration::from_millis(100)
    ));

    // Nav-id scoping prevents a 407 answered on nav 20 from suppressing nav 21.
    let t1 = t0 + Duration::from_secs(10);
    state.note_main_frame_nav_starting(20, true);
    assert!(state.record_answered_for_active_nav_at(t1));
    assert!(!state.should_suppress_nav_failure_for_nav_at(
        super::WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED,
        Some(21),
        t1 + Duration::from_millis(10)
    ));
    assert!(state.should_suppress_nav_failure_for_nav_at(
        super::WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED,
        Some(20),
        t1 + Duration::from_millis(20)
    ));

    // Exhausting nav 20's suppression budget must NOT starve a fresh user-initiated nav 22.
    assert!(state.should_suppress_nav_failure_for_nav_at(
        super::WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED,
        Some(20),
        t1 + Duration::from_millis(30)
    ));
    assert!(!state.should_suppress_nav_failure_for_nav_at(
        super::WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED,
        Some(20),
        t1 + Duration::from_millis(40)
    ));
    state.note_main_frame_nav_starting(22, true);
    assert!(state.record_answered_for_active_nav_at(t1 + Duration::from_millis(50)));
    assert!(state.should_suppress_nav_failure_for_nav_at(
        super::WEB_ERROR_STATUS_PROXY_AUTH_REQUIRED,
        Some(22),
        t1 + Duration::from_millis(60)
    ));
}

#[test]
fn subframe_scheme_blocker_rejects_local_chrome_and_wrapped_schemes() {
    assert!(super::policy::is_blocked_subframe_scheme(
        "file:///C:/Windows/win.ini"
    ));
    assert!(super::policy::is_blocked_subframe_scheme(
        "aether://settings"
    ));
    assert!(super::policy::is_blocked_subframe_scheme(
        "aether-chrome://localhost/index.html"
    ));
    assert!(super::policy::is_blocked_subframe_scheme(
        "blob:file:///C:/secret.txt"
    ));
    assert!(super::policy::is_blocked_subframe_scheme(
        "view-source:aether://newtab"
    ));
    assert!(super::policy::is_blocked_subframe_scheme(
        "filesystem:file:///C:/secret.txt"
    ));
    assert!(super::policy::is_blocked_subframe_scheme(
        "filesystem:aether://settings"
    ));
    assert!(super::policy::is_blocked_subframe_scheme(
        "filesystem:aether-chrome://localhost/index.html"
    ));
    assert!(!super::policy::is_blocked_subframe_scheme(
        "filesystem:https://example.com/temporary/file.txt"
    ));
    assert!(!super::policy::is_blocked_subframe_scheme(
        "https://example.com/embed"
    ));
    assert!(!super::policy::is_blocked_subframe_scheme("about:blank"));
}
