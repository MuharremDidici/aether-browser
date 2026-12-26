//! Extension `manifest.json` parsing, MV2 opt-in policy, and 6-hour `update_url` planner
//! (delegated to `aether-core::extensions_pkg`).

use super::{is_valid_chromium_id, CwsError};
pub use aether_core::extensions_pkg::{
    parse_cws_update_manifest_xml, plan_extension_updates, CwsUpdateManifestEntry,
    ExtensionManifest, ExtensionUpdateCheck, Mv2Policy, TrackedExtension,
};

/// Parses and validates an extension's `manifest.json` (MV2 or MV3).
pub fn parse_manifest_json(raw: &str) -> Result<ExtensionManifest, CwsError> {
    aether_core::extensions_pkg::parse_manifest_json(raw).map_err(CwsError::InvalidManifest)
}

/// Validates and builds an extension update-check URL from `update_url`, `chromium_id`, and `version`.
pub fn build_update_check_url(
    update_url: &str,
    chromium_id: &str,
    current_version: &str,
) -> Result<String, CwsError> {
    let id = chromium_id.trim().to_ascii_lowercase();
    if !is_valid_chromium_id(&id) {
        return Err(CwsError::InvalidExtensionId(chromium_id.to_string()));
    }
    aether_core::extensions_pkg::build_update_check_url(update_url, &id, current_version)
        .map_err(CwsError::InvalidUrl)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_update_manifest_enforces_attr_boundaries_and_unescapes_entities() {
        let xml = r#"
        <gupdate>
          <app appid="cjpalhdlnbpafiamejdnhcphjbkeiagm">
            <updatecheck data-version="9.9.9" codebase="https://example.com/a.crx?foo=1&amp;bar=2" version="1.2.3"/>
          </app>
        </gupdate>"#;
        let entries = parse_cws_update_manifest_xml(xml);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].version, "1.2.3");
        assert_eq!(entries[0].codebase, "https://example.com/a.crx?foo=1&bar=2");
    }
}
