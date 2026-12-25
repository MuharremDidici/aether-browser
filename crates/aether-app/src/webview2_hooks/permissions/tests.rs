use super::{canonical_permission_origin, is_blocked_external_scheme, resolve_permission_decision};
use std::collections::HashMap;

#[test]
fn private_tabs_never_inherit_persistent_allow_permissions() {
    let mut store = HashMap::new();
    store.insert(
        ("https://example.com".to_string(), "camera".to_string()),
        "allow".to_string(),
    );
    store.insert(
        ("https://example.com".to_string(), "media".to_string()),
        "allow".to_string(),
    );
    store.insert(
        ("https://example.com".to_string(), "autoplay".to_string()),
        "allow".to_string(),
    );
    store.insert(
        ("https://example.com".to_string(), "other".to_string()),
        "allow".to_string(),
    );

    assert_eq!(
        resolve_permission_decision(&store, "https://example.com", "camera", true, true).as_deref(),
        Some("deny")
    );
    assert_eq!(
        resolve_permission_decision(&store, "https://example.com", "media", false, true),
        None
    );
    assert_eq!(
        resolve_permission_decision(&store, "https://example.com", "other", false, true),
        None
    );
    assert_eq!(
        resolve_permission_decision(&store, "https://example.com", "other", true, true).as_deref(),
        Some("deny")
    );

    assert_eq!(
        resolve_permission_decision(&store, "https://example.com", "camera", true, false)
            .as_deref(),
        Some("allow")
    );
    assert_eq!(
        resolve_permission_decision(&store, "https://example.com", "media", false, false)
            .as_deref(),
        Some("allow")
    );
}

#[test]
fn canonical_origin_and_external_scheme_block_opaque_null_and_dangerous_uris() {
    assert_eq!(
        canonical_permission_origin("https://Example.COM:8443/path"),
        Some("https://example.com:8443".to_string())
    );
    assert_eq!(
        canonical_permission_origin("blob:https://example.com/1234"),
        Some("https://example.com".to_string())
    );
    assert_eq!(canonical_permission_origin("null"), None);
    assert_eq!(canonical_permission_origin("data:text/html,hi"), None);
    assert_eq!(
        canonical_permission_origin("file:///C:/Windows/win.ini"),
        None
    );
    assert_eq!(canonical_permission_origin("about:blank"), None);

    let mut store = HashMap::new();
    store.insert(("null".into(), "camera".into()), "allow".into());
    assert_eq!(
        resolve_permission_decision(&store, "null", "camera", true, false).as_deref(),
        Some("deny")
    );
    assert_eq!(
        resolve_permission_decision(&store, "data:text/html,x", "notifications", false, false)
            .as_deref(),
        Some("deny")
    );

    assert!(is_blocked_external_scheme("ms-msdt:/id"));
    assert!(is_blocked_external_scheme("search-ms:query=foo"));
    assert!(is_blocked_external_scheme("javascript:alert(1)"));
    assert!(is_blocked_external_scheme("file:///C:/Windows/notepad.exe"));
    assert!(is_blocked_external_scheme("aether://settings"));
    assert!(!is_blocked_external_scheme("mailto:user@example.com"));
    assert!(!is_blocked_external_scheme(
        "zoommtg://zoom.us/join?confno=123"
    ));
}

#[test]
fn external_uri_action_never_silently_allows_unknown_or_unprompted_requests() {
    use super::{resolve_external_uri_action, ExternalUriAction};

    let mut store = HashMap::new();
    // No stored decision with valid initiating origin -> prompts (and cancels until approved)
    assert_eq!(
        resolve_external_uri_action(
            &store,
            false,
            "https://App.Example.COM/meet",
            "zoommtg://zoom.us/join?confno=123"
        ),
        ExternalUriAction::Prompt("https://app.example.com".to_string())
    );

    // Missing initiating origin + non-http external URI -> denied by default (no silent allow)
    assert_eq!(
        resolve_external_uri_action(&store, false, "", "mailto:user@example.com"),
        ExternalUriAction::Deny
    );

    // Coarse "openExternal" allow must NOT authorize arbitrary schemes (must be per-scheme).
    store.insert(
        (
            "https://app.example.com".to_string(),
            "openExternal".to_string(),
        ),
        "allow".to_string(),
    );
    assert_eq!(
        resolve_external_uri_action(
            &store,
            false,
            "https://app.example.com",
            "zoommtg://zoom.us/join"
        ),
        ExternalUriAction::Prompt("https://app.example.com".to_string())
    );

    // Scheme-scoped allow authorizes ONLY the granted scheme, never unrelated schemes.
    store.insert(
        (
            "https://app.example.com".to_string(),
            super::open_external_permission_key("zoommtg"),
        ),
        "allow".to_string(),
    );
    assert_eq!(
        resolve_external_uri_action(
            &store,
            true,
            "https://app.example.com",
            "zoommtg://zoom.us/join"
        ),
        ExternalUriAction::Deny
    );
    assert_eq!(
        resolve_external_uri_action(&store, false, "https://app.example.com", "ms-msdt:/id"),
        ExternalUriAction::Deny
    );
    assert_eq!(
        resolve_external_uri_action(
            &store,
            false,
            "https://app.example.com",
            "zoommtg://zoom.us/join"
        ),
        ExternalUriAction::Allow
    );
    assert_eq!(
        resolve_external_uri_action(
            &store,
            false,
            "https://app.example.com",
            "slack://open"
        ),
        ExternalUriAction::Prompt("https://app.example.com".to_string())
    );
    assert_eq!(
        resolve_external_uri_action(
            &store,
            false,
            "https://app.example.com",
            "vscode://file/C:/repo"
        ),
        ExternalUriAction::Deny
    );

    store.insert(
        (
            "https://app.example.com".to_string(),
            super::open_external_permission_key("zoommtg"),
        ),
        "deny".to_string(),
    );
    assert_eq!(
        resolve_external_uri_action(
            &store,
            false,
            "https://app.example.com",
            "zoommtg://zoom.us/join"
        ),
        ExternalUriAction::Deny
    );
}

#[cfg(target_os = "windows")]
#[test]
fn unknown_webview2_permission_kind_defaults_to_sensitive_other() {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY,
        COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION,
    };

    assert_eq!(
        super::handler::permission_kind_to_str(COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION),
        ("other", true)
    );
    assert_eq!(
        super::handler::permission_kind_to_str(COREWEBVIEW2_PERMISSION_KIND(9999)),
        ("other", true)
    );
    assert_eq!(
        super::handler::permission_kind_to_str(COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY),
        ("media", false)
    );
}

#[test]
fn launchable_external_protocol_uri_enforces_strict_allowlist() {
    use super::{is_launchable_external_protocol_uri, MAX_EXTERNAL_URI_LEN};

    for allowed in [
        "mailto:a@b.com",
        "tel:+15551234567",
        "webcal://example.com/cal.ics",
        "zoommtg://zoom.us/join?confno=123",
        "msteams://l/meetup-join",
        "slack://open",
        "discord://invite/abc",
        "spotify:track:123",
        "steam://run/440",
        "tg://resolve?domain=example",
        "whatsapp://send?text=hi",
    ] {
        assert!(
            is_launchable_external_protocol_uri(allowed),
            "expected allowed scheme: {allowed}"
        );
    }

    for blocked in [
        "sslauncher://launch?token=abc",
        "vscode://file/path",
        "thycotic.secretserver://open",
        "ms-word:ofe|u|https://example.com/doc.docx",
        "ms-excel:ofe|u|https://example.com/a.xlsx",
        "ms-outlook://compose",
        "ms-settings:network",
        "dav://evil.example/share",
        "davs://evil.example/share",
        "rdp://evil.example",
        "ssh://user@host",
        "https://example.com",
        "http://localhost:8080",
        "ws://localhost:8080",
        "wss://example.com",
        "ftp://example.com",
        "file:///C:/Windows/win.ini",
        "javascript:alert(1)",
        "ms-msdt:/id",
        "search-ms:q=1",
        "search:query=1",
        "aether-chrome://localhost/index.html",
        "aether://settings",
        "chrome://settings",
        "edge://settings",
        "mailto:a@b.com\r\nb",
    ] {
        assert!(
            !is_launchable_external_protocol_uri(blocked),
            "expected blocked scheme: {blocked}"
        );
    }

    assert_eq!(MAX_EXTERNAL_URI_LEN, 4_096);
    let oversized = format!("mailto:{}", "a".repeat(MAX_EXTERNAL_URI_LEN));
    assert!(!is_launchable_external_protocol_uri(&oversized));
}

#[test]
fn pending_permissions_deduplicate_and_enforce_per_tab_cap() {
    use super::{can_enqueue_pending_permission, MAX_PENDING_PERMISSIONS_PER_TAB};

    let existing = vec![("tab-1", "https://example.com", "camera")];
    assert!(!can_enqueue_pending_permission(
        &existing,
        "tab-1",
        "https://example.com",
        "camera"
    ));
    assert!(can_enqueue_pending_permission(
        &existing,
        "tab-1",
        "https://example.com",
        "microphone"
    ));
    assert!(can_enqueue_pending_permission(
        &existing,
        "tab-2",
        "https://example.com",
        "camera"
    ));

    let full_tab: Vec<(String, String, String)> = (0..MAX_PENDING_PERMISSIONS_PER_TAB)
        .map(|i| {
            (
                "tab-1".to_string(),
                format!("https://s{i}.example"),
                "camera".to_string(),
            )
        })
        .collect();
    let full_refs: Vec<(&str, &str, &str)> = full_tab
        .iter()
        .map(|(t, o, p)| (t.as_str(), o.as_str(), p.as_str()))
        .collect();
    assert!(!can_enqueue_pending_permission(
        &full_refs,
        "tab-1",
        "https://overflow.example",
        "geolocation"
    ));
    // Another tab retains its own independent cap.
    assert!(can_enqueue_pending_permission(
        &full_refs,
        "tab-2",
        "https://other.example",
        "geolocation"
    ));
}

#[test]
fn external_uri_action_with_fallback_fails_closed_on_opaque_blank_and_subframe_origins() {
    use super::{resolve_external_uri_action_with_fallback, ExternalUriAction};

    let mut store = HashMap::new();
    // Valid matching top-level initiating origin prompts when undecided.
    assert_eq!(
        resolve_external_uri_action_with_fallback(
            &store,
            false,
            "https://Vault.Example.COM/secrets",
            "https://vault.example.com/secrets",
            "zoommtg://zoom.us/join?confno=1",
        ),
        ExternalUriAction::Prompt("https://vault.example.com".to_string())
    );

    // Coarse "openExternal" allow must NOT grant auto-launch across schemes.
    store.insert(
        (
            "https://vault.example.com".to_string(),
            "openExternal".to_string(),
        ),
        "allow".to_string(),
    );
    assert_eq!(
        resolve_external_uri_action_with_fallback(
            &store,
            false,
            "https://vault.example.com/secrets",
            "https://vault.example.com/secrets",
            "zoommtg://zoom.us/join?confno=1",
        ),
        ExternalUriAction::Prompt("https://vault.example.com".to_string())
    );

    store.insert(
        (
            "https://vault.example.com".to_string(),
            super::open_external_permission_key("zoommtg"),
        ),
        "allow".to_string(),
    );

    // Matching origin with scheme-scoped allow succeeds for zoommtg only.
    assert_eq!(
        resolve_external_uri_action_with_fallback(
            &store,
            false,
            "https://vault.example.com/secrets",
            "https://vault.example.com/secrets",
            "zoommtg://zoom.us/join?confno=1",
        ),
        ExternalUriAction::Allow
    );
    assert_eq!(
        resolve_external_uri_action_with_fallback(
            &store,
            false,
            "https://vault.example.com/secrets",
            "https://vault.example.com/secrets",
            "mailto:ops@vault.example.com",
        ),
        ExternalUriAction::Prompt("https://vault.example.com".to_string())
    );

    // Empty, about:blank, opaque "null", and cross-origin subframe initiators MUST fail closed.
    for bad_initiator in [
        "",
        "about:blank",
        "null",
        "https://evil-iframe.example/embed",
    ] {
        assert_eq!(
            resolve_external_uri_action_with_fallback(
                &store,
                false,
                bad_initiator,
                "https://vault.example.com/secrets",
                "zoommtg://zoom.us/join?confno=1",
            ),
            ExternalUriAction::Deny,
            "expected Deny for initiator '{bad_initiator}'"
        );
    }

    // Private tabs always deny.
    assert_eq!(
        resolve_external_uri_action_with_fallback(
            &store,
            true,
            "https://vault.example.com/secrets",
            "https://vault.example.com/secrets",
            "zoommtg://zoom.us/join?confno=1",
        ),
        ExternalUriAction::Deny
    );

    // Non-http tab_top_url denies.
    assert_eq!(
        resolve_external_uri_action_with_fallback(
            &store,
            false,
            "https://vault.example.com/secrets",
            "aether://newtab",
            "zoommtg://zoom.us/join?confno=1",
        ),
        ExternalUriAction::Deny
    );

    // Blocked schemes deny even when origin is allowed.
    assert_eq!(
        resolve_external_uri_action_with_fallback(
            &store,
            false,
            "https://vault.example.com/secrets",
            "https://vault.example.com/secrets",
            "ms-word:ofe|u|https://evil.example/doc.docx",
        ),
        ExternalUriAction::Deny
    );

    store.insert(
        (
            "https://vault.example.com".to_string(),
            super::open_external_permission_key("zoommtg"),
        ),
        "deny".to_string(),
    );
    assert_eq!(
        resolve_external_uri_action_with_fallback(
            &store,
            false,
            "https://vault.example.com/secrets",
            "https://vault.example.com/secrets",
            "zoommtg://zoom.us/join?confno=1",
        ),
        ExternalUriAction::Deny
    );

    // Coarse "openExternal" deny still blocks other undecided schemes for that origin.
    store.insert(
        (
            "https://vault.example.com".to_string(),
            "openExternal".to_string(),
        ),
        "deny".to_string(),
    );
    assert_eq!(
        resolve_external_uri_action_with_fallback(
            &store,
            false,
            "https://vault.example.com/secrets",
            "https://vault.example.com/secrets",
            "mailto:ops@vault.example.com",
        ),
        ExternalUriAction::Deny
    );
}

#[cfg(target_os = "windows")]
#[test]
fn windows_protocol_app_lookup_detects_registered_and_rejects_unregistered_or_invalid() {
    assert!(
        ["https", "http", "mailto", "ms-settings"]
            .iter()
            .any(|scheme| super::protocol::lookup_registered_protocol_app(scheme).is_some()),
        "expected at least one standard Windows protocol (https/http/mailto/ms-settings) to resolve"
    );
    assert_eq!(
        super::protocol::lookup_registered_protocol_app("aether-unregistered-proto-99999"),
        None
    );
    assert_eq!(
        super::protocol::lookup_registered_protocol_app("bad:scheme"),
        None
    );
    assert_eq!(
        super::protocol::lookup_registered_protocol_app("../x"),
        None
    );
}

#[test]
fn external_uri_requires_user_gesture_and_sensitive_pregrant_checks_top_frame() {
    use super::{
        apply_top_frame_origin_guard, resolve_external_uri_action_with_gesture, ExternalUriAction,
    };

    let mut store = HashMap::new();
    store.insert(
        (
            "https://app.example.com".to_string(),
            super::open_external_permission_key("zoommtg"),
        ),
        "allow".to_string(),
    );
    // Without user gesture, even an allowed scheme with matching origin must be denied.
    assert_eq!(
        resolve_external_uri_action_with_gesture(
            &store,
            false,
            false,
            "https://app.example.com/meet",
            "https://app.example.com/meet",
            "zoommtg://zoom.us/join?confno=1",
        ),
        ExternalUriAction::Deny
    );
    // With user gesture, matching origin + granted scheme proceeds.
    assert_eq!(
        resolve_external_uri_action_with_gesture(
            &store,
            false,
            true,
            "https://app.example.com/meet",
            "https://app.example.com/meet",
            "zoommtg://zoom.us/join?confno=1",
        ),
        ExternalUriAction::Allow
    );

    // Pre-granted sensitive capability is allowed for matching top-frame origin only.
    assert_eq!(
        apply_top_frame_origin_guard(
            Some("allow".to_string()),
            true,
            "https://cam.example.com",
            "https://cam.example.com/call",
        )
        .as_deref(),
        Some("allow")
    );
    assert_eq!(
        apply_top_frame_origin_guard(
            Some("allow".to_string()),
            true,
            "https://cam.example.com",
            "https://host-site.example/embed",
        )
        .as_deref(),
        Some("deny")
    );
    assert_eq!(
        apply_top_frame_origin_guard(Some("allow".to_string()), true, "https://cam.example.com", "")
            .as_deref(),
        Some("deny")
    );
    // Non-sensitive permissions (e.g. autoplay media) keep their pre-grant decision.
    assert_eq!(
        apply_top_frame_origin_guard(
            Some("allow".to_string()),
            false,
            "https://media.example.com",
            "https://host-site.example/embed",
        )
        .as_deref(),
        Some("allow")
    );
}
