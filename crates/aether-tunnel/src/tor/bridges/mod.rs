//! Tor bridge line parsing, pluggable transport verification, and censored-network discovery.

mod discovery;
mod parse;
mod pt_verify;
#[cfg(target_os = "windows")]
mod pt_verify_win;

pub use self::discovery::{
    classify_bridge_transport, BridgeDiscoveryState, CachedBridgeRecord, TorBridgeCacheEnvelope,
    TorBridgeDiscovery, TorBridgeTransport, BRIDGE_CACHE_VERSION, DEFAULT_BRIDGE_CACHE_TTL_MS,
    DEFAULT_DIRECT_PROBE_TIMEOUT_MS, DEFAULT_STALL_BOOTSTRAP_PCT,
};
pub(crate) use self::parse::sanitize_bridge_lines;
pub use self::parse::{parse_tor_bridge_lines, BridgeLineError, ParsedBridges};
#[cfg(all(test, target_os = "windows"))]
pub(in crate::tor) use self::pt_verify::{
    grant_untrusted_write_acl_for_test, restrict_dir_acl_for_test, restrict_file_acl_for_test,
};
#[cfg(test)]
pub(in crate::tor) use self::pt_verify::{is_strictly_contained_with_sep, resolve_pt_binary_file};
pub use self::pt_verify::{
    resolve_pt_binary_path, resolve_pt_binary_path_with_verifier, sha256_file_hex,
    verify_pt_binary_file, verify_pt_binary_with_policy,
};
pub(in crate::tor) use self::pt_verify::{
    resolve_pt_binary_path_pinned_with_verifier, verify_pt_binary_with_policy_handle,
};
