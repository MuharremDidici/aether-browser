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

    // Private tabs and dangerous schemes -> always denied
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

    store.insert(
        (
            "https://app.example.com".to_string(),
            "openExternal".to_string(),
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
fn launchable_external_protocol_uri_accepts_custom_schemes_and_rejects_web_or_dangerous() {
    use super::{is_launchable_external_protocol_uri, MAX_EXTERNAL_URI_LEN};

    assert!(is_launchable_external_protocol_uri(
        "sslauncher://launch?token=abc"
    ));
    assert!(is_launchable_external_protocol_uri(
        "thycotic.secretserver://open"
    ));
    assert!(is_launchable_external_protocol_uri(
        "zoommtg://zoom.us/join?confno=123"
    ));
    assert!(is_launchable_external_protocol_uri("mailto:a@b.com"));
    assert!(is_launchable_external_protocol_uri(
        "msteams://l/meetup-join"
    ));
    assert!(is_launchable_external_protocol_uri(
        "ms-word:ofe|u|https://example.com/doc.docx"
    ));

    assert!(!is_launchable_external_protocol_uri("https://example.com"));
    assert!(!is_launchable_external_protocol_uri(
        "http://localhost:8080"
    ));
    assert!(!is_launchable_external_protocol_uri("ws://localhost:8080"));
    assert!(!is_launchable_external_protocol_uri("wss://example.com"));
    assert!(!is_launchable_external_protocol_uri("ftp://example.com"));
    assert!(!is_launchable_external_protocol_uri(
        "file:///C:/Windows/win.ini"
    ));
    assert!(!is_launchable_external_protocol_uri("javascript:alert(1)"));
    assert!(!is_launchable_external_protocol_uri("ms-msdt:/id"));
    assert!(!is_launchable_external_protocol_uri("search-ms:q=1"));
    assert!(!is_launchable_external_protocol_uri("search:query=1"));
    assert!(!is_launchable_external_protocol_uri(
        "aether-chrome://localhost/index.html"
    ));
    assert!(!is_launchable_external_protocol_uri("aether://settings"));
    assert!(!is_launchable_external_protocol_uri("chrome://settings"));
    assert!(!is_launchable_external_protocol_uri("edge://settings"));
    assert!(!is_launchable_external_protocol_uri("sslauncher://a\r\nb"));

    let oversized = format!("sslauncher://{}", "a".repeat(MAX_EXTERNAL_URI_LEN));
    assert!(!is_launchable_external_protocol_uri(&oversized));
}

#[test]
fn external_uri_action_with_fallback_handles_blank_and_opaque_origins_safely() {
    use super::{resolve_external_uri_action_with_fallback, ExternalUriAction};

    let mut store = HashMap::new();
    assert_eq!(
        resolve_external_uri_action_with_fallback(
            &store,
            false,
            "",
            "https://Vault.Example.COM/secrets",
            "sslauncher://launch?token=1",
        ),
        ExternalUriAction::Prompt("https://vault.example.com".to_string())
    );
    assert_eq!(
        resolve_external_uri_action_with_fallback(
            &store,
            false,
            "about:blank",
            "https://Vault.Example.COM/secrets",
            "sslauncher://launch?token=1",
        ),
        ExternalUriAction::Prompt("https://vault.example.com".to_string())
    );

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
            "",
            "https://vault.example.com/secrets",
            "sslauncher://launch?token=1",
        ),
        ExternalUriAction::Allow
    );
    assert_eq!(
        resolve_external_uri_action_with_fallback(
            &store,
            false,
            "about:blank",
            "https://vault.example.com/secrets",
            "sslauncher://launch?token=1",
        ),
        ExternalUriAction::Allow
    );

    // Opaque "null" origin falls back to tab_top_url ONLY as Prompt, NEVER auto-Allow
    assert_eq!(
        resolve_external_uri_action_with_fallback(
            &store,
            false,
            "null",
            "https://vault.example.com/secrets",
            "sslauncher://launch?token=1",
        ),
        ExternalUriAction::Prompt("https://vault.example.com".to_string())
    );

    // Private tabs always deny
    assert_eq!(
        resolve_external_uri_action_with_fallback(
            &store,
            true,
            "",
            "https://vault.example.com/secrets",
            "sslauncher://launch?token=1",
        ),
        ExternalUriAction::Deny
    );

    // Non-http tab_top_url denies
    assert_eq!(
        resolve_external_uri_action_with_fallback(
            &store,
            false,
            "",
            "aether://newtab",
            "sslauncher://launch?token=1",
        ),
        ExternalUriAction::Deny
    );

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
            "",
            "https://vault.example.com/secrets",
            "sslauncher://launch?token=1",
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
