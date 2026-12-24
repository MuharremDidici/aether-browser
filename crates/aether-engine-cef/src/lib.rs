//! CEF Chrome Runtime (`CEF_RUNTIME_STYLE_CHROME`) backend for Aether Browser.
//!
//! Compiles in pure Rust by default (`default = []`) with zero CMake/Ninja/CEF
//! binary dependencies. Enable the `cef-native` feature flag to expose typed
//! FFI wrappers over `cef::BrowserSettings`, `cef::RequestContextSettings`,
//! and `cef::RuntimeStyle`.

pub mod bootstrap;
pub mod cws;
#[cfg(feature = "cef-native")]
pub mod native_bridge;
pub mod runtime;

pub use bootstrap::{
    compute_file_sha256, current_cef_os_arch, discover_cef_runtime, stage_and_extract_runtime_zip,
    validate_archive_json, verify_bytes_sha256, verify_file_sha256, ArchiveMetadata,
    BootstrapAction, BootstrapError, CefRuntimeArtifactSpec, CefRuntimeDiscovery,
    RuntimeBootstrapOrchestrator, DEFAULT_CEF_VERSION,
};
pub use cws::{
    build_cws_crx3_download_url, build_update_check_url, chromium_id_from_manifest_key,
    chromium_id_from_public_key, extract_crx_or_zip, extract_cws_id_from_store_url,
    is_valid_chromium_id, parse_crx_header, parse_cws_update_manifest_xml, parse_manifest_json,
    plan_extension_updates, verify_crx_publisher_signature, AetherExtensionBridge,
    ArchiveExtractReport, BridgeContextMenuItem, BridgeTabSnapshot, CrxFormat, CrxHeaderInfo,
    CrxSignatureAlg, CwsDownloadParams, CwsError, ExtensionActionPopupHost, ExtensionManifest,
    ExtensionUpdateCheck, Mv2Policy, PublisherKeyPin, SidePanelRoute, SidePanelRouter,
    TrackedExtension, DEFAULT_UPDATE_CHECK_INTERVAL_SECS, MAX_EXTENSION_FILES,
    MAX_EXTENSION_UNCOMPRESSED_BYTES,
};
pub use runtime::{
    build_anti_fingerprint_payload, resolve_request_context_path, serialize_proxy_preference,
    serialize_webrtc_preference, AntiFingerprintInjectionDescriptor, CefChromeBackend,
    CefInterceptOutcome, CefNetworkInterceptor, CefRequestContextConfig, CefRuntimeConfig,
    CefRuntimeStyle, CefSettingsSpec, ScriptRunAt,
};
