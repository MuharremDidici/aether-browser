//! Shared CRX2/CRX3/ZIP extension packaging, signature verification, and `manifest.json`
//! parsing (enabled via the optional `extensions-pkg` Cargo feature).

mod archive;
mod crx;
mod manifest;

#[cfg(test)]
mod tests;

pub use archive::{
    extract_crx_or_zip, extract_extension_archive, extract_zip_bounded, is_windows_reserved_name,
    validate_zip_entry_path, ArchiveExtractReport,
};
pub use crx::{
    chromium_id_from_manifest_key, chromium_id_from_public_key, chromium_id_from_raw_bytes,
    extract_crx_chromium_id, parse_crx_header, strip_crx_header, verify_crx_publisher_signature,
    verify_crx_signature, CrxFormat, CrxHeaderInfo, CrxKeyProof, CrxSignatureAlg, PublisherKeyPin,
};
pub use manifest::{
    build_update_check_url, parse_cws_update_manifest_xml, parse_manifest_json,
    plan_extension_updates, select_best_extension_icon, CwsUpdateManifestEntry, ExtensionManifest,
    ExtensionUpdateCheck, Mv2Policy, TrackedExtension,
};

/// Maximum cumulative uncompressed size allowed for a single extension archive (64 MB).
pub const MAX_EXTENSION_UNCOMPRESSED_BYTES: usize = 64 * 1024 * 1024;

/// Maximum number of entries allowed inside a single extension archive.
pub const MAX_EXTENSION_FILES: usize = 2_048;

/// Default interval between extension `update_url` checks (6 hours).
pub const DEFAULT_UPDATE_CHECK_INTERVAL_SECS: u64 = 6 * 3600;

/// Chrome Web Store CRX3 download endpoint.
pub const CWS_CRX_UPDATE_ENDPOINT: &str = "https://clients2.google.com/service/update2/crx";

/// Validates that `id` is a 32-character Chromium extension ID (`'a'..='p'`).
pub fn is_valid_chromium_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b))
}
