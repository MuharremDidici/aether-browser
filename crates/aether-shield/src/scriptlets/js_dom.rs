//! uBO/Brave scriptlet payloads for DOM attributes/classes, cookies, storage,
//! overlays, CSS spoofing, YouTube ad cleaning, and Topics/FLoC disabling.

pub(super) const SET_ATTR_JS: &str = r#"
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

pub(super) const REMOVE_ATTR_JS: &str = r#"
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

pub(super) const REMOVE_CLASS_JS: &str = r#"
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

pub(super) const REMOVE_NODE_TEXT_JS: &str = r#"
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

pub(super) const COOKIE_REMOVER_JS: &str = r#"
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

pub(super) const SET_COOKIE_JS: &str = r#"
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

pub(super) const SET_LOCAL_STORAGE_ITEM_JS: &str = r#"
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

pub(super) const SET_SESSION_STORAGE_ITEM_JS: &str = r#"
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

pub(super) const OVERLAY_BUSTER_JS: &str = r#"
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

pub(super) const CLOSE_WINDOW_JS: &str = r#"
function aetherCloseWindow(needle) {
  try {
    if (!needle || location.href.indexOf(String(needle)) !== -1) {
      window.close();
    }
  } catch (_) {}
}
"#;

pub(super) const SPOOF_CSS_JS: &str = r#"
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

pub(super) const YT_AD_CLEANER_JS: &str = r#"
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

pub(super) const NO_TOPICS_JS: &str = r#"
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
