use super::clipboard::bounded_utf16_nul_slice;
use super::scripts::{
    build_combined_page_bridge_js, build_media_and_scroll_monitor_js,
    build_outbound_tab_bridge_payload, build_password_manager_js, build_selection_mini_toolbar_js,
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
fn selection_toolbar_blocks_fullscreen_and_editable_and_supports_card_translation() {
    let js =
        build_selection_mini_toolbar_js("tok123", "out456", &LocaleStrings::for_language("en"));
    assert!(js.contains("document.fullscreenElement || document.webkitFullscreenElement"));
    assert!(js.contains("fullscreenchange"));
    assert!(js.contains("deepActiveElement"));
    assert!(js.contains("isEditableTarget(sel.anchorNode) || isEditableTarget(sel.focusNode)"));
    assert!(js.contains("attachShadow({ mode: 'closed' })"));
    assert!(js.contains("all: initial !important;"));
    assert!(js.contains("position: fixed !important;"));
    assert!(js.contains("z-index: 2147483647 !important;"));
    assert!(js.contains("showPopover"));
    assert!(!js.contains("ev.isTrusted !== true"));
    assert!(!js.contains("ev.isTrusted === false"));
    assert!(js.contains("d.__aetherOutToken !== outTokenVal"));
    assert!(!js.contains("d.__aetherToken !== tokenVal"));
    assert!(js.contains("out456"));
    assert!(js.contains("selection-translation-start"));
    assert!(js.contains("selection-translation-result"));
    assert!(js.contains("selection-theme"));
    assert!(js.contains("v.localService !== true"));
    assert!(js.contains("window.visualViewport"));
    assert!(js.contains("translate-page"));
    assert!(js.contains("set-target-lang"));
    assert!(js.contains("showSelectionTranslation"));
    assert!(!js.contains("document.addEventListener('scroll', removePill, true)"));
    assert!(!js.contains("navigator.clipboard.writeText"));
    for forbidden in [
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        "document.write",
        "DOMParser",
        "new Function",
    ] {
        assert!(
            !js.contains(forbidden),
            "forbidden DOM sink {forbidden} in selection toolbar JS"
        );
    }
}

#[test]
fn selection_bridge_parser_validates_utf8_multibyte_request_id_and_langs() {
    use super::scripts::map_selection_theme_scheme;
    use super::{
        parse_selection_bridge_message, validate_selection_request_id, SelectionBridgeAction,
    };

    // Multi-byte Turkish/Arabic/CJK selection exceeding 8192 UTF-8 bytes must pass!
    let cjk_4000: String = std::iter::repeat_n('漢', 4000).collect();
    assert!(cjk_4000.len() > 8192);
    assert_eq!(
        parse_selection_bridge_message(&json!({
            "__aetherSelection": "translate",
            "requestId": "sel-abc_123",
            "text": cjk_4000,
            "sourceLang": "auto",
            "targetLang": "tr",
        })),
        Some(SelectionBridgeAction::Translate {
            request_id: "sel-abc_123".to_string(),
            text: cjk_4000,
            source_lang: "auto".to_string(),
            target_lang: Some("tr".to_string()),
            truncated: false,
        })
    );

    // >5000 chars truncates cleanly and flags `truncated: true`.
    let long_ascii: String = std::iter::repeat_n('a', 5200).collect();
    match parse_selection_bridge_message(&json!({
        "__aetherSelection": "translate",
        "requestId": "req-long",
        "text": long_ascii,
    })) {
        Some(SelectionBridgeAction::Translate {
            text,
            truncated,
            source_lang,
            target_lang,
            ..
        }) => {
            assert_eq!(text.chars().count(), 5000);
            assert!(truncated);
            assert_eq!(source_lang, "auto");
            assert_eq!(target_lang, None);
        }
        other => panic!("expected truncated Translate action, got {other:?}"),
    }

    // Strict requestId validation & BCP-47 rejection.
    assert_eq!(
        validate_selection_request_id("sel-01_AZ").as_deref(),
        Some("sel-01_AZ")
    );
    assert!(validate_selection_request_id("").is_none());
    assert!(validate_selection_request_id("../evil").is_none());
    assert!(validate_selection_request_id("has space").is_none());
    assert!(validate_selection_request_id(&"a".repeat(65)).is_none());

    assert!(parse_selection_bridge_message(&json!({
        "__aetherSelection": "translate",
        "text": "hello",
        "targetLang": "en&evil=1",
    }))
    .is_none());
    assert!(parse_selection_bridge_message(&json!({
        "__aetherSelection": "translate",
        "text": "hello",
        "targetLang": "auto",
    }))
    .is_none());
    assert_eq!(
        parse_selection_bridge_message(&json!({ "__aetherSelection": "translate-page" })),
        Some(SelectionBridgeAction::TranslatePage)
    );
    assert_eq!(
        parse_selection_bridge_message(&json!({
            "__aetherSelection": "set-target-lang",
            "targetLang": "zh-cn",
        })),
        Some(SelectionBridgeAction::SetTargetLang {
            target_lang: "zh-CN".to_string(),
        })
    );
    assert!(parse_selection_bridge_message(&json!({
        "__aetherSelection": "unknown-action",
        "text": "hello",
    }))
    .is_none());

    assert_eq!(map_selection_theme_scheme("light"), "light");
    assert_eq!(map_selection_theme_scheme("paper"), "light");
    assert_eq!(map_selection_theme_scheme("dark"), "dark");
    assert_eq!(map_selection_theme_scheme("midnight"), "dark");
    assert_eq!(map_selection_theme_scheme("nord"), "dark");
    assert_eq!(map_selection_theme_scheme("rose-pine"), "dark");
    assert_eq!(map_selection_theme_scheme("forest"), "dark");
    assert_eq!(map_selection_theme_scheme("system"), "auto");
}

#[test]
fn selection_toolbar_rtl_locale_injects_direction_and_labels() {
    let js =
        build_selection_mini_toolbar_js("tok-rtl", "out-rtl", &LocaleStrings::for_language("ar"));
    assert!(js.contains("let uiDir = \"rtl\";"));
    assert!(js.contains("let uiLocale = \"ar\";"));
    assert!(js.contains("ترجمة"));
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
    let js = build_combined_page_bridge_js(
        "tok-combined-999",
        "out-combined-888",
        &LocaleStrings::for_language("en"),
    );
    assert!(!js.contains("let selectionInit = false;"));
    assert!(!js.contains("let passwordMgrInit = false;"));
    assert!(!js.contains("let mediaScrollInit = false;"));
    assert!(js.contains("showSelectionTranslation"));
    assert!(js.contains("selectionLabels"));
    assert!(js.contains("tok-combined-999"));
    assert!(js.contains("out-combined-888"));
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
    assert_eq!(
        js.matches("if (e.isTrusted && el.value && el.value.trim()) lastUser = el.value.trim();")
            .count(),
        2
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
fn outbound_tab_bridge_payload_never_embeds_inbound_auth_token() {
    let inbound = "inbound-secret-token-aaa";
    let outbound = "outbound-nonce-bbb";
    let encoded = build_outbound_tab_bridge_payload(
        outbound,
        json!({
            "__aetherBridge": "selection-translation",
            "__aetherToken": inbound,
            "text": "hello",
        }),
    );
    assert!(!encoded.contains(inbound));
    assert!(!encoded.contains("\"__aetherToken\""));
    assert!(encoded.contains("\"__aetherOutToken\":\"outbound-nonce-bbb\""));
}

#[test]
fn element_zapper_overlay_uses_closed_shadow_dom_symbol_and_zero_globals() {
    let js = build_element_zapper_js("tok-zapper-123", "stop-nonce-456");
    assert!(js.contains("attachShadowFn.call(host, { mode: 'closed' })"));
    assert!(js.contains("const jsonStringify = JSON.stringify;"));
    assert!(js.contains("const objectCreate = Object.create;"));
    assert!(js.contains("const CustomEventCtor = window.CustomEvent;"));
    assert!(js.contains("const payload = objectCreate(null);"));
    assert!(js.contains("Symbol('aetherZapperHost')"));
    assert!(js.contains("__aetherZapper"));
    assert!(js.contains("tok-zapper-123"));
    assert!(js.contains("stop-nonce-456"));
    assert!(!js.contains("'aether-zapper-stop-' + TOKEN"));
    assert!(!js.contains("window.__aether"));
    let stop_js = build_stop_element_zapper_js("stop-nonce-456");
    assert!(stop_js.contains("aether-zapper-stop-"));
    assert!(stop_js.contains("stop-nonce-456"));
    assert!(!stop_js.contains("tok-zapper-123"));
}

#[test]
fn zapper_inbound_token_is_strictly_isolated_from_full_bridge_messages() {
    use super::bridge::{
        classify_bridge_message_auth, parse_zapper_bridge_message, BridgeMessageAuth,
    };

    let inbound = "inbound-bridge-secret-111";
    let zapper = "zapper-scoped-secret-222";

    assert_eq!(
        classify_bridge_message_auth(
            &json!({ "__aetherToken": zapper, "__aetherZapper": { "action": "selected", "selector": ".ad" } }),
            inbound,
            zapper,
        ),
        BridgeMessageAuth::ZapperOnly
    );
    assert_eq!(
        classify_bridge_message_auth(
            &json!({ "__aetherToken": zapper, "__aetherPassword": "submitted", "password": "pw" }),
            inbound,
            zapper,
        ),
        BridgeMessageAuth::ZapperOnly
    );
    assert_eq!(
        classify_bridge_message_auth(
            &json!({ "__aetherToken": inbound, "__aetherPassword": "form-detected" }),
            inbound,
            zapper,
        ),
        BridgeMessageAuth::FullBridge
    );
    assert_eq!(
        classify_bridge_message_auth(
            &json!({ "__aetherToken": "wrong-token", "__aetherZapper": { "action": "stopped" } }),
            inbound,
            zapper,
        ),
        BridgeMessageAuth::Rejected
    );

    // Zapper parser only accepts selected (non-empty selector) and stopped; ignores password/autofill/selection.
    assert_eq!(
        parse_zapper_bridge_message(&json!({
            "__aetherZapper": { "action": "selected", "selector": " .banner ", "stopped": false }
        })),
        Some((".banner".to_string(), false))
    );
    assert_eq!(
        parse_zapper_bridge_message(&json!({
            "__aetherZapper": { "action": "stopped" }
        })),
        Some((String::new(), true))
    );
    assert_eq!(
        parse_zapper_bridge_message(&json!({
            "__aetherPassword": "submitted",
            "password": "secret"
        })),
        None
    );
    assert_eq!(
        parse_zapper_bridge_message(&json!({
            "type": "inline_autofill_request",
            "origin": "https://example.com",
            "kind": "password"
        })),
        None
    );
}

#[test]
fn selection_toolbar_caches_object_keys_before_page_scripts_run() {
    let js =
        build_selection_mini_toolbar_js("tok123", "out456", &LocaleStrings::for_language("en"));
    assert!(js.contains("const objectKeys = Object.keys;"));
    assert!(!js.contains("Object.keys("));
}

#[test]
fn clipboard_privacy_metadata_includes_all_windows_exclusion_formats() {
    use super::clipboard::CLIPBOARD_PRIVACY_FORMATS;

    assert!(CLIPBOARD_PRIVACY_FORMATS
        .iter()
        .any(|&(name, val)| name == "ExcludeClipboardContentFromMonitorProcessing" && val == 1));
    assert!(CLIPBOARD_PRIVACY_FORMATS
        .iter()
        .any(|&(name, val)| name == "CanIncludeInClipboardHistory" && val == 0));
    assert!(CLIPBOARD_PRIVACY_FORMATS
        .iter()
        .any(|&(name, val)| name == "CanUploadToCloudClipboard" && val == 0));
}

#[test]
fn origin_scoped_autofill_scripts_validate_origin_and_reject_invalid_schemes() {
    use super::scripts::{
        build_credentials_fill_script, build_generated_password_fill_script, build_webrtc_guard_js,
    };

    let cred_js = build_credentials_fill_script(
        "alice@example.com",
        "s3cr3t!",
        Some("https://Example.COM:443/login?next=/home"),
        false,
    )
    .expect("valid origin must build credentials script");
    assert!(cred_js.contains("if (window !== window.top) return false;"));
    assert!(
        cred_js.contains("if (window.location.origin !== \"https://example.com\") return false;")
    );

    let gen_js =
        build_generated_password_fill_script("NewPass#2026", Some("http://127.0.0.1:8080/signup"))
            .expect("valid origin must build generated password script");
    assert!(
        gen_js.contains("if (window.location.origin !== \"http://127.0.0.1:8080\") return false;")
    );

    for bad_origin in [
        "",
        "javascript:alert(1)",
        "file:///C:/a.html",
        "data:text/html,hi",
    ] {
        assert!(build_credentials_fill_script("u", "p", Some(bad_origin), false).is_err());
        assert!(build_generated_password_fill_script("p", Some(bad_origin)).is_err());
    }

    let webrtc_js = build_webrtc_guard_js();
    assert!(webrtc_js.contains("objectCreate(Orig.prototype)"));
    assert!(webrtc_js.contains("objectCreate(null)"));
    assert!(webrtc_js.contains("defineProperty(wrappedProto, 'constructor'"));
    assert!(webrtc_js.contains("value: 'relay'"));
    assert!(webrtc_js.contains("value: []"));
    assert!(webrtc_js.contains("writable: false"));
    assert!(webrtc_js.contains("configurable: false"));
    assert!(!webrtc_js.contains("Wrapped.prototype = Orig.prototype"));
    assert!(webrtc_js.contains("RTCPeerConnection"));
    assert!(webrtc_js.contains("webkitRTCPeerConnection"));
    assert!(!webrtc_js.contains("__aether"));
}
