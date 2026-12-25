#![no_main]

//! Fuzz target for `aether-core::byoc_sync::webdav` and BYOC path validation APIs.
//!
//! Note: `extract_webdav_hrefs` is currently private (`fn`) inside
//! `crates/aether-core/src/byoc_sync/webdav.rs`, so this target exercises the nearest
//! public WebDAV/BYOC wrappers (`ByocWebDavTransport::validate_url_syntax`,
//! `ByocWebDavTransport::new` with proxy mode to skip DNS, and canonical path formatters).

use aether_core::byoc_sync::{
    format_byoc_checkpoint_rel_path, format_byoc_delta_rel_path, format_hlc_filename_part,
    ByocWebDavAuth, ByocWebDavTransport,
};
use aether_core::sync::HlcTimestamp;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let input = String::from_utf8_lossy(data);
    let trimmed = input.trim();

    if let Ok(normalized) = ByocWebDavTransport::validate_url_syntax(trimmed) {
        let lower = normalized.to_ascii_lowercase();
        assert!(
            lower.starts_with("https://"),
            "WebDAV URL syntax validator must enforce https://, got {normalized}"
        );
        assert!(
            !normalized.contains('#'),
            "Normalized WebDAV URL must not contain a fragment: {normalized}"
        );
    }

    // Proxy mode skips OS DNS resolution so construction stays completely offline.
    let _ = ByocWebDavTransport::new(
        trimmed,
        ByocWebDavAuth::Basic {
            username: input.to_string(),
            password: input.to_string(),
        },
        Some("http://127.0.0.1:1"),
    );
    let _ = ByocWebDavTransport::new(
        trimmed,
        ByocWebDavAuth::Bearer(input.to_string()),
        Some("http://127.0.0.1:1"),
    );

    let seq = if data.len() >= 8 {
        u64::from_le_bytes(data[..8].try_into().unwrap())
    } else {
        0
    };
    let physical_ms = if data.len() >= 16 {
        u64::from_le_bytes(data[8..16].try_into().unwrap())
    } else {
        1_700_000_000_000
    };
    let logical = if data.len() >= 20 {
        u32::from_le_bytes(data[16..20].try_into().unwrap())
    } else {
        0
    };
    let hlc = HlcTimestamp::new(physical_ms, logical, input.to_string());
    let _ = format_hlc_filename_part(&hlc);

    if let Ok(rel) = format_byoc_delta_rel_path(trimmed, &hlc, seq) {
        assert!(
            !rel.contains(".."),
            "BYOC delta path contained traversal: {rel}"
        );
        assert!(
            !rel.contains('\\'),
            "BYOC delta path contained backslash: {rel}"
        );
        assert!(
            rel.starts_with("AetherSyncV2/deltas/") && rel.ends_with(".delta.enc"),
            "Unexpected BYOC delta path shape: {rel}"
        );
    }

    if let Ok(rel) = format_byoc_checkpoint_rel_path(trimmed, &hlc) {
        assert!(
            !rel.contains(".."),
            "BYOC checkpoint path contained traversal: {rel}"
        );
        assert!(
            !rel.contains('\\'),
            "BYOC checkpoint path contained backslash: {rel}"
        );
        assert!(
            rel.starts_with("AetherSyncV2/checkpoints/") && rel.ends_with(".ckpt.enc"),
            "Unexpected BYOC checkpoint path shape: {rel}"
        );
    }
});
