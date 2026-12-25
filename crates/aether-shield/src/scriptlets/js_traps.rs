//! uBO/Brave scriptlet payloads for JSON/fetch/XHR pruning & replacement,
//! property traps, script aborters, and `eval` guards.

pub(super) const JSON_PRUNE_JS: &str = r#"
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

pub(super) const JSON_PRUNE_FETCH_RESPONSE_JS: &str = r#"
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

pub(super) const JSON_PRUNE_XHR_RESPONSE_JS: &str = r#"
function aetherJsonPruneXhr(rawPrunePaths, rawNeedlePaths, urlNeedle) {
  try {
    if (!rawPrunePaths || typeof XMLHttpRequest === 'undefined') return;
    var prunePaths = String(rawPrunePaths).trim().split(/\s+/).filter(Boolean);
    var needlePaths = rawNeedlePaths ? String(rawNeedlePaths).trim().split(/\s+/).filter(Boolean) : [];
    var urlPattern = urlNeedle ? String(urlNeedle) : '';
    var origOpen = XMLHttpRequest.prototype.open;
    var origRespDesc = Object.getOwnPropertyDescriptor(XMLHttpRequest.prototype, 'responseText');
    if (!origRespDesc || !origRespDesc.get) return;
    var xhrUrls = new WeakMap();

    XMLHttpRequest.prototype.open = function(method, url) {
      xhrUrls.set(this, String(url || ''));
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
        var xhrUrl = xhrUrls.get(this) || '';
        if (urlPattern && xhrUrl.indexOf(urlPattern) === -1) return raw;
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

pub(super) const TRUSTED_REPLACE_FETCH_RESPONSE_JS: &str = r#"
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

pub(super) const TRUSTED_REPLACE_XHR_RESPONSE_JS: &str = r#"
function aetherReplaceXhrResponse(pattern, replacement, urlNeedle) {
  try {
    if (!pattern || typeof XMLHttpRequest === 'undefined') return;
    var needle = String(pattern);
    var repl = String(replacement || '');
    var urlFilter = urlNeedle ? String(urlNeedle) : '';
    var origOpen = XMLHttpRequest.prototype.open;
    var desc = Object.getOwnPropertyDescriptor(XMLHttpRequest.prototype, 'responseText');
    if (!desc || !desc.get) return;
    var xhrUrls = new WeakMap();
    XMLHttpRequest.prototype.open = function(m, url) {
      xhrUrls.set(this, String(url || ''));
      return origOpen.apply(this, arguments);
    };
    Object.defineProperty(XMLHttpRequest.prototype, 'responseText', {
      get: function() {
        var raw = desc.get.call(this);
        var xhrUrl = xhrUrls.get(this) || '';
        if (urlFilter && xhrUrl.indexOf(urlFilter) === -1) return raw;
        return typeof raw === 'string' ? raw.split(needle).join(repl) : raw;
      },
      configurable: true
    });
  } catch (_) {}
}
"#;

pub(super) const SET_CONSTANT_JS: &str = r#"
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

pub(super) const ABORT_ON_PROPERTY_READ_JS: &str = r#"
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

pub(super) const ABORT_ON_PROPERTY_WRITE_JS: &str = r#"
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

pub(super) const ABORT_CURRENT_SCRIPT_JS: &str = r#"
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

pub(super) const ABORT_ON_STACK_TRACE_JS: &str = r#"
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

pub(super) const NOEVAL_SILENT_JS: &str = r#"
function aetherNoevalSilent() {
  try {
    window.eval = function() {};
  } catch (_) {}
}
"#;

pub(super) const NOEVAL_IF_JS: &str = r#"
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
