//! Standard open-source uBlock Origin scriptlet resources for `adblock-rust` (`ResourceStorage`).
//!
//! Each scriptlet uses function-style syntax (`function <name>(...)`) so `adblock-rust`
//! injects the definition once and invokes it with escaped arguments from matching
//! `##+js(...)` rules in uBlock Origin Filters, Quick Fixes, EasyList, and AdGuard lists.

use adblock::resources::{MimeType, PermissionMask, Resource, ResourceType};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;

fn js_scriptlet(name: &str, aliases: &[&str], source: &str) -> Resource {
    Resource {
        name: name.to_string(),
        aliases: aliases.iter().map(|s| (*s).to_string()).collect(),
        kind: ResourceType::Mime(MimeType::ApplicationJavascript),
        content: B64.encode(source.trim()),
        dependencies: Vec::new(),
        permission: PermissionMask::default(),
    }
}

/// Returns the standard uBlock Origin scriptlet library registered with `adblock::Engine::use_resources`.
pub fn standard_ubo_scriptlets() -> Vec<Resource> {
    vec![
        js_scriptlet(
            "json-prune.js",
            &["json-prune", "ubo-json-prune.js", "ubo-json-prune"],
            JSON_PRUNE_JS,
        ),
        js_scriptlet(
            "set-constant.js",
            &["set-constant", "ubo-set-constant.js", "ubo-set-constant", "set.js", "set"],
            SET_CONSTANT_JS,
        ),
        js_scriptlet(
            "abort-on-property-read.js",
            &["abort-on-property-read", "aopr.js", "aopr", "ubo-abort-on-property-read.js"],
            ABORT_ON_PROPERTY_READ_JS,
        ),
        js_scriptlet(
            "abort-current-script.js",
            &["abort-current-script", "acs.js", "acs", "ubo-abort-current-script.js"],
            ABORT_CURRENT_SCRIPT_JS,
        ),
        js_scriptlet(
            "noeval-silent.js",
            &["noeval-silent", "noeval.js", "noeval", "ubo-noeval-silent.js"],
            NOEVAL_SILENT_JS,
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
    ]
}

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

    var rules = window.__aetherJsonPruneRules || (window.__aetherJsonPruneRules = []);
    rules.push({ prune: prunePaths, needles: needlePaths });

    if (window.__aetherJsonPruneInstalled) return;
    window.__aetherJsonPruneInstalled = true;

    var applyAll = function(obj) {
      if (!obj || typeof obj !== 'object') return obj;
      for (var r = 0; r < rules.length; r++) {
        var rule = rules[r];
        var ok = true;
        for (var n = 0; n < rule.needles.length; n++) {
          if (!hasPath(obj, rule.needles[n])) { ok = false; break; }
        }
        if (!ok) continue;
        for (var p = 0; p < rule.prune.length; p++) {
          deletePath(obj, rule.prune[p].split('.'), 0);
        }
      }
      return obj;
    };

    var origParse = JSON.parse;
    JSON.parse = function() {
      var res = origParse.apply(this, arguments);
      try { return applyAll(res); } catch (_) { return res; }
    };

    if (typeof Response !== 'undefined' && Response.prototype && Response.prototype.json) {
      var origJson = Response.prototype.json;
      Response.prototype.json = function() {
        return origJson.apply(this, arguments).then(function(res) {
          try { return applyAll(res); } catch (_) { return res; }
        });
      };
    }
  } catch (_) {}
}
"#;

const SET_CONSTANT_JS: &str = r#"
function aetherSetConstant(propPath, rawValue) {
  try {
    if (!propPath) return;
    var val;
    switch (String(rawValue)) {
      case 'undefined': val = undefined; break;
      case 'true': val = true; break;
      case 'false': val = false; break;
      case 'null': val = null; break;
      case 'noopFunc': val = function() {}; break;
      case 'trueFunc': val = function() { return true; }; break;
      case 'falseFunc': val = function() { return false; }; break;
      case 'emptyObj': val = {}; break;
      case 'emptyArr': val = []; break;
      case '': val = ''; break;
      default:
        var num = Number(rawValue);
        val = !isNaN(num) && String(rawValue).trim() !== '' ? num : String(rawValue);
    }
    var parts = String(propPath).split('.');
    var owner = window;
    for (var i = 0; i < parts.length - 1; i++) {
      var k = parts[i];
      if (!owner[k] || typeof owner[k] !== 'object') owner[k] = {};
      owner = owner[k];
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
    var owner = window;
    for (var i = 0; i < parts.length - 1; i++) {
      var k = parts[i];
      if (!owner[k] || typeof owner[k] !== 'object') return;
      owner = owner[k];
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

const ABORT_CURRENT_SCRIPT_JS: &str = r#"
function aetherAbortCurrentScript(propPath, needle) {
  try {
    if (!propPath) return;
    var parts = String(propPath).split('.');
    var owner = window;
    for (var i = 0; i < parts.length - 1; i++) {
      var k = parts[i];
      if (!owner[k] || typeof owner[k] !== 'object') return;
      owner = owner[k];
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

const NOEVAL_SILENT_JS: &str = r#"
function aetherNoevalSilent() {
  try {
    window.eval = function() {};
  } catch (_) {}
}
"#;

const REMOVE_ATTR_JS: &str = r#"
function aetherRemoveAttr(rawAttrs, selector) {
  try {
    if (!rawAttrs) return;
    var attrs = String(rawAttrs).split('|').filter(Boolean);
    var sel = selector || '*';
    var clean = function() {
      try {
        var nodes = document.querySelectorAll(sel);
        for (var i = 0; i < nodes.length; i++) {
          for (var a = 0; a < attrs.length; a++) {
            nodes[i].removeAttribute(attrs[a]);
          }
        }
      } catch (_) {}
    };
    clean();
    if (document.documentElement) {
      new MutationObserver(clean).observe(document.documentElement, { childList: true, subtree: true });
    }
  } catch (_) {}
}
"#;

const REMOVE_CLASS_JS: &str = r#"
function aetherRemoveClass(rawClasses, selector) {
  try {
    if (!rawClasses) return;
    var classes = String(rawClasses).split('|').filter(Boolean);
    var sel = selector || '*';
    var clean = function() {
      try {
        var nodes = document.querySelectorAll(sel);
        for (var i = 0; i < nodes.length; i++) {
          for (var c = 0; c < classes.length; c++) {
            nodes[i].classList.remove(classes[c]);
          }
        }
      } catch (_) {}
    };
    clean();
    if (document.documentElement) {
      new MutationObserver(clean).observe(document.documentElement, { childList: true, subtree: true });
    }
  } catch (_) {}
}
"#;
