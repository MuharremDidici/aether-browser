//! Built-in `$redirect` surrogate payloads, transparent pixel assets,
//! and data URL decoding helpers.

use adblock::resources::{MimeType, PermissionMask, Resource, ResourceType};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;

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
