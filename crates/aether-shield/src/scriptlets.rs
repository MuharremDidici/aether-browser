//! Standard open-source uBlock Origin / Brave scriptlet library, `$redirect` surrogate
//! resources, and Next-Gen Deterministic Anti-Fingerprinting for Aether Shield.
//!
//! Covers 35+ uBO/Brave-compatible scriptlets + redirect surrogates registered into
//! `adblock::Engine::use_resources`, plus deterministic per-session + per-eTLD+1
//! anti-fingerprinting that protects BOTH top-level documents and all nested iframes.

use std::sync::{Arc, OnceLock};

use adblock::resources::{
    InMemoryResourceStorage, MimeType, PermissionMask, Resource, ResourceImpl,
    ResourceStorageBackend, ResourceType,
};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;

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

fn redirect_resource(name: &str, aliases: &[&str], mime: MimeType, bytes: &[u8]) -> Resource {
    Resource {
        name: name.to_string(),
        aliases: aliases.iter().map(|s| (*s).to_string()).collect(),
        kind: ResourceType::Mime(mime),
        content: B64.encode(bytes),
        dependencies: Vec::new(),
        permission: PermissionMask::default(),
    }
}

/// 1x1 transparent GIF (43 bytes).
const TRANSPARENT_1X1_GIF: &[u8] = &[
    0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01, 0x00, 0x01, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00,
    0xff, 0xff, 0xff, 0x21, 0xf9, 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x01, 0x00, 0x00, 0x02, 0x02, 0x44, 0x01, 0x00, 0x3b,
];

/// 1x1 transparent PNG (67 bytes).
const TRANSPARENT_1X1_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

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

/// Built-in `$redirect` surrogate payloads so blocked ad/tracker scripts don't break pages
/// or trigger anti-adblock detectors.
pub fn standard_redirect_surrogates() -> Vec<Resource> {
    vec![
        redirect_resource(
            "noopjs",
            &["noop.js", "empty", "blank-js"],
            MimeType::ApplicationJavascript,
            b"(function(){})();",
        ),
        redirect_resource(
            "noopcss",
            &["noop.css", "blank-css"],
            MimeType::TextCss,
            b"/* aether-noop */",
        ),
        redirect_resource(
            "nooptext",
            &["noop.txt", "blank-text"],
            MimeType::TextPlain,
            b"",
        ),
        redirect_resource(
            "noophtml",
            &["noop.html", "noopframe", "blank-html"],
            MimeType::TextHtml,
            b"<!DOCTYPE html><html><head></head><body></body></html>",
        ),
        redirect_resource("noopjson", &["noop.json"], MimeType::ApplicationJson, b"{}"),
        redirect_resource(
            "1x1.gif",
            &["1x1-transparent.gif", "noopgif", "2x2.png"],
            MimeType::ImageGif,
            TRANSPARENT_1X1_GIF,
        ),
        redirect_resource(
            "1x1.png",
            &["32x32.png", "nooppng"],
            MimeType::ImagePng,
            TRANSPARENT_1X1_PNG,
        ),
        redirect_resource(
            "googlesyndication_adsbygoogle.js",
            &[
                "googlesyndication.com/adsbygoogle.js",
                "adsbygoogle.js",
                "adsbygoogle",
            ],
            MimeType::ApplicationJavascript,
            SURROGATE_ADSBYGOOGLE_JS.as_bytes(),
        ),
        redirect_resource(
            "google-analytics_analytics.js",
            &[
                "google-analytics.com/analytics.js",
                "google-analytics_ga.js",
                "google-analytics",
                "googletagmanager_gtm.js",
            ],
            MimeType::ApplicationJavascript,
            SURROGATE_GOOGLE_ANALYTICS_JS.as_bytes(),
        ),
        redirect_resource(
            "google-ima.js",
            &["ima3.js", "google-ima3.js"],
            MimeType::ApplicationJavascript,
            SURROGATE_IMA3_JS.as_bytes(),
        ),
        redirect_resource(
            "googletagservices_gpt.js",
            &["gpt.js", "googletagservices.com/gpt.js"],
            MimeType::ApplicationJavascript,
            SURROGATE_GPT_JS.as_bytes(),
        ),
    ]
}

/// Resolves a built-in surrogate payload directly by resource type and URL when a blocked request
/// didn't specify an explicit `$redirect=` option, preventing anti-adblock detection & site breakage.
pub fn fallback_surrogate_for_request(url: &str, resource_type: &str) -> Option<(String, Vec<u8>)> {
    if resource_type == "script" {
        if crate::contains_ascii_ignore_case(url, "adsbygoogle") {
            return Some((
                "application/javascript; charset=utf-8".into(),
                SURROGATE_ADSBYGOOGLE_JS.as_bytes().to_vec(),
            ));
        }
        if crate::contains_ascii_ignore_case(url, "ima3.js") {
            return Some((
                "application/javascript; charset=utf-8".into(),
                SURROGATE_IMA3_JS.as_bytes().to_vec(),
            ));
        }
        if crate::contains_ascii_ignore_case(url, "google-analytics.com")
            || crate::contains_ascii_ignore_case(url, "googletagmanager.com")
        {
            return Some((
                "application/javascript; charset=utf-8".into(),
                SURROGATE_GOOGLE_ANALYTICS_JS.as_bytes().to_vec(),
            ));
        }
        if crate::contains_ascii_ignore_case(url, "gpt.js")
            || crate::contains_ascii_ignore_case(url, "googletagservices.com")
        {
            return Some((
                "application/javascript; charset=utf-8".into(),
                SURROGATE_GPT_JS.as_bytes().to_vec(),
            ));
        }
        return Some((
            "application/javascript; charset=utf-8".into(),
            b"(function(){})();".to_vec(),
        ));
    }
    if resource_type == "image" {
        return Some(("image/gif".into(), TRANSPARENT_1X1_GIF.to_vec()));
    }
    if resource_type == "stylesheet" {
        return Some(("text/css; charset=utf-8".into(), b"/* */".to_vec()));
    }
    if resource_type == "subdocument" {
        return Some((
            "text/html; charset=utf-8".into(),
            b"<!DOCTYPE html><html><body></body></html>".to_vec(),
        ));
    }
    None
}

/// Decodes an `adblock-rust` `data:<mime>;base64,<payload>` redirect string into `(mime, bytes)`.
pub fn decode_adblock_redirect_data_url(data_url: &str) -> Option<(String, Vec<u8>)> {
    let rest = data_url.strip_prefix("data:")?;
    let (meta, payload) = rest.split_once(',')?;
    if let Some(mime_raw) = meta.strip_suffix(";base64") {
        let bytes = B64.decode(payload.trim()).ok()?;
        let mime = if mime_raw.is_empty() {
            "application/octet-stream".to_string()
        } else {
            mime_raw.to_string()
        };
        Some((mime, bytes))
    } else {
        let mime = if meta.is_empty() {
            "text/plain; charset=utf-8".to_string()
        } else {
            meta.to_string()
        };
        Some((mime, payload.as_bytes().to_vec()))
    }
}

/// Next-Gen Deterministic Per-Session + Per-eTLD+1 Anti-Fingerprinting (Farbling) script.
///
/// Key security properties:
/// - **NO `if (window !== window.top) return;`** — protects BOTH top-level windows AND all iframes!
/// - Deterministic PRNG keyed by `(session_seed, eTLD+1)` so fingerprints stay consistent
///   within a site session (zero site breakage) while differing across sites and browser restarts.
/// - Protects Canvas 2D (`getImageData`, `toDataURL`, `toBlob`, `OffscreenCanvas.convertToBlob`,
///   `measureText`), WebGL 1/2 (`getParameter`, `readPixels`, `getSupportedExtensions`),
///   Audio (`getChannelData`, `copyFromChannel`, `AnalyserNode`), Client Hints / `userAgentData`,
///   `hardwareConcurrency`/`deviceMemory`, Battery, Gamepad, MediaDevices, SpeechSynthesis, and GPC.
pub fn build_anti_fingerprint_script(session_seed: u64) -> String {
    build_anti_fingerprint_script_with_exclusions(session_seed, &[])
}

pub fn build_anti_fingerprint_script_with_exclusions(
    session_seed: u64,
    excluded_hosts: &[String],
) -> String {
    let seed_lo = (session_seed & 0xffff_ffff) as u32;
    let seed_hi = ((session_seed >> 32) & 0xffff_ffff) as u32;
    let excluded_json = serde_json::to_string(excluded_hosts).unwrap_or_else(|_| "[]".to_string());
    format!(
        r#"(function(){{
  try {{
    if (document.contentType && !document.contentType.includes('html') && !document.contentType.includes('xml')) return;
    var fpGuardSym = typeof Symbol === 'function' ? Symbol() : null;
    if (fpGuardSym && window[fpGuardSym]) return;

    // Never tamper with prototypes on user-whitelisted sites, strict auth/SSO, or CAPTCHA challenge origins
    var excludedHosts = {excluded_json};
    var authChallengeHosts = [
      'arkoselabs.com', 'funcaptcha.com', 'challenges.cloudflare.com',
      'hcaptcha.com', 'recaptcha.net', 'accounts.google.com',
      'appleid.apple.com', 'login.microsoftonline.com', 'login.live.com',
      'x.com', 'twitter.com'
    ];
    var curHost = '';
    var topHost = '';
    try {{ curHost = ((location && location.hostname) || '').toLowerCase(); }} catch (_) {{}}
    try {{ topHost = ((window.top && window.top.location && window.top.location.hostname) || '').toLowerCase(); }} catch (_) {{}}
    if (!topHost) {{
      try {{
        if (location && location.ancestorOrigins && location.ancestorOrigins.length > 0) {{
          topHost = (new URL(location.ancestorOrigins[location.ancestorOrigins.length - 1]).hostname || '').toLowerCase();
        }}
      }} catch (_) {{}}
    }}
    if (!topHost) {{
      try {{
        if (document && document.referrer) {{
          topHost = (new URL(document.referrer).hostname || '').toLowerCase();
        }}
      }} catch (_) {{}}
    }}
    var hostMatches = function(h, d) {{
      if (!h || !d) return false;
      return h === d || (h.length > d.length && h.endsWith('.' + d));
    }};
    var isExcludedHost = function(list) {{
      for (var i = 0; i < list.length; i++) {{
        var d = String(list[i] || '').toLowerCase();
        if (hostMatches(curHost, d) || hostMatches(topHost, d)) return true;
      }}
      return false;
    }};
    if (isExcludedHost(excludedHosts) || isExcludedHost(authChallengeHosts)) return;

    if (fpGuardSym) {{
      try {{ Object.defineProperty(window, fpGuardSym, {{ value: true, enumerable: false, configurable: false }}); }} catch (_) {{}}
    }}

    // Preserve native [native code] signature on patched prototype methods
    var nativeNames = typeof WeakMap !== 'undefined' ? new WeakMap() : null;
    var maskedToStrings = typeof WeakSet !== 'undefined' ? new WeakSet() : null;
    var maskedToStringSym = typeof Symbol === 'function' ? Symbol() : null;
    try {{
      if (nativeNames
          && !(maskedToStrings && maskedToStrings.has(Function.prototype.toString))
          && !(maskedToStringSym && Function.prototype.toString[maskedToStringSym])) {{
        var origFnToString = Function.prototype.toString;
        var wrappedToString = function toString() {{
          var maskedName = nativeNames.get(this);
          if (typeof maskedName === 'string') {{
            return 'function ' + maskedName + '() {{ [native code] }}';
          }}
          return origFnToString.apply(this, arguments);
        }};
        nativeNames.set(wrappedToString, 'toString');
        if (maskedToStrings) maskedToStrings.add(wrappedToString);
        if (maskedToStringSym) {{
          try {{ Object.defineProperty(wrappedToString, maskedToStringSym, {{ value: true, enumerable: false }}); }} catch (_) {{}}
        }}
        Object.defineProperty(Function.prototype, 'toString', {{
          value: wrappedToString,
          writable: true,
          configurable: true
        }});
      }}
    }} catch (_) {{}}
    var maskNative = function(fn, name) {{
      try {{
        if (typeof fn === 'function') {{
          if (nativeNames) nativeNames.set(fn, name || fn.name || '');
          try {{ Object.defineProperty(fn, 'name', {{ value: name || '', configurable: true }}); }} catch (_) {{}}
        }}
      }} catch (_) {{}}
      return fn;
    }};

    // Derive deterministic per-session + per-eTLD+1 seed (works in top window AND iframes)
    var getSiteKey = function() {{
      try {{
        if (window !== window.top && !topHost) {{
          return 'opaque-' + Math.random().toString(36).slice(2) + '-' + Date.now().toString(36);
        }}
        var host = topHost || curHost || 'opaque';
        var parts = host.toLowerCase().split('.').filter(Boolean);
        if (parts.length <= 2) return host.toLowerCase();
        var sld = parts[parts.length - 2];
        var tld = parts[parts.length - 1];
        if (tld.length === 2 && (sld === 'co' || sld === 'com' || sld === 'org' || sld === 'net' || sld === 'gov' || sld === 'edu')) {{
          return parts.slice(-3).join('.');
        }}
        return parts.slice(-2).join('.');
      }} catch (_) {{ return 'opaque'; }}
    }};

    var fnv1a = function(str, initLo, initHi) {{
      var h = (0x811c9dc5 ^ initLo ^ initHi) >>> 0;
      for (var i = 0; i < str.length; i++) {{
        h ^= str.charCodeAt(i);
        h = Math.imul(h, 0x01000193) >>> 0;
      }}
      return h >>> 0;
    }};

    var siteSeed = fnv1a(getSiteKey(), {seed_lo} >>> 0, {seed_hi} >>> 0);
    var makePrng = function(salt) {{
      var s = (siteSeed ^ (salt >>> 0)) >>> 0;
      return function() {{
        s = (s + 0x6D2B79F5) >>> 0;
        var t = Math.imul(s ^ (s >>> 15), 1 | s);
        t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
      }};
    }};

    // 1. Global Privacy Control + DNT
    try {{
      Object.defineProperty(Navigator.prototype, 'globalPrivacyControl', {{
        get: maskNative(function() {{ return true; }}, 'get globalPrivacyControl'),
        configurable: true
      }});
    }} catch (_) {{}}

    // 2. Hardware Concurrency & Device Memory buckets (deterministic per site)
    try {{
      var hwBuckets = [2, 4, 8];
      var chosenCores = hwBuckets[siteSeed % hwBuckets.length];
      var realCores = navigator.hardwareConcurrency || 4;
      var exposedCores = Math.min(realCores, chosenCores);
      Object.defineProperty(Navigator.prototype, 'hardwareConcurrency', {{
        get: maskNative(function() {{ return exposedCores; }}, 'get hardwareConcurrency'),
        configurable: true
      }});
    }} catch (_) {{}}
    try {{
      var memBuckets = [4, 8];
      var chosenMem = memBuckets[(siteSeed >>> 3) % memBuckets.length];
      Object.defineProperty(Navigator.prototype, 'deviceMemory', {{
        get: maskNative(function() {{ return chosenMem; }}, 'get deviceMemory'),
        configurable: true
      }});
    }} catch (_) {{}}

    // 3. Client Hints / navigator.userAgentData hardening (strip high-entropy hardware/OS model)
    try {{
      if (navigator.userAgentData && typeof navigator.userAgentData.getHighEntropyValues === 'function') {{
        var uadProto = Object.getPrototypeOf(navigator.userAgentData);
        var origHigh = uadProto.getHighEntropyValues;
        uadProto.getHighEntropyValues = maskNative(function(hints) {{
          return origHigh.apply(this, arguments).then(function(res) {{
            try {{
              var out = Object.assign({{}}, res);
              if ('model' in out) out.model = '';
              if ('platformVersion' in out) out.platformVersion = '10.0.0';
              if ('architecture' in out) out.architecture = 'x86';
              if ('bitness' in out) out.bitness = '64';
              if ('fullVersionList' in out && Array.isArray(out.fullVersionList)) {{
                out.fullVersionList = out.fullVersionList.map(function(b) {{
                  return {{ brand: b.brand, version: String(b.version || '').split('.')[0] + '.0.0.0' }};
                }});
              }}
              return out;
            }} catch (_) {{ return res; }}
          }});
        }}, 'getHighEntropyValues');
      }}
    }} catch (_) {{}}

    // 4. Deterministic Canvas 2D Farbling (getImageData, toDataURL, toBlob, OffscreenCanvas, measureText)
    var farblePixels = function(data, width, height) {{
      if (!data || data.length < 4) return;
      var rng = makePrng(((width | 0) * 31 + (height | 0)) ^ 0x13579BDF);
      var stride = Math.max(4, (Math.floor(data.length / 64) & ~3));
      for (var i = 0; i < data.length; i += stride) {{
        var delta = rng() < 0.5 ? -1 : 1;
        var v = data[i];
        data[i] = v === 0 ? 1 : (v === 255 ? 254 : v + delta);
      }}
    }};

    var cloneFarbledCanvas = function(src) {{
      var c = document.createElement('canvas');
      c.width = src.width;
      c.height = src.height;
      var ctx = c.getContext('2d');
      if (!ctx) return src;
      ctx.drawImage(src, 0, 0);
      var img = origGetImageData.call(ctx, 0, 0, c.width, c.height);
      farblePixels(img.data, c.width, c.height);
      ctx.putImageData(img, 0, 0);
      return c;
    }};

    var origGetImageData = typeof CanvasRenderingContext2D !== 'undefined' && CanvasRenderingContext2D.prototype.getImageData;
    if (origGetImageData) {{
      CanvasRenderingContext2D.prototype.getImageData = maskNative(function() {{
        var img = origGetImageData.apply(this, arguments);
        try {{
          if (img && img.data) farblePixels(img.data, img.width, img.height);
        }} catch (_) {{}}
        return img;
      }}, 'getImageData');
    }}

    if (typeof HTMLCanvasElement !== 'undefined') {{
      var origToDataURL = HTMLCanvasElement.prototype.toDataURL;
      if (origToDataURL) {{
        HTMLCanvasElement.prototype.toDataURL = maskNative(function() {{
          try {{
            if (this.width > 0 && this.height > 0 && this.width * this.height <= 4194304) {{
              return origToDataURL.apply(cloneFarbledCanvas(this), arguments);
            }}
          }} catch (_) {{}}
          return origToDataURL.apply(this, arguments);
        }}, 'toDataURL');
      }}
      var origToBlob = HTMLCanvasElement.prototype.toBlob;
      if (origToBlob) {{
        HTMLCanvasElement.prototype.toBlob = maskNative(function() {{
          try {{
            if (this.width > 0 && this.height > 0 && this.width * this.height <= 4194304) {{
              return origToBlob.apply(cloneFarbledCanvas(this), arguments);
            }}
          }} catch (_) {{}}
          return origToBlob.apply(this, arguments);
        }}, 'toBlob');
      }}
    }}

    if (typeof OffscreenCanvas !== 'undefined' && OffscreenCanvas.prototype.convertToBlob) {{
      var origConvertToBlob = OffscreenCanvas.prototype.convertToBlob;
      OffscreenCanvas.prototype.convertToBlob = maskNative(function() {{
        try {{
          if (this.width > 0 && this.height > 0 && this.width * this.height <= 4194304) {{
            var clone = new OffscreenCanvas(this.width, this.height);
            var cctx = clone.getContext && clone.getContext('2d');
            if (cctx && cctx.drawImage && cctx.getImageData && cctx.putImageData) {{
              cctx.drawImage(this, 0, 0);
              var img = cctx.getImageData(0, 0, clone.width, clone.height);
              farblePixels(img.data, clone.width, clone.height);
              cctx.putImageData(img, 0, 0);
              return origConvertToBlob.apply(clone, arguments);
            }}
          }}
        }} catch (_) {{}}
        return origConvertToBlob.apply(this, arguments);
      }}, 'convertToBlob');
    }}

    var tmDesc = typeof TextMetrics !== 'undefined'
      && Object.getOwnPropertyDescriptor(TextMetrics.prototype, 'width');
    if (tmDesc && typeof tmDesc.get === 'function') {{
      var origTmWidth = tmDesc.get;
      var textJitter = (makePrng(0x7F4A7C15)() - 0.5) * 1e-4;
      Object.defineProperty(TextMetrics.prototype, 'width', {{
        get: maskNative(function() {{
          return origTmWidth.call(this) + textJitter;
        }}, 'get width'),
        configurable: true
      }});
    }}

    // 5. WebGL 1 & 2 Farbling (safe WEBGL_debug_renderer_info normalization + readPixels farbling + extension order shuffle)
    try {{
      var patchGL = function(proto) {{
        if (!proto) return;
        if (proto.getParameter) {{
          var origGetParam = proto.getParameter;
          proto.getParameter = maskNative(function(p) {{
            var res = origGetParam.apply(this, arguments);
            if ((p === 0x9245 || p === 0x9246) && typeof res === 'string' && res.length > 0) {{
              return p === 0x9245 ? 'Google Inc. (ANGLE)' : 'ANGLE (Generic GPU)';
            }}
            return res;
          }}, 'getParameter');
        }}
        if (proto.readPixels) {{
          var origReadPixels = proto.readPixels;
          proto.readPixels = maskNative(function(x, y, width, height, format, type, pixels) {{
            origReadPixels.apply(this, arguments);
            try {{
              if (pixels && pixels.length >= 4 && (pixels instanceof Uint8Array || pixels instanceof Uint8ClampedArray)) {{
                farblePixels(pixels, width, height);
              }}
            }} catch (_) {{}}
          }}, 'readPixels');
        }}
        if (proto.getSupportedExtensions) {{
          var origExts = proto.getSupportedExtensions;
          proto.getSupportedExtensions = maskNative(function() {{
            var exts = origExts.apply(this, arguments);
            if (!Array.isArray(exts)) return exts;
            var rng = makePrng(0x55AA33CC);
            var out = exts.slice();
            for (var i = out.length - 1; i > 0; i--) {{
              var j = Math.floor(rng() * (i + 1));
              var tmp = out[i]; out[i] = out[j]; out[j] = tmp;
            }}
            return out;
          }}, 'getSupportedExtensions');
        }}
      }};
      if (typeof WebGLRenderingContext !== 'undefined') patchGL(WebGLRenderingContext.prototype);
      if (typeof WebGL2RenderingContext !== 'undefined') patchGL(WebGL2RenderingContext.prototype);
    }} catch (_) {{}}

    // 6. Audio Fingerprint Farbling (getChannelData, copyFromChannel, AnalyserNode)
    try {{
      var audioDelta = (makePrng(0xA0D10F01)() - 0.5) * 1e-6;
      var farbledAudio = typeof WeakSet !== 'undefined' ? new WeakSet() : null;
      var farbledAudioSym = typeof Symbol === 'function' ? Symbol() : null;
      if (typeof AudioBuffer !== 'undefined') {{
        if (AudioBuffer.prototype.getChannelData) {{
          var origChannel = AudioBuffer.prototype.getChannelData;
          AudioBuffer.prototype.getChannelData = maskNative(function() {{
            var data = origChannel.apply(this, arguments);
            try {{
              var alreadyFarbled = farbledAudio
                ? farbledAudio.has(data)
                : (farbledAudioSym ? !!data[farbledAudioSym] : false);
              if (data && data.length > 0 && !alreadyFarbled) {{
                var step = Math.max(1, Math.floor(data.length / 32));
                for (var i = 0; i < data.length; i += step) {{
                  data[i] = data[i] + audioDelta;
                }}
                if (farbledAudio) {{
                  farbledAudio.add(data);
                }} else if (farbledAudioSym) {{
                  Object.defineProperty(data, farbledAudioSym, {{ value: true, enumerable: false }});
                }}
              }}
            }} catch (_) {{}}
            return data;
          }}, 'getChannelData');
        }}
        if (AudioBuffer.prototype.copyFromChannel) {{
          var origCopy = AudioBuffer.prototype.copyFromChannel;
          AudioBuffer.prototype.copyFromChannel = maskNative(function(dest) {{
            origCopy.apply(this, arguments);
            try {{
              if (dest && dest.length > 0) {{
                var step = Math.max(1, Math.floor(dest.length / 32));
                for (var i = 0; i < dest.length; i += step) {{
                  dest[i] = dest[i] + audioDelta;
                }}
              }}
            }} catch (_) {{}}
          }}, 'copyFromChannel');
        }}
      }}
      if (typeof AnalyserNode !== 'undefined') {{
        if (AnalyserNode.prototype.getFloatFrequencyData) {{
          var origFloatFreq = AnalyserNode.prototype.getFloatFrequencyData;
          AnalyserNode.prototype.getFloatFrequencyData = maskNative(function(arr) {{
            origFloatFreq.apply(this, arguments);
            try {{
              if (arr && arr.length > 0) {{
                var step = Math.max(1, Math.floor(arr.length / 16));
                for (var i = 0; i < arr.length; i += step) arr[i] = arr[i] + audioDelta * 10;
              }}
            }} catch (_) {{}}
          }}, 'getFloatFrequencyData');
        }}
        if (AnalyserNode.prototype.getByteFrequencyData) {{
          var origByteFreq = AnalyserNode.prototype.getByteFrequencyData;
          AnalyserNode.prototype.getByteFrequencyData = maskNative(function(arr) {{
            origByteFreq.apply(this, arguments);
            try {{
              if (arr && arr.length > 0 && arr[0] > 0 && arr[0] < 255) {{
                arr[0] = arr[0] + (siteSeed & 1 ? 1 : -1);
              }}
            }} catch (_) {{}}
          }}, 'getByteFrequencyData');
        }}
      }}
    }} catch (_) {{}}

    // 7. Battery API, Gamepad API, MediaDevices & SpeechSynthesis Hardening
    try {{
      if (Navigator.prototype.getBattery) {{
        Navigator.prototype.getBattery = maskNative(function() {{
          return Promise.resolve({{
            charging: true,
            chargingTime: 0,
            dischargingTime: Infinity,
            level: 1.0,
            addEventListener: function() {{}},
            removeEventListener: function() {{}}
          }});
        }}, 'getBattery');
      }}
    }} catch (_) {{}}

    try {{
      if (Navigator.prototype.getGamepads) {{
        Navigator.prototype.getGamepads = maskNative(function() {{ return [null, null, null, null]; }}, 'getGamepads');
      }}
    }} catch (_) {{}}

    try {{
      if (navigator.mediaDevices && navigator.mediaDevices.enumerateDevices) {{
        var mdProto = Object.getPrototypeOf(navigator.mediaDevices);
        var origEnum = mdProto.enumerateDevices;
        mdProto.enumerateDevices = maskNative(function() {{
          return origEnum.apply(this, arguments).then(function(list) {{
            if (!Array.isArray(list)) return list;
            return list.map(function(d) {{
              return {{
                deviceId: '',
                groupId: '',
                kind: d.kind,
                label: '',
                toJSON: function() {{ return {{ deviceId: '', groupId: '', kind: d.kind, label: '' }}; }}
              }};
            }});
          }});
        }}, 'enumerateDevices');
      }}
    }} catch (_) {{}}

    try {{
      if (typeof window.speechSynthesis !== 'undefined' && typeof window.speechSynthesis.getVoices === 'function') {{
        var origVoices = window.speechSynthesis.getVoices.bind(window.speechSynthesis);
        window.speechSynthesis.getVoices = maskNative(function() {{
          var voices = origVoices();
          return Array.isArray(voices) ? voices.slice(0, 2) : [];
        }}, 'getVoices');
      }}
    }} catch (_) {{}}
  }} catch (_) {{}}
}})();"#
    )
}

// ============================================================================
// Scriptlet Implementations (35+ uBO / Brave Compatible)
// ============================================================================

const JSON_PRUNE_JS: &str = r#"
function aetherJsonPrune(rawPrunePaths, rawNeedlePaths) {
  try {
    if (!rawPrunePaths) return;
    var prunePaths = String(rawPrunePaths).trim().split(/\s+/).filter(Boolean);
    var needlePaths = rawNeedlePaths ? String(rawNeedlePaths).trim().split(/\s+/).filter(Boolean) : [];
    if (prunePaths.length === 0) return;

    var hasPath = function(root, pathStr) {
      var parts = pathStr.split('.');
      var cur = root;
      for (var i = 0; i < parts.length; i++) {
        if (!cur || typeof cur !== 'object') return false;
        if (!(parts[i] in cur)) return false;
        cur = cur[parts[i]];
      }
      return true;
    };

    var deletePath = function(root, parts, idx) {
      if (!root || typeof root !== 'object') return;
      var key = parts[idx];
      if (idx === parts.length - 1) {
        if (key === '*' || key === '[]') {
          if (Array.isArray(root)) root.length = 0;
          else Object.keys(root).forEach(function(k) { delete root[k]; });
        } else if (key in root) {
          delete root[key];
        }
        return;
      }
      if (key === '*' || key === '[]') {
        var keys = Array.isArray(root) ? root.map(function(_, i) { return i; }) : Object.keys(root);
        for (var i = 0; i < keys.length; i++) {
          deletePath(root[keys[i]], parts, idx + 1);
        }
      } else if (key in root) {
        deletePath(root[key], parts, idx + 1);
      }
    };

    var applyRule = function(obj) {
      if (!obj || typeof obj !== 'object') return obj;
      for (var n = 0; n < needlePaths.length; n++) {
        if (!hasPath(obj, needlePaths[n])) return obj;
      }
      for (var p = 0; p < prunePaths.length; p++) {
        deletePath(obj, prunePaths[p].split('.'), 0);
      }
      return obj;
    };

    var origParse = JSON.parse;
    JSON.parse = function() {
      var res = origParse.apply(this, arguments);
      try { return applyRule(res); } catch (_) { return res; }
    };

    if (typeof Response !== 'undefined' && Response.prototype && Response.prototype.json) {
      var origJson = Response.prototype.json;
      Response.prototype.json = function() {
        return origJson.apply(this, arguments).then(function(res) {
          try { return applyRule(res); } catch (_) { return res; }
        });
      };
    }
  } catch (_) {}
}
"#;

const JSON_PRUNE_FETCH_RESPONSE_JS: &str = r#"
function aetherJsonPruneFetch(rawPrunePaths, rawNeedlePaths, urlNeedle) {
  try {
    if (!rawPrunePaths || typeof window.fetch !== 'function') return;
    var prunePaths = String(rawPrunePaths).trim().split(/\s+/).filter(Boolean);
    var needlePaths = rawNeedlePaths ? String(rawNeedlePaths).trim().split(/\s+/).filter(Boolean) : [];
    var urlPattern = urlNeedle ? String(urlNeedle) : '';
    var origFetch = window.fetch;

    var hasPath = function(root, p) {
      var parts = p.split('.');
      var cur = root;
      for (var i = 0; i < parts.length; i++) {
        if (!cur || typeof cur !== 'object' || !(parts[i] in cur)) return false;
        cur = cur[parts[i]];
      }
      return true;
    };
    var delPath = function(root, parts, idx) {
      if (!root || typeof root !== 'object') return;
      var k = parts[idx];
      if (idx === parts.length - 1) { delete root[k]; return; }
      if (k in root) delPath(root[k], parts, idx + 1);
    };

    window.fetch = function(input) {
      var url = typeof input === 'string' ? input : (input && input.url) || '';
      var promise = origFetch.apply(this, arguments);
      if (urlPattern && url.indexOf(urlPattern) === -1) return promise;
      return promise.then(function(resp) {
        try {
          if (!resp || resp.type === 'opaque') return resp;
          var ct = (resp.headers && resp.headers.get && resp.headers.get('content-type')) || '';
          if (ct && !/\bjson\b|\btext\/plain\b/i.test(ct)) return resp;
          var clone = resp.clone();
          return clone.text().then(function(txt) {
            try {
              var obj = JSON.parse(txt);
              for (var n = 0; n < needlePaths.length; n++) {
                if (!hasPath(obj, needlePaths[n])) return resp;
              }
              for (var p = 0; p < prunePaths.length; p++) {
                delPath(obj, prunePaths[p].split('.'), 0);
              }
              return new Response(JSON.stringify(obj), {
                status: resp.status,
                statusText: resp.statusText,
                headers: resp.headers
              });
            } catch (_) { return resp; }
          });
        } catch (_) { return resp; }
      });
    };
  } catch (_) {}
}
"#;

const JSON_PRUNE_XHR_RESPONSE_JS: &str = r#"
function aetherJsonPruneXhr(rawPrunePaths, rawNeedlePaths, urlNeedle) {
  try {
    if (!rawPrunePaths || typeof XMLHttpRequest === 'undefined') return;
    var prunePaths = String(rawPrunePaths).trim().split(/\s+/).filter(Boolean);
    var needlePaths = rawNeedlePaths ? String(rawNeedlePaths).trim().split(/\s+/).filter(Boolean) : [];
    var urlPattern = urlNeedle ? String(urlNeedle) : '';
    var origOpen = XMLHttpRequest.prototype.open;
    var origRespDesc = Object.getOwnPropertyDescriptor(XMLHttpRequest.prototype, 'responseText');
    if (!origRespDesc || !origRespDesc.get) return;

    XMLHttpRequest.prototype.open = function(method, url) {
      this.__aetherXhrUrl = String(url || '');
      return origOpen.apply(this, arguments);
    };

    var hasPath = function(root, p) {
      var parts = p.split('.');
      var cur = root;
      for (var i = 0; i < parts.length; i++) {
        if (!cur || typeof cur !== 'object' || !(parts[i] in cur)) return false;
        cur = cur[parts[i]];
      }
      return true;
    };
    var delPath = function(root, parts, idx) {
      if (!root || typeof root !== 'object') return;
      if (idx === parts.length - 1) { delete root[parts[idx]]; return; }
      if (parts[idx] in root) delPath(root[parts[idx]], parts, idx + 1);
    };

    Object.defineProperty(XMLHttpRequest.prototype, 'responseText', {
      get: function() {
        var raw = origRespDesc.get.call(this);
        if (urlPattern && (!this.__aetherXhrUrl || this.__aetherXhrUrl.indexOf(urlPattern) === -1)) return raw;
        try {
          var obj = JSON.parse(raw);
          for (var n = 0; n < needlePaths.length; n++) {
            if (!hasPath(obj, needlePaths[n])) return raw;
          }
          for (var p = 0; p < prunePaths.length; p++) delPath(obj, prunePaths[p].split('.'), 0);
          return JSON.stringify(obj);
        } catch (_) { return raw; }
      },
      configurable: true
    });
  } catch (_) {}
}
"#;

const TRUSTED_REPLACE_FETCH_RESPONSE_JS: &str = r#"
function aetherReplaceFetchResponse(pattern, replacement, urlNeedle) {
  try {
    if (!pattern || typeof window.fetch !== 'function') return;
    var origFetch = window.fetch;
    var needle = String(pattern);
    var repl = String(replacement || '');
    var urlFilter = urlNeedle ? String(urlNeedle) : '';
    window.fetch = function(input) {
      var url = typeof input === 'string' ? input : (input && input.url) || '';
      var p = origFetch.apply(this, arguments);
      if (urlFilter && url.indexOf(urlFilter) === -1) return p;
      return p.then(function(resp) {
        try {
          if (!resp || resp.type === 'opaque') return resp;
          var ct = (resp.headers && resp.headers.get && resp.headers.get('content-type')) || '';
          if (ct && (/\bevent-stream\b/i.test(ct) || !/\btext\/|\bjson\b|\bjavascript\b|\bxml\b/i.test(ct))) {
            return resp;
          }
          return resp.clone().text().then(function(txt) {
            if (txt.indexOf(needle) === -1) return resp;
            var patched = txt.split(needle).join(repl);
            return new Response(patched, {
              status: resp.status,
              statusText: resp.statusText,
              headers: resp.headers
            });
          });
        } catch (_) { return resp; }
      });
    };
  } catch (_) {}
}
"#;

const TRUSTED_REPLACE_XHR_RESPONSE_JS: &str = r#"
function aetherReplaceXhrResponse(pattern, replacement, urlNeedle) {
  try {
    if (!pattern || typeof XMLHttpRequest === 'undefined') return;
    var needle = String(pattern);
    var repl = String(replacement || '');
    var urlFilter = urlNeedle ? String(urlNeedle) : '';
    var origOpen = XMLHttpRequest.prototype.open;
    var desc = Object.getOwnPropertyDescriptor(XMLHttpRequest.prototype, 'responseText');
    if (!desc || !desc.get) return;
    XMLHttpRequest.prototype.open = function(m, url) {
      this.__aetherXhrUrl = String(url || '');
      return origOpen.apply(this, arguments);
    };
    Object.defineProperty(XMLHttpRequest.prototype, 'responseText', {
      get: function() {
        var raw = desc.get.call(this);
        if (urlFilter && (!this.__aetherXhrUrl || this.__aetherXhrUrl.indexOf(urlFilter) === -1)) return raw;
        return typeof raw === 'string' ? raw.split(needle).join(repl) : raw;
      },
      configurable: true
    });
  } catch (_) {}
}
"#;

const SET_CONSTANT_JS: &str = r#"
function aetherSetConstant(propPath, rawValue) {
  try {
    if (!propPath) return;
    var rawStr = String(rawValue === undefined ? '' : rawValue).trim();
    var val;
    switch (rawStr) {
      case 'undefined': val = undefined; break;
      case 'true': val = true; break;
      case 'false': val = false; break;
      case 'null': val = null; break;
      case 'noopFunc': val = function() {}; break;
      case 'trueFunc': val = function() { return true; }; break;
      case 'falseFunc': val = function() { return false; }; break;
      case 'emptyObj': val = {}; break;
      case 'emptyArr': val = []; break;
      case 'emptyStr': case '': val = ''; break;
      default:
        if (/^-?\d+(?:\.\d+)?$/.test(rawStr)) {
          var num = Number(rawStr);
          if (!isFinite(num)) return;
          val = num;
        } else {
          return;
        }
    }
    var parts = String(propPath).split('.');
    for (var p = 0; p < parts.length; p++) {
      var seg = parts[p];
      if (!seg || seg === '__proto__' || seg === 'constructor' || seg === 'prototype') return;
    }
    var owner = window;
    for (var i = 0; i < parts.length - 1; i++) {
      var k = parts[i];
      if (!Object.prototype.hasOwnProperty.call(owner, k) || !owner[k] || typeof owner[k] !== 'object') {
        owner[k] = {};
      }
      owner = owner[k];
      if (!owner || owner === Object.prototype || owner === Function.prototype || owner === Array.prototype) return;
    }
    var leaf = parts[parts.length - 1];
    Object.defineProperty(owner, leaf, {
      get: function() { return val; },
      set: function() {},
      configurable: true
    });
  } catch (_) {}
}
"#;

const ABORT_ON_PROPERTY_READ_JS: &str = r#"
function aetherAbortOnPropRead(propPath) {
  try {
    if (!propPath) return;
    var parts = String(propPath).split('.');
    for (var p = 0; p < parts.length; p++) {
      var seg = parts[p];
      if (!seg || seg === '__proto__' || seg === 'constructor' || seg === 'prototype') return;
    }
    var owner = window;
    for (var i = 0; i < parts.length - 1; i++) {
      var k = parts[i];
      if (!Object.prototype.hasOwnProperty.call(owner, k) || !owner[k] || typeof owner[k] !== 'object') return;
      owner = owner[k];
      if (!owner || owner === Object.prototype || owner === Function.prototype || owner === Array.prototype) return;
    }
    var leaf = parts[parts.length - 1];
    Object.defineProperty(owner, leaf, {
      get: function() { throw new ReferenceError('Aether Shield aborted property read'); },
      set: function() {},
      configurable: true
    });
  } catch (_) {}
}
"#;

const ABORT_ON_PROPERTY_WRITE_JS: &str = r#"
function aetherAbortOnPropWrite(propPath) {
  try {
    if (!propPath) return;
    var parts = String(propPath).split('.');
    for (var p = 0; p < parts.length; p++) {
      var seg = parts[p];
      if (!seg || seg === '__proto__' || seg === 'constructor' || seg === 'prototype') return;
    }
    var owner = window;
    for (var i = 0; i < parts.length - 1; i++) {
      var k = parts[i];
      if (!Object.prototype.hasOwnProperty.call(owner, k) || !owner[k] || typeof owner[k] !== 'object') return;
      owner = owner[k];
      if (!owner || owner === Object.prototype || owner === Function.prototype || owner === Array.prototype) return;
    }
    var leaf = parts[parts.length - 1];
    var cur = owner[leaf];
    Object.defineProperty(owner, leaf, {
      get: function() { return cur; },
      set: function() { throw new ReferenceError('Aether Shield aborted property write'); },
      configurable: true
    });
  } catch (_) {}
}
"#;

const ABORT_CURRENT_SCRIPT_JS: &str = r#"
function aetherAbortCurrentScript(propPath, needle) {
  try {
    if (!propPath) return;
    var parts = String(propPath).split('.');
    for (var p = 0; p < parts.length; p++) {
      var seg = parts[p];
      if (!seg || seg === '__proto__' || seg === 'constructor' || seg === 'prototype') return;
    }
    var owner = window;
    for (var i = 0; i < parts.length - 1; i++) {
      var k = parts[i];
      if (!Object.prototype.hasOwnProperty.call(owner, k) || !owner[k] || typeof owner[k] !== 'object') return;
      owner = owner[k];
      if (!owner || owner === Object.prototype || owner === Function.prototype || owner === Array.prototype) return;
    }
    var leaf = parts[parts.length - 1];
    var orig = owner[leaf];
    Object.defineProperty(owner, leaf, {
      get: function() {
        var cs = document.currentScript;
        if (cs && (!needle || (cs.textContent && cs.textContent.indexOf(needle) !== -1))) {
          throw new ReferenceError('Aether Shield aborted script');
        }
        return orig;
      },
      set: function(v) { orig = v; },
      configurable: true
    });
  } catch (_) {}
}
"#;

const ABORT_ON_STACK_TRACE_JS: &str = r#"
function aetherAbortOnStackTrace(propPath, needle) {
  try {
    if (!propPath || !needle) return;
    var parts = String(propPath).split('.');
    for (var p = 0; p < parts.length; p++) {
      var seg = parts[p];
      if (!seg || seg === '__proto__' || seg === 'constructor' || seg === 'prototype') return;
    }
    var owner = window;
    for (var i = 0; i < parts.length - 1; i++) {
      var k = parts[i];
      if (!Object.prototype.hasOwnProperty.call(owner, k) || !owner[k] || typeof owner[k] !== 'object') return;
      owner = owner[k];
      if (!owner || owner === Object.prototype || owner === Function.prototype || owner === Array.prototype) return;
    }
    var leaf = parts[parts.length - 1];
    var orig = owner[leaf];
    Object.defineProperty(owner, leaf, {
      get: function() {
        var stack = (new Error()).stack || '';
        if (stack.indexOf(needle) !== -1) throw new ReferenceError('Aether Shield aborted stack');
        return orig;
      },
      set: function(v) { orig = v; },
      configurable: true
    });
  } catch (_) {}
}
"#;

const NOEVAL_SILENT_JS: &str = r#"
function aetherNoevalSilent() {
  try {
    window.eval = function() {};
  } catch (_) {}
}
"#;

const NOEVAL_IF_JS: &str = r#"
function aetherNoevalIf(needle) {
  try {
    var origEval = window.eval;
    window.eval = function(code) {
      if (!needle || String(code || '').indexOf(String(needle)) !== -1) return undefined;
      return origEval.apply(this, arguments);
    };
  } catch (_) {}
}
"#;

const NOBAB_JS: &str = r#"
function aetherNobab() {
  try {
    var origSetTimeout = window.setTimeout;
    window.setTimeout = function(fn, delay) {
      var s = typeof fn === 'function' ? fn.toString() : String(fn || '');
      if (s.indexOf('babasbm') !== -1 || s.indexOf('BlockAdBlock') !== -1 || s.indexOf('fuckAdBlock') !== -1) {
        return 0;
      }
      return origSetTimeout.apply(this, arguments);
    };
    Object.defineProperty(window, 'BlockAdBlock', { get: function() { return undefined; }, set: function() {}, configurable: true });
    Object.defineProperty(window, 'blockAdBlock', { get: function() { return undefined; }, set: function() {}, configurable: true });
    Object.defineProperty(window, 'fuckAdBlock', { get: function() { return undefined; }, set: function() {}, configurable: true });
  } catch (_) {}
}
"#;

const PREVENT_SET_TIMEOUT_JS: &str = r#"
function aetherPreventSetTimeout(needle, delayMatch) {
  try {
    var orig = window.setTimeout;
    var n = needle ? String(needle) : '';
    var d = delayMatch !== undefined && delayMatch !== '' ? Number(delayMatch) : NaN;
    window.setTimeout = function(fn, delay) {
      var s = typeof fn === 'function' ? fn.toString() : String(fn || '');
      var matchText = !n || s.indexOf(n) !== -1;
      var matchDelay = isNaN(d) || Number(delay) === d;
      if (matchText && matchDelay) return 0;
      return orig.apply(this, arguments);
    };
  } catch (_) {}
}
"#;

const PREVENT_SET_INTERVAL_JS: &str = r#"
function aetherPreventSetInterval(needle, delayMatch) {
  try {
    var orig = window.setInterval;
    var n = needle ? String(needle) : '';
    var d = delayMatch !== undefined && delayMatch !== '' ? Number(delayMatch) : NaN;
    window.setInterval = function(fn, delay) {
      var s = typeof fn === 'function' ? fn.toString() : String(fn || '');
      var matchText = !n || s.indexOf(n) !== -1;
      var matchDelay = isNaN(d) || Number(delay) === d;
      if (matchText && matchDelay) return 0;
      return orig.apply(this, arguments);
    };
  } catch (_) {}
}
"#;

const NANO_STB_JS: &str = r#"
function aetherNanoStb(needle, delayMatch, boost) {
  try {
    var orig = window.setTimeout;
    var n = needle ? String(needle) : '';
    var d = delayMatch ? Number(delayMatch) : NaN;
    var factor = boost ? Number(boost) : 0.05;
    if (isNaN(factor) || factor <= 0) factor = 0.05;
    window.setTimeout = function(fn, delay) {
      var s = typeof fn === 'function' ? fn.toString() : String(fn || '');
      if ((!n || s.indexOf(n) !== -1) && (isNaN(d) || Number(delay) === d)) {
        var args = Array.prototype.slice.call(arguments);
        args[1] = Math.max(1, Math.floor((Number(delay) || 0) * factor));
        return orig.apply(this, args);
      }
      return orig.apply(this, arguments);
    };
  } catch (_) {}
}
"#;

const NANO_SIB_JS: &str = r#"
function aetherNanoSib(needle, delayMatch, boost) {
  try {
    var orig = window.setInterval;
    var n = needle ? String(needle) : '';
    var d = delayMatch ? Number(delayMatch) : NaN;
    var factor = boost ? Number(boost) : 0.05;
    if (isNaN(factor) || factor <= 0) factor = 0.05;
    window.setInterval = function(fn, delay) {
      var s = typeof fn === 'function' ? fn.toString() : String(fn || '');
      if ((!n || s.indexOf(n) !== -1) && (isNaN(d) || Number(delay) === d)) {
        var args = Array.prototype.slice.call(arguments);
        args[1] = Math.max(1, Math.floor((Number(delay) || 0) * factor));
        return orig.apply(this, args);
      }
      return orig.apply(this, arguments);
    };
  } catch (_) {}
}
"#;

const PREVENT_ADD_EVENT_LISTENER_JS: &str = r#"
function aetherPreventAddEventListener(eventType, fnNeedle) {
  try {
    var orig = EventTarget.prototype.addEventListener;
    var t = eventType ? String(eventType) : '';
    var n = fnNeedle ? String(fnNeedle) : '';
    EventTarget.prototype.addEventListener = function(type, listener) {
      var matchType = !t || String(type) === t;
      var fnStr = typeof listener === 'function' ? listener.toString() : String(listener || '');
      var matchFn = !n || fnStr.indexOf(n) !== -1;
      if (matchType && matchFn) return;
      return orig.apply(this, arguments);
    };
  } catch (_) {}
}
"#;

const PREVENT_RAF_IF_JS: &str = r#"
function aetherPreventRafIf(needle) {
  try {
    var orig = window.requestAnimationFrame;
    if (!orig) return;
    var n = needle ? String(needle) : '';
    window.requestAnimationFrame = function(cb) {
      var s = typeof cb === 'function' ? cb.toString() : '';
      if (!n || s.indexOf(n) !== -1) return 0;
      return orig.apply(this, arguments);
    };
  } catch (_) {}
}
"#;

const WINDOW_OPEN_DEFUSER_JS: &str = r#"
function aetherWindowOpenDefuser(needle) {
  try {
    var orig = window.open;
    var n = needle ? String(needle) : '';
    window.open = function(url) {
      var u = String(url || '');
      if (!n || u.indexOf(n) !== -1) return null;
      return orig.apply(this, arguments);
    };
  } catch (_) {}
}
"#;

const PREVENT_FETCH_JS: &str = r#"
function aetherPreventFetch(needle) {
  try {
    if (typeof window.fetch !== 'function') return;
    var orig = window.fetch;
    var n = needle ? String(needle) : '';
    window.fetch = function(input) {
      var u = typeof input === 'string' ? input : (input && input.url) || '';
      if (!n || u.indexOf(n) !== -1) {
        return Promise.resolve(new Response('', { status: 200, statusText: 'OK' }));
      }
      return orig.apply(this, arguments);
    };
  } catch (_) {}
}
"#;

const PREVENT_XHR_JS: &str = r#"
function aetherPreventXhr(needle) {
  try {
    if (typeof XMLHttpRequest === 'undefined') return;
    var n = needle ? String(needle) : '';
    var origOpen = XMLHttpRequest.prototype.open;
    var origSend = XMLHttpRequest.prototype.send;
    XMLHttpRequest.prototype.open = function(m, url) {
      var u = String(url || '');
      this.__aetherBlockXhr = !n || u.indexOf(n) !== -1;
      return origOpen.apply(this, arguments);
    };
    XMLHttpRequest.prototype.send = function() {
      if (this.__aetherBlockXhr) return;
      return origSend.apply(this, arguments);
    };
  } catch (_) {}
}
"#;

const NOWEBRTC_JS: &str = r#"
function aetherNoWebRtc() {
  try {
    var noop = function() { throw new Error('WebRTC disabled by Aether Shield'); };
    window.RTCPeerConnection = noop;
    window.webkitRTCPeerConnection = noop;
    window.mozRTCPeerConnection = noop;
  } catch (_) {}
}
"#;

const WEBRTC_IF_JS: &str = r#"
function aetherWebRtcIf(needle) {
  try {
    var n = needle ? String(needle) : '';
    var re = null;
    if (n.length >= 2 && n.charAt(0) === '/' && n.lastIndexOf('/') > 0) {
      var last = n.lastIndexOf('/');
      try { re = new RegExp(n.slice(1, last), n.slice(last + 1)); } catch (_) {}
    }
    var wrap = function(Orig) {
      if (typeof Orig !== 'function') return Orig;
      var Wrapped = function(config, constraints) {
        if (!n) {
          throw new Error('WebRTC disabled by Aether Shield');
        }
        var serialized = '';
        try { serialized = JSON.stringify(config || {}); } catch (_) { serialized = String(config || ''); }
        if (re ? re.test(serialized) : serialized.indexOf(n) !== -1) {
          throw new Error('WebRTC disabled by Aether Shield');
        }
        return new Orig(config, constraints);
      };
      Wrapped.prototype = Orig.prototype;
      return Wrapped;
    };
    window.RTCPeerConnection = wrap(window.RTCPeerConnection);
    window.webkitRTCPeerConnection = wrap(window.webkitRTCPeerConnection);
    window.mozRTCPeerConnection = wrap(window.mozRTCPeerConnection);
  } catch (_) {}
}
"#;

const DISABLE_NEWTAB_LINKS_JS: &str = r#"
function aetherDisableNewtabLinks() {
  try {
    document.addEventListener('click', function(e) {
      var a = e.target && e.target.closest ? e.target.closest('a[target="_blank"]') : null;
      if (a) a.removeAttribute('target');
    }, true);
  } catch (_) {}
}
"#;

const HREF_SANITIZER_JS: &str = r#"
function aetherHrefSanitizer(selector, attr) {
  try {
    if (!selector) return;
    var clean = function() {
      try {
        var nodes = document.querySelectorAll(selector);
        for (var i = 0; i < nodes.length; i++) {
          var el = nodes[i];
          var val = attr ? el.getAttribute(attr) : el.textContent;
          if (val && /^https?:\/\//i.test(val.trim())) {
            el.setAttribute('href', val.trim());
          }
        }
      } catch (_) {}
    };
    clean();
    if (document.documentElement) {
      var timer = 0;
      var schedule = function() {
        if (timer) return;
        timer = setTimeout(function() { timer = 0; clean(); }, 50);
      };
      new MutationObserver(schedule).observe(document.documentElement, { childList: true, subtree: true });
    }
  } catch (_) {}
}
"#;

const SET_ATTR_JS: &str = r#"
function aetherSetAttr(selector, attr, value) {
  try {
    if (!selector || !attr) return;
    var attrName = String(attr).trim();
    var attrLc = attrName.toLowerCase();
    if (!attrName || /^on/.test(attrLc) || attrLc === 'src' || attrLc === 'srcdoc' || attrLc === 'href' || attrLc === 'xlink:href' || attrLc === 'action' || attrLc === 'formaction' || attrLc === 'style' || attrLc === 'data') {
      return;
    }
    var val = value === undefined ? '' : String(value);
    var apply = function() {
      try {
        var nodes = document.querySelectorAll(selector);
        for (var i = 0; i < nodes.length; i++) nodes[i].setAttribute(attrName, val);
      } catch (_) {}
    };
    apply();
    if (document.documentElement) {
      var timer = 0;
      var schedule = function() {
        if (timer) return;
        timer = setTimeout(function() { timer = 0; apply(); }, 50);
      };
      new MutationObserver(schedule).observe(document.documentElement, { childList: true, subtree: true });
    }
  } catch (_) {}
}
"#;

const REMOVE_ATTR_JS: &str = r#"
function aetherRemoveAttr(rawAttrs, selector) {
  try {
    if (!rawAttrs) return;
    var attrs = String(rawAttrs).split('|').map(function(a) { return a.trim(); }).filter(Boolean);
    if (!attrs.length) return;
    var esc = function(s) {
      return (typeof CSS !== 'undefined' && typeof CSS.escape === 'function')
        ? CSS.escape(s)
        : s.replace(/([^\w-])/g, '\\$1');
    };
    var rawSel = selector ? String(selector).trim() : '';
    var sel = (!rawSel || rawSel === '*')
      ? attrs.map(function(a) { return '[' + esc(a) + ']'; }).join(',')
      : rawSel;
    if (!sel) return;
    var stripEl = function(el) {
      if (!el || typeof el.removeAttribute !== 'function') return;
      for (var a = 0; a < attrs.length; a++) {
        if (typeof el.hasAttribute !== 'function' || el.hasAttribute(attrs[a])) {
          el.removeAttribute(attrs[a]);
        }
      }
    };
    var observer = null;
    var applying = false;
    var cleanRoot = function(root) {
      if (!root) return;
      applying = true;
      try {
        if (root.nodeType === 1 && typeof root.matches === 'function') {
          try { if (root.matches(sel)) stripEl(root); } catch (_) {}
        }
        if (typeof root.querySelectorAll === 'function') {
          var nodes = root.querySelectorAll(sel);
          for (var i = 0; i < nodes.length; i++) stripEl(nodes[i]);
        }
      } catch (_) {}
      finally {
        if (observer && typeof observer.takeRecords === 'function') observer.takeRecords();
        applying = false;
      }
    };
    cleanRoot(document);
    if (document.documentElement && typeof MutationObserver === 'function') {
      var timer = 0;
      var pending = new Set();
      var enqueue = function(node) {
        if (!node || node.nodeType !== 1) return;
        if (pending.size > 256) {
          pending.clear();
          if (document.documentElement) pending.add(document.documentElement);
          return;
        }
        pending.add(node);
      };
      var flush = function() {
        timer = 0;
        var batch = pending;
        pending = new Set();
        applying = true;
        try {
          batch.forEach(function(el) {
            if (el.isConnected === false) return;
            try {
              if (typeof el.matches === 'function' && el.matches(sel)) stripEl(el);
              if (typeof el.querySelectorAll === 'function') {
                var sub = el.querySelectorAll(sel);
                for (var j = 0; j < sub.length; j++) stripEl(sub[j]);
              }
            } catch (_) {}
          });
        } finally {
          if (observer && typeof observer.takeRecords === 'function') observer.takeRecords();
          applying = false;
        }
      };
      observer = new MutationObserver(function(mutations) {
        if (applying) return;
        for (var m = 0; m < mutations.length; m++) {
          var rec = mutations[m];
          if (rec.type === 'attributes') {
            enqueue(rec.target);
          } else if (rec.addedNodes) {
            for (var n = 0; n < rec.addedNodes.length; n++) enqueue(rec.addedNodes[n]);
          }
        }
        if (pending.size && !timer) {
          timer = setTimeout(flush, 50);
        }
      });
      observer.observe(document.documentElement, {
        childList: true,
        subtree: true,
        attributes: true,
        attributeFilter: attrs
      });
    }
  } catch (_) {}
}
"#;

const REMOVE_CLASS_JS: &str = r#"
function aetherRemoveClass(rawClasses, selector) {
  try {
    if (!rawClasses) return;
    var classes = String(rawClasses).split('|').map(function(c) { return c.trim(); }).filter(Boolean);
    if (!classes.length) return;
    var esc = function(s) {
      return (typeof CSS !== 'undefined' && typeof CSS.escape === 'function')
        ? CSS.escape(s)
        : s.replace(/([^\w-])/g, '\\$1');
    };
    var rawSel = selector ? String(selector).trim() : '';
    var sel = (!rawSel || rawSel === '*')
      ? classes.map(function(c) { return '.' + esc(c); }).join(',')
      : rawSel;
    if (!sel) return;
    var stripEl = function(el) {
      if (!el || !el.classList || typeof el.classList.remove !== 'function') return;
      for (var c = 0; c < classes.length; c++) {
        if (typeof el.classList.contains !== 'function' || el.classList.contains(classes[c])) {
          el.classList.remove(classes[c]);
        }
      }
    };
    var observer = null;
    var applying = false;
    var cleanRoot = function(root) {
      if (!root) return;
      applying = true;
      try {
        if (root.nodeType === 1 && typeof root.matches === 'function') {
          try { if (root.matches(sel)) stripEl(root); } catch (_) {}
        }
        if (typeof root.querySelectorAll === 'function') {
          var nodes = root.querySelectorAll(sel);
          for (var i = 0; i < nodes.length; i++) stripEl(nodes[i]);
        }
      } catch (_) {}
      finally {
        if (observer && typeof observer.takeRecords === 'function') observer.takeRecords();
        applying = false;
      }
    };
    cleanRoot(document);
    if (document.documentElement && typeof MutationObserver === 'function') {
      var timer = 0;
      var pending = new Set();
      var enqueue = function(node) {
        if (!node || node.nodeType !== 1) return;
        if (pending.size > 256) {
          pending.clear();
          if (document.documentElement) pending.add(document.documentElement);
          return;
        }
        pending.add(node);
      };
      var flush = function() {
        timer = 0;
        var batch = pending;
        pending = new Set();
        applying = true;
        try {
          batch.forEach(function(el) {
            if (el.isConnected === false) return;
            try {
              if (typeof el.matches === 'function' && el.matches(sel)) stripEl(el);
              if (typeof el.querySelectorAll === 'function') {
                var sub = el.querySelectorAll(sel);
                for (var j = 0; j < sub.length; j++) stripEl(sub[j]);
              }
            } catch (_) {}
          });
        } finally {
          if (observer && typeof observer.takeRecords === 'function') observer.takeRecords();
          applying = false;
        }
      };
      observer = new MutationObserver(function(mutations) {
        if (applying) return;
        for (var m = 0; m < mutations.length; m++) {
          var rec = mutations[m];
          if (rec.type === 'attributes') {
            enqueue(rec.target);
          } else if (rec.addedNodes) {
            for (var n = 0; n < rec.addedNodes.length; n++) enqueue(rec.addedNodes[n]);
          }
        }
        if (pending.size && !timer) {
          timer = setTimeout(flush, 50);
        }
      });
      observer.observe(document.documentElement, {
        childList: true,
        subtree: true,
        attributes: true,
        attributeFilter: ['class']
      });
    }
  } catch (_) {}
}
"#;

const REMOVE_NODE_TEXT_JS: &str = r#"
function aetherRemoveNodeText(nodeName, needle) {
  try {
    if (!nodeName || !needle) return;
    var tag = String(nodeName).toUpperCase();
    var n = String(needle);
    var sweep = function() {
      try {
        var els = document.getElementsByTagName(tag);
        for (var i = els.length - 1; i >= 0; i--) {
          if (els[i].textContent && els[i].textContent.indexOf(n) !== -1) {
            els[i].remove();
          }
        }
      } catch (_) {}
    };
    sweep();
    if (document.documentElement) {
      var timer = 0;
      var schedule = function() {
        if (timer) return;
        timer = setTimeout(function() { timer = 0; sweep(); }, 50);
      };
      new MutationObserver(schedule).observe(document.documentElement, { childList: true, subtree: true });
    }
  } catch (_) {}
}
"#;

const COOKIE_REMOVER_JS: &str = r#"
function aetherCookieRemover(nameNeedle) {
  try {
    if (!nameNeedle) return;
    var n = String(nameNeedle);
    var parts = document.cookie.split(';');
    for (var i = 0; i < parts.length; i++) {
      var eq = parts[i].indexOf('=');
      var k = (eq > -1 ? parts[i].slice(0, eq) : parts[i]).trim();
      if (k && k.indexOf(n) !== -1) {
        document.cookie = k + '=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=/';
      }
    }
  } catch (_) {}
}
"#;

const SET_COOKIE_JS: &str = r#"
function aetherSetCookie(name, value, path) {
  try {
    if (!name || value === undefined) return;
    var n = String(name).trim();
    if (!n || /[;=]/.test(n) || /[\x00-\x1f\x7f\s]/.test(n)) return;
    var rawVal = String(value);
    if (rawVal === '$now$' || rawVal === '$currentDate$') {
      rawVal = new Date().toISOString();
    }
    if (/[\x00-\x1f\x7f;]/.test(rawVal)) return;
    var safeConsent = /^(?:true|false|yes|no|ok|accept|accepted|reject|rejected|deny|denied|dismiss|dismissed|all|none|essential|necessary|on|off|[A-Za-z0-9_.,:-]{0,128})$/i;
    if (!safeConsent.test(rawVal)) return;
    var cookiePath = '/';
    if (path !== undefined && path !== '') {
      var p = String(path).trim();
      if (/^\/[^\x00-\x1f\x7f;]*$/.test(p)) cookiePath = p;
    }
    document.cookie = n + '=' + rawVal + '; path=' + cookiePath + '; SameSite=Lax';
  } catch (_) {}
}
"#;

const SET_LOCAL_STORAGE_ITEM_JS: &str = r#"
function aetherSetLocalStorageItem(key, val) {
  try {
    if (!key) return;
    var k = String(key);
    if (/[\x00-\x1f\x7f]/.test(k)) return;
    if (val === '$remove$') window.localStorage.removeItem(k);
    else window.localStorage.setItem(k, String(val === undefined ? '' : val));
  } catch (_) {}
}
"#;

const SET_SESSION_STORAGE_ITEM_JS: &str = r#"
function aetherSetSessionStorageItem(key, val) {
  try {
    if (!key) return;
    var k = String(key);
    if (/[\x00-\x1f\x7f]/.test(k)) return;
    if (val === '$remove$') window.sessionStorage.removeItem(k);
    else window.sessionStorage.setItem(k, String(val === undefined ? '' : val));
  } catch (_) {}
}
"#;

const OVERLAY_BUSTER_JS: &str = r#"
function aetherOverlayBuster() {
  try {
    var observer = null;
    var unlocking = false;
    var ensureProp = function(el, prop, val) {
      if (!el || !el.style) return;
      var curVal = typeof el.style.getPropertyValue === 'function' ? el.style.getPropertyValue(prop) : el.style[prop];
      var curPrio = typeof el.style.getPropertyPriority === 'function' ? el.style.getPropertyPriority(prop) : '';
      if (curVal !== val || curPrio !== 'important') {
        el.style.setProperty(prop, val, 'important');
      }
    };
    var unlock = function() {
      if (unlocking) return;
      unlocking = true;
      try {
        ensureProp(document.documentElement, 'overflow', 'auto');
        ensureProp(document.body, 'overflow', 'auto');
        ensureProp(document.body, 'position', 'static');
      } finally {
        if (observer && typeof observer.takeRecords === 'function') {
          observer.takeRecords();
        }
        unlocking = false;
      }
    };
    unlock();
    if (document.documentElement && typeof MutationObserver === 'function') {
      observer = new MutationObserver(unlock);
      observer.observe(document.documentElement, { attributes: true, attributeFilter: ['style', 'class'] });
      if (document.body) {
        observer.observe(document.body, { attributes: true, attributeFilter: ['style', 'class'] });
      }
    }
  } catch (_) {}
}
"#;

const CLOSE_WINDOW_JS: &str = r#"
function aetherCloseWindow(needle) {
  try {
    if (!needle || location.href.indexOf(String(needle)) !== -1) {
      window.close();
    }
  } catch (_) {}
}
"#;

const SPOOF_CSS_JS: &str = r#"
function aetherSpoofCss(selector, prop, val) {
  try {
    if (!selector || !prop) return;
    var orig = window.getComputedStyle;
    window.getComputedStyle = function(el) {
      var style = orig.apply(this, arguments);
      try {
        if (el && el.matches && el.matches(selector)) {
          return new Proxy(style, {
            get: function(target, k) {
              if (k === prop) return String(val || '');
              var v = target[k];
              return typeof v === 'function' ? v.bind(target) : v;
            }
          });
        }
      } catch (_) {}
      return style;
    };
  } catch (_) {}
}
"#;

const YT_AD_CLEANER_JS: &str = r#"
function aetherYtAdCleaner() {
  try {
    var cleanObj = function(o) {
      if (!o || typeof o !== 'object') return o;
      delete o.adPlacements;
      delete o.playerAds;
      delete o.adSlots;
      if (o.playerResponse && typeof o.playerResponse === 'object') {
        delete o.playerResponse.adPlacements;
        delete o.playerResponse.playerAds;
        delete o.playerResponse.adSlots;
      }
      return o;
    };
    var stored = window.ytInitialPlayerResponse;
    if (stored) cleanObj(stored);
    Object.defineProperty(window, 'ytInitialPlayerResponse', {
      get: function() { return stored; },
      set: function(v) { stored = cleanObj(v); },
      configurable: true
    });
  } catch (_) {}
}
"#;

const NO_TOPICS_JS: &str = r#"
function aetherNoTopics() {
  try {
    if (Document.prototype.browsingTopics) {
      Document.prototype.browsingTopics = function() { return Promise.resolve([]); };
    }
    if (Document.prototype.interestCohort) {
      Document.prototype.interestCohort = function() { return Promise.resolve({ id: '', version: '' }); };
    }
  } catch (_) {}
}
"#;

// ============================================================================
// `$redirect` Surrogate Payloads
// ============================================================================

const SURROGATE_ADSBYGOOGLE_JS: &str = r#"(function(){
  var q = window.adsbygoogle || [];
  var stub = { loaded: true, push: function() { return 0; } };
  if (Array.isArray(q)) { q.loaded = true; q.push = function() { return 0; }; }
  else { window.adsbygoogle = stub; }
})();"#;

const SURROGATE_GOOGLE_ANALYTICS_JS: &str = r#"(function(){
  var noop = function() {};
  var ga = function() {
    var args = arguments;
    for (var i = 0; i < args.length; i++) {
      if (args[i] && typeof args[i].hitCallback === 'function') {
        try { setTimeout(args[i].hitCallback, 1); } catch (_) {}
      }
    }
  };
  ga.q = []; ga.l = Date.now(); ga.create = noop; ga.getByName = function() { return { get: noop, set: noop, send: noop }; };
  ga.getAll = function() { return []; }; ga.remove = noop; ga.loaded = true;
  window.ga = window.ga || ga;
  window.dataLayer = window.dataLayer || [];
  if (!window.gtag) window.gtag = function() { window.dataLayer.push(arguments); };
})();"#;

const SURROGATE_IMA3_JS: &str = r#"(function(){
  var noop = function() {};
  var Evt = { Type: { LOADED: 'loaded', ALL_ADS_COMPLETED: 'allAdsCompleted', CONTENT_RESUME_REQUESTED: 'contentResumeRequested', AD_ERROR: 'adError' } };
  function AdsManager() {}
  AdsManager.prototype = { addEventListener: noop, init: noop, start: noop, destroy: noop, getCuePoints: function() { return []; }, resize: noop, setVolume: noop };
  function AdsLoader() { this._l = {}; }
  AdsLoader.prototype = {
    addEventListener: function(t, cb) { (this._l[t] = this._l[t] || []).push(cb); },
    requestAds: function() {
      var list = this._l['adError'] || [];
      list.forEach(function(cb) { try { cb({ getError: function() { return new Error('Ad blocked'); } }); } catch (_) {} });
    },
    contentComplete: noop,
    getSettings: function() { return { setVpaidMode: noop, setLocale: noop, setDisableCustomPlaybackForIOS10Plus: noop }; }
  };
  window.google = window.google || {};
  window.google.ima = window.google.ima || {
    AdDisplayContainer: function() { this.initialize = noop; },
    AdsLoader: AdsLoader,
    AdsRequest: function() {},
    AdsRenderingSettings: function() {},
    AdEvent: Evt,
    AdErrorEvent: { Type: { AD_ERROR: 'adError' } },
    AdsManagerLoadedEvent: { Type: { ADS_MANAGER_LOADED: 'adsManagerLoaded' } },
    ImaSdkSettings: { VpaidMode: { ENABLED: 1, INSECURE: 2, DISABLED: 0 } },
    settings: { setLocale: noop, setVpaidMode: noop, setPlayerType: noop, setPlayerVersion: noop }
  };
})();"#;

const SURROGATE_GPT_JS: &str = r#"(function(){
  var noop = function() { return this; };
  var slot = { addService: noop, setTargeting: noop, setCollapseEmptyDiv: noop, defineSizeMapping: noop, clearTargeting: noop };
  var ps = { addEventListener: noop, enableSingleRequest: noop, collapseEmptyDivs: noop, setTargeting: noop, refresh: noop, disableInitialLoad: noop };
  var gt = window.googletag || {};
  gt.apiReady = true;
  gt.cmd = gt.cmd || [];
  gt.cmd.push = function(fn) { if (typeof fn === 'function') { try { fn(); } catch (_) {} } return 0; };
  gt.pubads = function() { return ps; };
  gt.defineSlot = function() { return slot; };
  gt.defineOutOfPageSlot = function() { return slot; };
  gt.enableServices = noop;
  gt.display = noop;
  gt.destroySlots = function() { return true; };
  window.googletag = gt;
})();"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trusted_scriptlets_require_trusted_permission_mask() {
        let resources = standard_ubo_scriptlets();
        for trusted_name in [
            "trusted-replace-fetch-response.js",
            "trusted-replace-xhr-response.js",
            "set-attr.js",
            "set-cookie.js",
            "set-local-storage-item.js",
            "set-session-storage-item.js",
        ] {
            let res = resources
                .iter()
                .find(|r| r.name == trusted_name)
                .expect("trusted scriptlet resource should exist");
            assert_eq!(
                res.permission.to_bits(),
                TRUSTED_SCRIPTLET_PERMISSION.to_bits(),
                "{trusted_name} must require TRUSTED_SCRIPTLET_PERMISSION"
            );
            assert!(!res.permission.is_injectable_by(PermissionMask::default()));
            assert!(res
                .permission
                .is_injectable_by(TRUSTED_SCRIPTLET_PERMISSION));
        }

        for untrusted_name in ["set-constant.js", "cookie-remover.js"] {
            let benign = resources.iter().find(|r| r.name == untrusted_name).unwrap();
            assert_eq!(
                benign.permission.to_bits(),
                PermissionMask::default().to_bits()
            );
        }
    }

    #[test]
    fn untrusted_lists_cannot_inject_privileged_scriptlets_and_session_storage_is_split() {
        use adblock::lists::{FilterSet, ParseOptions};
        use adblock::Engine;

        let resources = standard_ubo_scriptlets();
        let mut untrusted_set = FilterSet::new(true);
        untrusted_set.add_filter_list(
            [
                "example.com##+js(set-attr, img, onload, alert(1))",
                "example.com##+js(set-cookie, session, evil)",
                "example.com##+js(set-local-storage-item, token, evil)",
                "example.com##+js(set-session-storage-item, token, evil)",
            ]
            .join("\n"),
            ParseOptions::default(),
        );
        let mut untrusted_engine = Engine::new_with_filter_set(untrusted_set);
        untrusted_engine.use_resources(resources.clone());
        let untrusted_res = untrusted_engine.url_cosmetic_resources("https://example.com/");
        assert!(!untrusted_res.injected_script.contains("aetherSetAttr"));
        assert!(!untrusted_res.injected_script.contains("aetherSetCookie"));
        assert!(!untrusted_res
            .injected_script
            .contains("aetherSetLocalStorageItem"));
        assert!(!untrusted_res
            .injected_script
            .contains("aetherSetSessionStorageItem"));

        // Cookie remover stays available to untrusted lists and has NO cookie-setting path
        let mut remover_set = FilterSet::new(true);
        remover_set.add_filter_list(
            "example.com##+js(cookie-remover, _ga, injected)".to_string(),
            ParseOptions::default(),
        );
        let mut remover_engine = Engine::new_with_filter_set(remover_set);
        remover_engine.use_resources(resources.clone());
        let remover_res = remover_engine.url_cosmetic_resources("https://example.com/");
        assert!(remover_res.injected_script.contains("aetherCookieRemover"));
        assert!(!COOKIE_REMOVER_JS.contains("SameSite"));
        assert!(!COOKIE_REMOVER_JS.contains("String(nameNeedle) + '=' + String(value)"));

        // Trusted lists CAN inject set-session-storage-item (using window.sessionStorage, not localStorage)
        let mut trusted_set = FilterSet::new(true);
        trusted_set.add_filter_list(
            "example.com##+js(set-session-storage-item, consent, true)".to_string(),
            ParseOptions {
                permissions: TRUSTED_SCRIPTLET_PERMISSION,
                ..ParseOptions::default()
            },
        );
        let mut trusted_engine = Engine::new_with_filter_set(trusted_set);
        trusted_engine.use_resources(resources);
        let trusted_res = trusted_engine.url_cosmetic_resources("https://example.com/");
        assert!(trusted_res
            .injected_script
            .contains("aetherSetSessionStorageItem"));
        assert!(trusted_res
            .injected_script
            .contains("window.sessionStorage"));
        assert!(!trusted_res.injected_script.contains("window.localStorage"));
    }

    #[test]
    fn hardened_scriptlet_js_blocks_proto_pollution_dangerous_attrs_and_cookie_injection() {
        // Static checks on hardened JS payloads
        assert!(SET_CONSTANT_JS.contains("__proto__"));
        assert!(SET_CONSTANT_JS.contains("constructor"));
        assert!(SET_CONSTANT_JS.contains("prototype"));
        assert!(SET_ATTR_JS.contains("srcdoc"));
        assert!(SET_ATTR_JS.contains("xlink:href"));
        assert!(SET_ATTR_JS.contains("formaction"));

        // Optional behavioral & syntax verification with Node.js if installed
        let Ok(check) = std::process::Command::new("node").arg("--version").output() else {
            return;
        };
        if !check.status.success() {
            return;
        }

        let probe_script = format!(
            r#"
const assert = require('assert');
const window = {{
  localStorage: {{ store: {{}}, setItem(k,v){{ this.store[k]=v; }}, removeItem(k){{ delete this.store[k]; }} }},
  sessionStorage: {{ store: {{}}, setItem(k,v){{ this.store[k]=v; }}, removeItem(k){{ delete this.store[k]; }} }}
}};
const document = {{
  cookie: '',
  documentElement: null,
  querySelectorAll: () => [{{ attrs: {{}}, setAttribute(k, v) {{ this.attrs[k] = v; }} }}]
}};
const elCapture = [];
document.querySelectorAll = () => [{{ setAttribute(k, v) {{ elCapture.push([k, v]); }} }}];

{SET_CONSTANT_JS}
{ABORT_ON_PROPERTY_READ_JS}
{ABORT_ON_PROPERTY_WRITE_JS}
{ABORT_CURRENT_SCRIPT_JS}
{ABORT_ON_STACK_TRACE_JS}
{SET_ATTR_JS}
{SET_COOKIE_JS}
{COOKIE_REMOVER_JS}
{SET_LOCAL_STORAGE_ITEM_JS}
{SET_SESSION_STORAGE_ITEM_JS}

// 1. set-constant and all 4 abort-* scriptlets block __proto__/constructor/prototype pollution
aetherSetConstant('__proto__.polluted', 'true');
aetherSetConstant('foo.constructor.prototype.polluted', 'true');
aetherSetConstant('safe.arbitraryStr', 'alert(1)');
aetherAbortOnPropRead('__proto__.pollutedRead');
aetherAbortOnPropRead('Object.prototype.toString');
aetherAbortOnPropRead('foo.constructor.prototype.readTrap');
aetherAbortOnPropWrite('__proto__.pollutedWrite');
aetherAbortOnPropWrite('Function.prototype.call');
aetherAbortCurrentScript('__proto__.pollutedAcs', 'evil');
aetherAbortCurrentScript('Array.prototype.push', 'evil');
aetherAbortOnStackTrace('__proto__.pollutedAost', 'evil');
aetherAbortOnStackTrace('foo.constructor.prototype.aost', 'evil');
assert.strictEqual(({{}}).polluted, undefined);
assert.strictEqual(({{}}).pollutedRead, undefined);
assert.strictEqual(({{}}).pollutedWrite, undefined);
assert.strictEqual(({{}}).pollutedAcs, undefined);
assert.strictEqual(({{}}).pollutedAost, undefined);
assert.strictEqual(window.safe, undefined);
aetherSetConstant('safe.flag', 'true');
aetherSetConstant('safe.count', '42');
assert.strictEqual(window.safe.flag, true);
assert.strictEqual(window.safe.count, 42);

// 2. set-attr blocks on*, src, srcdoc, href, xlink:href, action, formaction, style, data
for (const badAttr of ['onload', 'ONCLICK', 'src', 'srcdoc', 'href', 'xlink:href', 'action', 'formaction', 'style', 'data']) {{
  aetherSetAttr('div', badAttr, 'x');
}}
assert.strictEqual(elCapture.length, 0);
aetherSetAttr('div', 'aria-hidden', 'true');
assert.deepStrictEqual(elCapture, [['aria-hidden', 'true']]);

// 3. set-cookie rejects semicolons, control chars, '=' in name, and unsafe payloads
aetherSetCookie('evil;Path=/', '1');
aetherSetCookie('ok', '1; Secure');
aetherSetCookie('ok', 'val\r\nSet-Cookie: x=1');
aetherSetCookie('ok', '<script>alert(1)</script>');
assert.strictEqual(document.cookie, '');
aetherSetCookie('consent', 'accepted');
assert.ok(document.cookie.startsWith('consent=accepted;'));

// 4. localStorage & sessionStorage operate on their own distinct stores
aetherSetLocalStorageItem('k1', 'v1');
aetherSetSessionStorageItem('k2', 'v2');
assert.strictEqual(window.localStorage.store.k1, 'v1');
assert.strictEqual(window.localStorage.store.k2, undefined);
assert.strictEqual(window.sessionStorage.store.k2, 'v2');
assert.strictEqual(window.sessionStorage.store.k1, undefined);
"#
        );

        let output = std::process::Command::new("node")
            .arg("-e")
            .arg(&probe_script)
            .output()
            .expect("node execution");
        assert!(
            output.status.success(),
            "Node.js scriptlet verification failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn anti_fingerprint_script_resolves_cross_origin_iframe_ancestors_and_opaque_fallback() {
        let js = build_anti_fingerprint_script_with_exclusions(0xdeadbeef_cafebabe, &[]);
        assert!(js.contains("location.ancestorOrigins"));
        assert!(js.contains("ancestorOrigins[location.ancestorOrigins.length - 1]"));
        assert!(js.contains("document.referrer"));
        assert!(js.contains("window !== window.top && !topHost"));
        assert!(js.contains(
            "'opaque-' + Math.random().toString(36).slice(2) + '-' + Date.now().toString(36)"
        ));
        assert!(!js.contains("__aether"));
        assert!(!js.contains("Symbol.for("));
        assert!(js.contains("new WeakSet()"));
        assert!(js.contains("new WeakMap()"));
        assert!(js.contains("0x9245"));
        assert!(js.contains("0x9246"));
        assert!(js.contains("Google Inc. (ANGLE)"));
        assert!(js.contains("ANGLE (Generic GPU)"));
        assert!(js.contains("TextMetrics.prototype, 'width'"));
        assert!(JSON_PRUNE_FETCH_RESPONSE_JS.contains("content-type"));
        assert!(TRUSTED_REPLACE_FETCH_RESPONSE_JS.contains("event-stream"));
    }

    #[test]
    fn anti_fingerprint_script_leaves_zero_aether_keys_and_normalizes_webgl() {
        let js = build_anti_fingerprint_script_with_exclusions(0x1234_5678_9abc_def0, &[]);
        assert!(!js.contains("__aether"));

        let Ok(check) = std::process::Command::new("node").arg("--version").output() else {
            return;
        };
        if !check.status.success() {
            return;
        }

        let probe = format!(
            r#"
const assert = require('assert');
const window = {{ top: null, location: {{ hostname: 'example.com' }} }};
window.top = window;
window.window = window;
const location = window.location;
const document = {{ contentType: 'text/html', referrer: '' }};
function Navigator() {{}}
const navigator = new Navigator();
Object.defineProperty(navigator, 'hardwareConcurrency', {{ value: 16, configurable: true }});
function TextMetrics() {{}}
Object.defineProperty(TextMetrics.prototype, 'width', {{ get() {{ return 10; }}, configurable: true }});
function WebGLRenderingContext() {{}}
WebGLRenderingContext.prototype.getParameter = function(p) {{
  if (p === 0x9245) return 'NVIDIA Corporation';
  if (p === 0x9246) return 'ANGLE (NVIDIA GeForce RTX 4090)';
  if (p === 0x1F00) return 'WebKit';
  return null;
}};
WebGLRenderingContext.prototype.getSupportedExtensions = function() {{
  return ['OES_texture_float', 'WEBGL_debug_renderer_info'];
}};
const rawAudioBuf = new Float32Array(64);
function AudioBuffer() {{}}
AudioBuffer.prototype.getChannelData = function() {{ return rawAudioBuf; }};

{js}

assert.strictEqual(
  Object.getOwnPropertyNames(window).some((k) => k.includes('__aether')),
  false
);
assert.strictEqual(
  Object.getOwnPropertyNames(Function.prototype.toString).some((k) => k.includes('__aether')),
  false
);
assert.strictEqual(Symbol.keyFor(Object.getOwnPropertySymbols(window)[0]), undefined);

const gl = new WebGLRenderingContext();
assert.strictEqual(gl.getParameter(0x9245), 'Google Inc. (ANGLE)');
assert.strictEqual(gl.getParameter(0x9246), 'ANGLE (Generic GPU)');
assert.strictEqual(gl.getParameter(0x1F00), 'WebKit');
assert.strictEqual(gl.getParameter(0xDEAD), null);
assert.ok(gl.getSupportedExtensions().includes('WEBGL_debug_renderer_info'));
assert.ok(gl.getParameter.toString().includes('[native code]'));

const ab = new AudioBuffer();
const d1 = ab.getChannelData(0);
const valAfterFirst = d1[0];
assert.notStrictEqual(valAfterFirst, 0);
const d2 = ab.getChannelData(0);
assert.strictEqual(d2[0], valAfterFirst);
assert.strictEqual(Object.getOwnPropertyNames(d1).some((k) => k.includes('__aether')), false);
assert.strictEqual(Object.getOwnPropertySymbols(d1).length, 0);
"#
        );

        let output = std::process::Command::new("node")
            .arg("-e")
            .arg(&probe)
            .output()
            .expect("node execution");
        assert!(
            output.status.success(),
            "Node.js anti-FP probe failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn standard_scriptlets_and_storage_are_deduplicated_via_oncelock() {
        let a = standard_ubo_scriptlets_shared();
        let b = standard_ubo_scriptlets_shared();
        assert_eq!(a.as_ptr(), b.as_ptr());
        assert_eq!(a.len(), b.len());
        assert!(a.len() >= 35);
        assert_eq!(standard_ubo_scriptlets().len(), a.len());

        let s1 = SharedResourceStorage::standard();
        let s2 = SharedResourceStorage::standard();
        assert!(Arc::ptr_eq(&s1.0, &s2.0));
        assert!(s1.get_resource("noopjs").is_some());
        assert!(s1.get_resource("json-prune.js").is_some());
        assert!(s1.get_resource("set-constant.js").is_some());
    }

    #[test]
    fn remove_attr_class_and_overlay_buster_avoid_wildcard_scans_and_observer_loops() {
        // Static checks: no default wildcard querySelectorAll('*') and overlay buster guards mutations
        assert!(!REMOVE_ATTR_JS.contains("selector || '*'"));
        assert!(!REMOVE_CLASS_JS.contains("selector || '*'"));
        assert!(OVERLAY_BUSTER_JS.contains("getPropertyValue"));
        assert!(OVERLAY_BUSTER_JS.contains("takeRecords"));

        let Ok(check) = std::process::Command::new("node").arg("--version").output() else {
            return;
        };
        if !check.status.success() {
            return;
        }

        let probe = format!(
            r#"
const assert = require('assert');
{REMOVE_ATTR_JS}
{REMOVE_CLASS_JS}
{OVERLAY_BUSTER_JS}

const docQueries = [];
const observers = [];
global.MutationObserver = class MockMutationObserver {{
  constructor(cb) {{
    this.cb = cb;
    this.records = [];
    this.targets = [];
    observers.push(this);
  }}
  observe(target, opts) {{
    this.targets.push({{ target, opts }});
  }}
  takeRecords() {{
    const out = this.records.slice();
    this.records.length = 0;
    return out;
  }}
  trigger(records) {{
    this.cb(records);
  }}
}};

function makeStyle(onMutate) {{
  const map = new Map();
  return {{
    setProperty(k, v, p) {{
      map.set(k, [v, p || '']);
      if (onMutate) onMutate(k, v, p || '');
    }},
    getPropertyValue(k) {{ return map.has(k) ? map.get(k)[0] : ''; }},
    getPropertyPriority(k) {{ return map.has(k) ? map.get(k)[1] : ''; }}
  }};
}}

let overlayWriteCount = 0;
let overlayObserver = null;
const docEl = {{
  nodeType: 1,
  isConnected: true,
  style: makeStyle(() => {{
    overlayWriteCount++;
    if (overlayObserver) {{
      // Simulate browser queueing an attribute mutation when style changes
      overlayObserver.records.push({{ type: 'attributes', target: docEl }});
    }}
  }})
}};
const bodyEl = {{
  nodeType: 1,
  isConnected: true,
  style: makeStyle(() => {{}})
}};
global.document = {{
  documentElement: docEl,
  body: bodyEl,
  querySelectorAll(sel) {{
    docQueries.push(sel);
    return [];
  }}
}};

// 1. aetherRemoveAttr without selector uses targeted [attr] selector, never '*'
aetherRemoveAttr('disabled|onclick');
assert.strictEqual(docQueries[0], '[disabled],[onclick]');
assert.ok(!docQueries.includes('*'));

// Mutated node is cleaned scoped to the added node (not global document.querySelectorAll)
const removedAttrs = [];
const childNode = {{
  nodeType: 1,
  isConnected: true,
  matches(s) {{ return s === '[disabled],[onclick]'; }},
  hasAttribute(a) {{ return a === 'disabled'; }},
  removeAttribute(a) {{ removedAttrs.push(a); }},
  querySelectorAll() {{ return []; }}
}};
const attrObs = observers[observers.length - 1];
const beforeDocQueries = docQueries.length;
attrObs.trigger([{{ type: 'childList', addedNodes: [childNode] }}]);

// 2. aetherRemoveClass without selector uses targeted .cls selector, never '*'
aetherRemoveClass('modal-open|scroll-lock');
assert.strictEqual(docQueries[docQueries.length - 1], '.modal-open,.scroll-lock');
assert.ok(!docQueries.includes('*'));

// 3. aetherOverlayBuster does not self-trigger an infinite observer loop
const obsStart = observers.length;
aetherOverlayBuster();
overlayObserver = observers[obsStart];
assert.strictEqual(docEl.style.getPropertyValue('overflow'), 'auto');
assert.strictEqual(docEl.style.getPropertyPriority('overflow'), 'important');
assert.strictEqual(bodyEl.style.getPropertyValue('position'), 'static');
const writesAfterInit = overlayWriteCount;

// Even if observer fires again while styles are already unlocked, zero extra style mutations occur
overlayObserver.trigger([{{ type: 'attributes', target: docEl }}]);
assert.strictEqual(overlayWriteCount, writesAfterInit);

// If page re-locks overflow, observer unlocks once and drains its own self-mutation record
docEl.style.setProperty('overflow', 'hidden', '');
const writesBeforeRelock = overlayWriteCount;
overlayObserver.records.length = 0;
overlayObserver.trigger([{{ type: 'attributes', target: docEl }}]);
assert.strictEqual(docEl.style.getPropertyValue('overflow'), 'auto');
assert.strictEqual(overlayWriteCount, writesBeforeRelock + 1);
assert.strictEqual(overlayObserver.records.length, 0, 'takeRecords must drain self-mutations');

// Verify debounced attr flush cleans scoped node without hitting global document.querySelectorAll
setTimeout(() => {{
  assert.deepStrictEqual(removedAttrs, ['disabled']);
  assert.strictEqual(docQueries.length, beforeDocQueries + 1); // only the 1 initial removeClass query
}}, 90);
"#
        );

        let output = std::process::Command::new("node")
            .arg("-e")
            .arg(&probe)
            .output()
            .expect("node execution");
        assert!(
            output.status.success(),
            "Node.js MutationObserver scriptlet test failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
