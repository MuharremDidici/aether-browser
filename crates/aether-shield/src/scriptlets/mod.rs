//! Standard open-source uBlock Origin / Brave scriptlet library, `$redirect` surrogate
//! resources, and Next-Gen Deterministic Anti-Fingerprinting for Aether Shield.
//!
//! Covers 35+ uBO/Brave-compatible scriptlets + redirect surrogates registered into
//! `adblock::Engine::use_resources`, plus deterministic per-session + per-eTLD+1
//! anti-fingerprinting that protects BOTH top-level documents and all nested iframes.

mod anti_fp;
mod js_dom;
mod js_timers_net;
mod js_traps;
mod surrogates;

#[cfg(test)]
mod tests;

use std::sync::{Arc, OnceLock};

use adblock::resources::{
    InMemoryResourceStorage, MimeType, PermissionMask, Resource, ResourceImpl,
    ResourceStorageBackend, ResourceType,
};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;

pub use self::anti_fp::{
    build_anti_fingerprint_script, build_anti_fingerprint_script_with_exclusions,
};
pub use self::surrogates::{
    decode_adblock_redirect_data_url, fallback_surrogate_for_request, standard_redirect_surrogates,
};

use self::js_dom::{
    CLOSE_WINDOW_JS, COOKIE_REMOVER_JS, NO_TOPICS_JS, OVERLAY_BUSTER_JS, REMOVE_ATTR_JS,
    REMOVE_CLASS_JS, REMOVE_NODE_TEXT_JS, SET_ATTR_JS, SET_COOKIE_JS, SET_LOCAL_STORAGE_ITEM_JS,
    SET_SESSION_STORAGE_ITEM_JS, SPOOF_CSS_JS, YT_AD_CLEANER_JS,
};
use self::js_timers_net::{
    DISABLE_NEWTAB_LINKS_JS, HREF_SANITIZER_JS, NANO_SIB_JS, NANO_STB_JS, NOBAB_JS, NOWEBRTC_JS,
    PREVENT_ADD_EVENT_LISTENER_JS, PREVENT_FETCH_JS, PREVENT_RAF_IF_JS, PREVENT_SET_INTERVAL_JS,
    PREVENT_SET_TIMEOUT_JS, PREVENT_XHR_JS, WEBRTC_IF_JS, WINDOW_OPEN_DEFUSER_JS,
};
use self::js_traps::{
    ABORT_CURRENT_SCRIPT_JS, ABORT_ON_PROPERTY_READ_JS, ABORT_ON_PROPERTY_WRITE_JS,
    ABORT_ON_STACK_TRACE_JS, JSON_PRUNE_FETCH_RESPONSE_JS, JSON_PRUNE_JS,
    JSON_PRUNE_XHR_RESPONSE_JS, NOEVAL_IF_JS, NOEVAL_SILENT_JS, SET_CONSTANT_JS,
    TRUSTED_REPLACE_FETCH_RESPONSE_JS, TRUSTED_REPLACE_XHR_RESPONSE_JS,
};

/// Permission bit required by high-privilege scriptlets (`trusted-replace-fetch-response`,
/// `trusted-replace-xhr-response`) so untrusted custom filter lists cannot activate them.
pub const TRUSTED_SCRIPTLET_PERMISSION: PermissionMask = PermissionMask::from_bits(1);

fn js_scriptlet_with_permission(
    name: &str,
    aliases: &[&str],
    source: &str,
    permission: PermissionMask,
) -> Resource {
    Resource {
        name: name.to_string(),
        aliases: aliases.iter().map(|s| (*s).to_string()).collect(),
        kind: ResourceType::Mime(MimeType::ApplicationJavascript),
        content: B64.encode(source.trim()),
        dependencies: Vec::new(),
        permission,
    }
}

fn js_scriptlet(name: &str, aliases: &[&str], source: &str) -> Resource {
    js_scriptlet_with_permission(name, aliases, source, PermissionMask::default())
}

fn js_trusted_scriptlet(name: &str, aliases: &[&str], source: &str) -> Resource {
    js_scriptlet_with_permission(name, aliases, source, TRUSTED_SCRIPTLET_PERMISSION)
}

static STANDARD_UBO_SCRIPTLETS: OnceLock<Vec<Resource>> = OnceLock::new();
static STANDARD_RESOURCE_STORAGE: OnceLock<Arc<InMemoryResourceStorage>> = OnceLock::new();

/// Shared `ResourceStorageBackend` backed by a single process-wide `Arc<InMemoryResourceStorage>`.
/// Allows multiple `adblock::Engine` instances (ad, tracker, annoyance) to share decoded
/// scriptlets and `$redirect` surrogates without duplicating allocations.
#[derive(Clone)]
pub struct SharedResourceStorage(Arc<InMemoryResourceStorage>);

impl SharedResourceStorage {
    /// Returns a lightweight `Arc`-cloned handle to the shared standard uBO/Brave resource store.
    pub fn standard() -> Self {
        let store = STANDARD_RESOURCE_STORAGE.get_or_init(|| {
            Arc::new(InMemoryResourceStorage::from_resources(
                standard_ubo_scriptlets_shared().iter().cloned(),
            ))
        });
        Self(Arc::clone(store))
    }
}

impl ResourceStorageBackend for SharedResourceStorage {
    fn get_resource(&self, resource_ident: &str) -> Option<ResourceImpl> {
        self.0.get_resource(resource_ident)
    }
}

/// Returns a static slice of 35+ standard uBlock Origin / Brave scriptlets AND `$redirect`
/// surrogate resources cached once per process.
pub fn standard_ubo_scriptlets_shared() -> &'static [Resource] {
    STANDARD_UBO_SCRIPTLETS
        .get_or_init(build_standard_ubo_scriptlets)
        .as_slice()
}

/// Returns 35+ standard uBlock Origin / Brave scriptlets AND `$redirect` surrogate resources
/// registered with `adblock::Engine::use_resources`.
pub fn standard_ubo_scriptlets() -> Vec<Resource> {
    standard_ubo_scriptlets_shared().to_vec()
}

fn build_standard_ubo_scriptlets() -> Vec<Resource> {
    let mut resources = vec![
        // --- 1..10: JSON & Fetch/XHR Response Pruning ---
        js_scriptlet(
            "json-prune.js",
            &["json-prune", "ubo-json-prune.js", "ubo-json-prune"],
            JSON_PRUNE_JS,
        ),
        js_scriptlet(
            "json-prune-fetch-response.js",
            &[
                "json-prune-fetch-response",
                "ubo-json-prune-fetch-response.js",
                "ubo-json-prune-fetch-response",
            ],
            JSON_PRUNE_FETCH_RESPONSE_JS,
        ),
        js_scriptlet(
            "json-prune-xhr-response.js",
            &[
                "json-prune-xhr-response",
                "ubo-json-prune-xhr-response.js",
                "ubo-json-prune-xhr-response",
            ],
            JSON_PRUNE_XHR_RESPONSE_JS,
        ),
        js_trusted_scriptlet(
            "trusted-replace-fetch-response.js",
            &[
                "trusted-replace-fetch-response",
                "replace-fetch-response.js",
                "replace-fetch-response",
                "ubo-trusted-replace-fetch-response.js",
            ],
            TRUSTED_REPLACE_FETCH_RESPONSE_JS,
        ),
        js_trusted_scriptlet(
            "trusted-replace-xhr-response.js",
            &[
                "trusted-replace-xhr-response",
                "replace-xhr-response.js",
                "replace-xhr-response",
            ],
            TRUSTED_REPLACE_XHR_RESPONSE_JS,
        ),
        // --- 6..12: Property Traps & Script Aborters ---
        js_scriptlet(
            "set-constant.js",
            &[
                "set-constant",
                "ubo-set-constant.js",
                "ubo-set-constant",
                "set.js",
                "set",
            ],
            SET_CONSTANT_JS,
        ),
        js_scriptlet(
            "abort-on-property-read.js",
            &[
                "abort-on-property-read",
                "aopr.js",
                "aopr",
                "ubo-abort-on-property-read.js",
            ],
            ABORT_ON_PROPERTY_READ_JS,
        ),
        js_scriptlet(
            "abort-on-property-write.js",
            &[
                "abort-on-property-write",
                "aopw.js",
                "aopw",
                "ubo-abort-on-property-write.js",
            ],
            ABORT_ON_PROPERTY_WRITE_JS,
        ),
        js_scriptlet(
            "abort-current-script.js",
            &[
                "abort-current-script",
                "acs.js",
                "acs",
                "ubo-abort-current-script.js",
                "abort-current-inline-script.js",
                "abort-current-inline-script",
                "acis.js",
                "acis",
            ],
            ABORT_CURRENT_SCRIPT_JS,
        ),
        js_scriptlet(
            "abort-on-stack-trace.js",
            &["abort-on-stack-trace", "aost.js", "aost"],
            ABORT_ON_STACK_TRACE_JS,
        ),
        js_scriptlet(
            "noeval-silent.js",
            &[
                "noeval-silent",
                "noeval.js",
                "noeval",
                "ubo-noeval-silent.js",
            ],
            NOEVAL_SILENT_JS,
        ),
        js_scriptlet(
            "noeval-if.js",
            &["noeval-if", "ubo-noeval-if.js", "ubo-noeval-if"],
            NOEVAL_IF_JS,
        ),
        // --- 13..20: Timer, Event & Anti-Adblock Defusers ---
        js_scriptlet(
            "nobab.js",
            &["nobab", "bab-defuser.js", "bab-defuser", "ubo-nobab.js"],
            NOBAB_JS,
        ),
        js_scriptlet(
            "prevent-setTimeout.js",
            &[
                "prevent-setTimeout",
                "no-setTimeout-if.js",
                "no-setTimeout-if",
                "nostif.js",
                "nostif",
                "setTimeout-defuser.js",
            ],
            PREVENT_SET_TIMEOUT_JS,
        ),
        js_scriptlet(
            "prevent-setInterval.js",
            &[
                "prevent-setInterval",
                "no-setInterval-if.js",
                "no-setInterval-if",
                "nosiif.js",
                "nosiif",
                "setInterval-defuser.js",
            ],
            PREVENT_SET_INTERVAL_JS,
        ),
        js_scriptlet(
            "nano-stb.js",
            &[
                "nano-stb",
                "nano-setTimeout-booster.js",
                "nano-setTimeout-booster",
                "adjust-setTimeout.js",
                "adjust-setTimeout",
            ],
            NANO_STB_JS,
        ),
        js_scriptlet(
            "nano-sib.js",
            &[
                "nano-sib",
                "nano-setInterval-booster.js",
                "nano-setInterval-booster",
                "adjust-setInterval.js",
                "adjust-setInterval",
            ],
            NANO_SIB_JS,
        ),
        js_scriptlet(
            "prevent-addEventListener.js",
            &[
                "prevent-addEventListener",
                "aeld.js",
                "aeld",
                "addEventListener-defuser.js",
                "addEventListener-defuser",
            ],
            PREVENT_ADD_EVENT_LISTENER_JS,
        ),
        js_scriptlet(
            "prevent-raf-if.js",
            &[
                "prevent-raf-if",
                "no-requestAnimationFrame-if.js",
                "norafif.js",
                "norafif",
            ],
            PREVENT_RAF_IF_JS,
        ),
        js_scriptlet(
            "window.open-defuser.js",
            &[
                "window.open-defuser",
                "nowoif.js",
                "nowoif",
                "no-window-open-if.js",
                "no-window-open-if",
                "prevent-window-open.js",
            ],
            WINDOW_OPEN_DEFUSER_JS,
        ),
        // --- 21..26: Network & WebRTC Interceptors ---
        js_scriptlet(
            "prevent-fetch.js",
            &[
                "prevent-fetch",
                "no-fetch-if.js",
                "no-fetch-if",
                "ubo-no-fetch-if.js",
            ],
            PREVENT_FETCH_JS,
        ),
        js_scriptlet(
            "prevent-xhr.js",
            &[
                "prevent-xhr",
                "no-xhr-if.js",
                "no-xhr-if",
                "ubo-no-xhr-if.js",
            ],
            PREVENT_XHR_JS,
        ),
        js_scriptlet(
            "nowebrtc.js",
            &["nowebrtc", "ubo-nowebrtc.js", "disable-webrtc.js"],
            NOWEBRTC_JS,
        ),
        js_scriptlet(
            "webrtc-if.js",
            &["webrtc-if", "no-webrtc-if.js"],
            WEBRTC_IF_JS,
        ),
        js_scriptlet(
            "disable-newtab-links.js",
            &["disable-newtab-links"],
            DISABLE_NEWTAB_LINKS_JS,
        ),
        js_scriptlet(
            "href-sanitizer.js",
            &["href-sanitizer", "ubo-href-sanitizer.js"],
            HREF_SANITIZER_JS,
        ),
        // --- 27..38: DOM, Cookie, Storage, Overlay & YouTube Cleaners ---
        js_trusted_scriptlet(
            "set-attr.js",
            &[
                "set-attr",
                "ubo-set-attr.js",
                "ubo-set-attr",
                "trusted-set-attr.js",
                "trusted-set-attr",
            ],
            SET_ATTR_JS,
        ),
        js_scriptlet(
            "remove-attr.js",
            &["remove-attr", "ra.js", "ra", "ubo-remove-attr.js"],
            REMOVE_ATTR_JS,
        ),
        js_scriptlet(
            "remove-class.js",
            &["remove-class", "rc.js", "rc", "ubo-remove-class.js"],
            REMOVE_CLASS_JS,
        ),
        js_scriptlet(
            "remove-node-text.js",
            &["remove-node-text", "rmnt.js", "rmnt"],
            REMOVE_NODE_TEXT_JS,
        ),
        js_scriptlet(
            "cookie-remover.js",
            &[
                "cookie-remover",
                "remove-cookie.js",
                "remove-cookie",
                "rcookie.js",
            ],
            COOKIE_REMOVER_JS,
        ),
        js_trusted_scriptlet(
            "set-cookie.js",
            &[
                "set-cookie",
                "ubo-set-cookie.js",
                "ubo-set-cookie",
                "trusted-set-cookie.js",
                "trusted-set-cookie",
            ],
            SET_COOKIE_JS,
        ),
        js_trusted_scriptlet(
            "set-local-storage-item.js",
            &[
                "set-local-storage-item",
                "ubo-set-local-storage-item.js",
                "ubo-set-local-storage-item",
                "trusted-set-local-storage-item.js",
            ],
            SET_LOCAL_STORAGE_ITEM_JS,
        ),
        js_trusted_scriptlet(
            "set-session-storage-item.js",
            &[
                "set-session-storage-item",
                "ubo-set-session-storage-item.js",
                "ubo-set-session-storage-item",
                "trusted-set-session-storage-item.js",
            ],
            SET_SESSION_STORAGE_ITEM_JS,
        ),
        js_scriptlet(
            "overlay-buster.js",
            &[
                "overlay-buster",
                "disable-scroll-lock.js",
                "unlock-scroll.js",
            ],
            OVERLAY_BUSTER_JS,
        ),
        js_scriptlet(
            "close-window.js",
            &["close-window", "window-close-if.js", "window-close-if"],
            CLOSE_WINDOW_JS,
        ),
        js_scriptlet(
            "spoof-css.js",
            &["spoof-css", "ubo-spoof-css.js"],
            SPOOF_CSS_JS,
        ),
        js_scriptlet(
            "yt-ad-cleaner.js",
            &[
                "yt-ad-cleaner",
                "youtube-ssap-cleaner.js",
                "youtube-ad-cleaner",
            ],
            YT_AD_CLEANER_JS,
        ),
        js_scriptlet(
            "no-floc.js",
            &["no-floc", "no-topics.js", "no-browsing-topics"],
            NO_TOPICS_JS,
        ),
    ];

    // --- `$redirect` / `$redirect-rule` Surrogate Resources (uBO / Brave SmartBlock) ---
    resources.extend(standard_redirect_surrogates());
    resources
}
