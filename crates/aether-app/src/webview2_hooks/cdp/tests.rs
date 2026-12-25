use super::{
    build_cdp_capture_screenshot_params, build_clear_origin_storage_cdp_params,
    build_find_in_page_script, parse_png_dimensions,
};
use aether_core::models::ScreenshotClip;
use serde_json::Value;

#[test]
fn cdp_clear_origin_storage_params_validate_and_canonicalize() {
    let params_raw = build_clear_origin_storage_cdp_params("https://Example.com/some/path?q=1")
        .expect("http/https origin should be accepted");
    let parsed: Value = serde_json::from_str(&params_raw).expect("valid cdp json");
    assert_eq!(parsed["origin"], "https://example.com");
    assert_eq!(
        parsed["storageTypes"],
        "cookies,local_storage,indexeddb,cache_storage,service_workers"
    );

    assert!(build_clear_origin_storage_cdp_params("").is_none());
    assert!(build_clear_origin_storage_cdp_params("javascript:alert(1)").is_none());
    assert!(build_clear_origin_storage_cdp_params("aether://settings").is_none());
}

#[test]
fn png_ihdr_dimensions_and_region_clip_params_parse_accurately() {
    let mut fake_png = vec![0u8; 32];
    fake_png[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
    fake_png[12..16].copy_from_slice(b"IHDR");
    fake_png[16..20].copy_from_slice(&1280u32.to_be_bytes());
    fake_png[20..24].copy_from_slice(&720u32.to_be_bytes());
    assert_eq!(parse_png_dimensions(&fake_png), Some((1280, 720)));
    assert_eq!(parse_png_dimensions(&fake_png[..10]), None);

    let params: Value = serde_json::from_str(&build_cdp_capture_screenshot_params(
        Some(ScreenshotClip {
            x: 10,
            y: 20,
            width: 320,
            height: 180,
        }),
        false,
    ))
    .unwrap();
    assert_eq!(params["format"], "png");
    assert_eq!(params["clip"]["x"], 10);
    assert_eq!(params["clip"]["y"], 20);
    assert_eq!(params["clip"]["width"], 320);
    assert_eq!(params["clip"]["height"], 180);
    assert_eq!(params["clip"]["scale"], 1);
}

#[test]
fn find_in_page_script_supports_5000_matches_shadow_dom_and_same_origin_iframes() {
    let script = build_find_in_page_script("aether", true, false, false);
    assert!(script.contains("const MAX_MATCHES = 5000;"));
    assert!(!script.contains("ranges.length < 500)"));
    assert!(script.contains("n.shadowRoot"));
    assert!(script.contains("n.contentDocument"));
    assert!(script.contains("CSS.highlights"));
    assert!(!script.contains("window.__aetherFind"));
    assert!(script.contains("Object.defineProperty(window, FIND_KEY"));
    let stop_script = super::find::build_stop_find_script();
    assert!(!stop_script.contains("window.__aetherFind"));
    assert!(stop_script.contains("delete window[FIND_KEY]"));

    // Ephemeral keys differ across calls (no process-wide static key).
    let s1 = build_find_in_page_script("a", true, false, false);
    let s2 = build_find_in_page_script("a", true, false, false);
    assert_ne!(s1, s2);
}

#[cfg(target_os = "windows")]
#[test]
fn translate_extract_template_loads_and_substitutes_placeholders() {
    let script = super::translate_reader::build_extract_segments_script(
        "secret-nonce-42",
        crate::translator::TranslateRenderMode::Bilingual,
        true,
    );
    assert!(!script.contains("__AETHER_TRANSLATE_"));
    assert!(script.contains("\"secret-nonce-42\""));
    assert!(script.contains("\"bilingual\""));
    assert!(script.contains("slot.extract(true)"));
    assert!(!script.contains("innerHTML"));
    assert!(!script.contains("DOMParser"));
}
