use super::clipboard::bounded_utf16_nul_slice;
use super::scripts::{
    build_combined_page_bridge_js, build_media_and_scroll_monitor_js, build_password_manager_js,
    build_selection_mini_toolbar_js,
};
use super::zapper::{build_element_zapper_js, build_stop_element_zapper_js};
use super::{parse_inline_autofill_request, verify_webmessage_origin, verify_webmessage_token};
use crate::app_runtime::LocaleStrings;
use serde_json::json;

#[test]
fn bounded_utf16_nul_slice_stops_at_global_size_without_nul_terminator() {
    let non_nul = [b'a' as u16, b'b' as u16, b'c' as u16, b'd' as u16];
    // Simulate GlobalSize returning 6 bytes (3 u16 units) on an un-terminated block
    let bounded = bounded_utf16_nul_slice(&non_nul, 6, 1024);
    assert_eq!(String::from_utf16_lossy(bounded), "abc");

    // Odd byte size truncates cleanly to whole UTF-16 units
    let odd_bounded = bounded_utf16_nul_slice(&non_nul, 5, 1024);
    assert_eq!(String::from_utf16_lossy(odd_bounded), "ab");

    // Zero byte size yields empty slice
    assert!(bounded_utf16_nul_slice(&non_nul, 0, 1024).is_empty());

    // NUL before GlobalSize stops at NUL
    let with_nul = [b'x' as u16, 0, b'y' as u16, b'z' as u16];
    assert_eq!(
        String::from_utf16_lossy(bounded_utf16_nul_slice(&with_nul, 8, 1024)),
        "x"
    );
}

#[test]
fn selection_toolbar_blocks_fullscreen_and_editable_and_supports_toast_translation() {
    let js = build_selection_mini_toolbar_js("tok123", &LocaleStrings::for_language("en"));
    assert!(js.contains("document.fullscreenElement || document.webkitFullscreenElement"));
    assert!(js.contains("fullscreenchange"));
    assert!(js.contains("deepActiveElement"));
    assert!(js.contains("isEditableTarget(sel.anchorNode) || isEditableTarget(sel.focusNode)"));
    assert!(js.contains("window.innerHeight - 52"));
    assert!(js.contains("if (!transBox) {\n      showPill();\n    }"));
}

#[test]
fn media_and_scroll_monitor_tracks_shadow_pip_and_skips_about_blank_scroll() {
    let js = build_media_and_scroll_monitor_js("tok123");
    assert!(js.contains("hasPipActive"));
    assert!(js.contains("el.shadowRoot.pictureInPictureElement"));
    assert!(js.contains("reportPip(false)"));
    assert!(js.contains("p === 'http:' || p === 'https:' || p === 'file:'"));
}

#[test]
fn combined_page_bridge_js_isolates_all_three_scripts_without_dead_guards() {
    let js = build_combined_page_bridge_js("tok-combined-999", &LocaleStrings::for_language("en"));
    assert!(!js.contains("let selectionInit = false;"));
    assert!(!js.contains("let passwordMgrInit = false;"));
    assert!(!js.contains("let mediaScrollInit = false;"));
    assert!(js.contains("showSelectionTranslation"));
    assert!(js.contains("selectionLabels"));
    assert!(js.contains("tok-combined-999"));
    assert_eq!(js.matches("  try { (() => {").count(), 3);
    assert_eq!(js.matches("})(); } catch (_) {}").count(), 3);

    // Zero page-visible window.__aether* globals may leak onto window
    for forbidden in [
        "window.__aether",
        "__aetherPasswordMgrInit",
        "__aetherSelectionInit",
        "__aetherSelectionLabels",
        "__aetherShowSelectionTranslation",
        "__aetherMediaScrollInit",
        "Object.defineProperty(window, '__aether",
    ] {
        assert!(
            !js.contains(forbidden),
            "unexpected global leak marker {forbidden} in page bridge JS"
        );
    }
}

#[test]
fn password_autofill_pill_and_webmessage_security_checks() {
    let js = build_password_manager_js("tok-autofill-01");
    assert!(js.contains("attachShadow({ mode: 'closed' })"));
    assert!(js.contains("inline_autofill_request"));
    assert!(js.contains("classifyAutofillKind"));
    assert!(js.contains("hasPasswordInputCandidate"));
    assert!(js.contains("requestAnimationFrame"));
    assert!(
        js.contains("document.addEventListener('submit', (e) => {\n    if (!e.isTrusted) return;")
    );
    assert!(
        js.contains("document.addEventListener('keydown', (e) => {\n    if (!e.isTrusted) return;")
    );
    assert!(js.contains("'password'"));
    assert!(js.contains("'card'"));
    assert!(js.contains("'address'"));
    assert!(!js.contains("window.__aether"));
    assert!(!js.contains("__aetherAutofill"));

    assert_eq!(
        parse_inline_autofill_request(&json!({
            "type": "inline_autofill_request",
            "origin": "https://shop.example",
            "kind": "card",
        }))
        .map(|r| (r.origin, r.kind)),
        Some(("https://shop.example".to_string(), "card".to_string()))
    );
    assert_eq!(
        parse_inline_autofill_request(&json!({
            "type": "inline_autofill_request",
            "origin": "https://shop.example",
            "kind": "address",
        }))
        .map(|r| (r.origin, r.kind)),
        Some(("https://shop.example".to_string(), "address".to_string()))
    );
    assert!(parse_inline_autofill_request(&json!({
        "type": "inline_autofill_request",
        "origin": "file:///etc/passwd",
        "kind": "password",
    }))
    .is_none());
    assert!(parse_inline_autofill_request(&json!({
        "type": "inline_autofill_request",
        "origin": "https://example.com",
        "kind": "unknown",
    }))
    .is_none());

    // args.Source() origin cross-check blocks spoofed JSON origin claims
    assert_eq!(
        verify_webmessage_origin(
            "https://Shop.Example:443/checkout?item=1",
            "https://shop.example"
        )
        .as_deref(),
        Some("https://shop.example")
    );
    assert!(
        verify_webmessage_origin("https://evil.example/phish", "https://bank.example").is_none()
    );
    assert!(verify_webmessage_origin("file:///C:/evil.html", "https://bank.example").is_none());
    assert!(verify_webmessage_origin(
        "aether-chrome://localhost/index.html",
        "aether-chrome://localhost"
    )
    .is_none());

    // Constant-time token comparison
    assert!(verify_webmessage_token(
        "secret-token-123",
        "secret-token-123"
    ));
    assert!(!verify_webmessage_token(
        "secret-token-124",
        "secret-token-123"
    ));
    assert!(!verify_webmessage_token("", ""));
}

#[test]
fn parse_inline_autofill_request_validates_and_normalizes_anchor_rect() {
    use super::InlineAutofillAnchorRect;

    // Valid rect with explicit top.
    let full = parse_inline_autofill_request(&json!({
        "type": "inline_autofill_request",
        "origin": "https://login.example",
        "kind": "password",
        "rect": { "x": 40.0, "top": 120.0, "y": 160.0, "width": 280.0, "height": 40.0 },
    }))
    .expect("valid request with full rect");
    assert_eq!(
        full.rect,
        Some(InlineAutofillAnchorRect {
            x: 40.0,
            top: 120.0,
            y: 160.0,
            width: 280.0,
            height: 40.0,
        })
    );

    // Partial rect omitting top derives (y - height).max(0.0).
    let partial = parse_inline_autofill_request(&json!({
        "type": "inline_autofill_request",
        "origin": "https://login.example",
        "kind": "password",
        "rect": { "x": 12.0, "y": 150.0, "width": 200.0, "height": 34.0 },
    }))
    .expect("valid request omitting top");
    assert_eq!(partial.rect.map(|r| r.top), Some(116.0));

    let clamped_top = parse_inline_autofill_request(&json!({
        "type": "inline_autofill_request",
        "origin": "https://login.example",
        "kind": "card",
        "rect": { "x": 0.0, "y": 20.0, "width": 180.0, "height": 40.0 },
    }))
    .expect("valid request clamping derived top to 0");
    assert_eq!(clamped_top.rect.map(|r| r.top), Some(0.0));

    // Malformed rects must degrade gracefully to rect: None while accepting the request.
    for bad_rect in [
        json!("not-an-object"),
        json!(null),
        json!({ "x": "NaN", "top": 10.0, "y": 40.0, "width": 100.0, "height": 30.0 }),
        json!({ "x": 10.0, "top": null, "y": 40.0, "width": 100.0, "height": 30.0 }),
        json!({ "x": -10_001.0, "top": 10.0, "y": 40.0, "width": 100.0, "height": 30.0 }),
        json!({ "x": 10.0, "top": 10.0, "y": 50_001.0, "width": 100.0, "height": 30.0 }),
        json!({ "x": 10.0, "top": 10.0, "y": 40.0, "width": -1.0, "height": 30.0 }),
        json!({ "x": 10.0, "top": 10.0, "y": 40.0, "width": 100.0, "height": 50_001.0 }),
        json!({ "x": 10.0, "y": 40.0, "width": 100.0 }),
    ] {
        let req = parse_inline_autofill_request(&json!({
            "type": "inline_autofill_request",
            "origin": "https://login.example",
            "kind": "address",
            "rect": bad_rect,
        }))
        .expect("request stays valid when rect is malformed");
        assert_eq!(req.rect, None, "expected None for bad rect {bad_rect}");
    }
}

#[test]
fn element_zapper_overlay_uses_closed_shadow_dom_symbol_and_zero_globals() {
    let js = build_element_zapper_js("tok-zapper-123");
    assert!(js.contains("attachShadow({ mode: 'closed' })"));
    assert!(js.contains("Symbol('aetherZapperHost')"));
    assert!(js.contains("__aetherZapper"));
    assert!(js.contains("tok-zapper-123"));
    assert!(!js.contains("window.__aether"));
    let stop_js = build_stop_element_zapper_js("tok-zapper-123");
    assert!(stop_js.contains("aether-zapper-stop-"));
    assert!(stop_js.contains("tok-zapper-123"));
}
