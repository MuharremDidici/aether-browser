//! Chrome DevTools Protocol (CDP), page extraction, capture, print-to-PDF, and find-in-page hooks.

pub mod ax_tree;
#[cfg(target_os = "windows")]
mod capture;
#[cfg(target_os = "windows")]
mod control;
mod find;
#[cfg(not(target_os = "windows"))]
mod stub;
#[cfg(test)]
mod tests;
#[cfg(target_os = "windows")]
mod translate_reader;

use aether_core::models::ScreenshotClip;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// A translatable page segment extracted from the live DOM (including open Shadow DOM & attrs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageTranslateSegment {
    pub id: u32,
    pub text: String,
    #[serde(default)]
    pub is_html: bool,
    #[serde(default)]
    pub tier: u8,
}

/// Structured result returned by the page DOM translation extractor.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageTranslateExtractPayload {
    #[serde(default)]
    pub segments: Vec<PageTranslateSegment>,
    #[serde(default)]
    pub skipped_count: usize,
    #[serde(default)]
    pub total_candidates: usize,
    #[serde(default)]
    pub page_lang: Option<String>,
    #[serde(default)]
    pub doc_url: String,
    #[serde(default)]
    pub controller_ready: bool,
}

/// A translated segment pushed incrementally into the page controller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageTranslateApplyItem {
    pub id: u32,
    pub text: String,
    #[serde(default)]
    pub is_html: bool,
}

/// A verified `http(s)` anchor or single-link card target extracted for Aether Work.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WorkExtractedLink {
    pub id: String,
    pub url: String,
    #[serde(default)]
    pub label: String,
}

/// Extracts `(width, height)` from a PNG IHDR chunk (bytes 16..24).
pub fn parse_png_dimensions(png_bytes: &[u8]) -> Option<(u32, u32)> {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if png_bytes.len() < 24 || &png_bytes[..8] != PNG_SIG || &png_bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([png_bytes[16], png_bytes[17], png_bytes[18], png_bytes[19]]);
    let height = u32::from_be_bytes([png_bytes[20], png_bytes[21], png_bytes[22], png_bytes[23]]);
    Some((width, height))
}

/// Builds JSON parameters for CDP `Page.captureScreenshot`.
pub fn build_cdp_capture_screenshot_params(
    clip: Option<ScreenshotClip>,
    capture_beyond_viewport: bool,
) -> String {
    match clip {
        Some(c) => json!({
            "format": "png",
            "clip": {
                "x": c.x,
                "y": c.y,
                "width": c.width.max(1),
                "height": c.height.max(1),
                "scale": 1
            }
        })
        .to_string(),
        None => json!({
            "format": "png",
            "captureBeyondViewport": capture_beyond_viewport
        })
        .to_string(),
    }
}

/// Builds JSON parameters for CDP `Storage.clearDataForOrigin` (forgetful browsing).
pub fn build_clear_origin_storage_cdp_params(origin: &str) -> Option<String> {
    let trimmed = origin.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return None;
    }
    let canonical = parsed.origin().ascii_serialization();
    Some(
        json!({
            "origin": canonical,
            "storageTypes": "cookies,local_storage,indexeddb,cache_storage,service_workers"
        })
        .to_string(),
    )
}

#[cfg(test)]
pub(crate) use find::build_find_in_page_script;

#[cfg(target_os = "windows")]
pub use capture::{
    capture_fullpage_screenshot_raw_cdp, capture_region_screenshot_raw_cdp,
    capture_screenshot_async_opt, capture_viewport_screenshot_raw_cdp, print_to_pdf_async,
};
#[cfg(target_os = "windows")]
pub use control::{
    apply_network_throttle_cdp, clear_origin_storage_cdp, clear_origin_storage_cdp_with_done,
    collect_garbage_cdp,
};
#[cfg(target_os = "windows")]
pub(crate) use find::cleanup_find_store_key;
#[cfg(target_os = "windows")]
pub use find::{find_in_page, stop_find};
#[cfg(target_os = "windows")]
pub use translate_reader::{
    apply_translated_chunk, extract_page_segments_async, extract_reader_content_async,
    extract_translatable_nodes_async, extract_work_dom_async, restore_page_translation,
    set_page_translate_mode,
};

#[cfg(not(target_os = "windows"))]
pub(crate) use stub::cleanup_find_store_key;
#[cfg(not(target_os = "windows"))]
pub use stub::{
    apply_network_throttle_cdp, apply_translated_chunk, capture_fullpage_screenshot_raw_cdp,
    capture_region_screenshot_raw_cdp, capture_screenshot_async_opt,
    capture_viewport_screenshot_raw_cdp, clear_origin_storage_cdp,
    clear_origin_storage_cdp_with_done, collect_garbage_cdp, extract_page_segments_async,
    extract_reader_content_async, extract_translatable_nodes_async, extract_work_dom_async,
    find_in_page, print_to_pdf_async, restore_page_translation, set_page_translate_mode, stop_find,
};
