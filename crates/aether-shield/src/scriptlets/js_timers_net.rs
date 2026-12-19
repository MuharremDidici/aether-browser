//! uBO/Brave scriptlet payloads for timers, events, anti-adblock defusers,
//! network/WebRTC interceptors, and link sanitizers.

pub(super) const NOBAB_JS: &str = r#"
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

pub(super) const PREVENT_SET_TIMEOUT_JS: &str = r#"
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

pub(super) const PREVENT_SET_INTERVAL_JS: &str = r#"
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

pub(super) const NANO_STB_JS: &str = r#"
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

pub(super) const NANO_SIB_JS: &str = r#"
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

pub(super) const PREVENT_ADD_EVENT_LISTENER_JS: &str = r#"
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

pub(super) const PREVENT_RAF_IF_JS: &str = r#"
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

pub(super) const WINDOW_OPEN_DEFUSER_JS: &str = r#"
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

pub(super) const PREVENT_FETCH_JS: &str = r#"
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

pub(super) const PREVENT_XHR_JS: &str = r#"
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

pub(super) const NOWEBRTC_JS: &str = r#"
function aetherNoWebRtc() {
  try {
    var noop = function() { throw new Error('WebRTC disabled by Aether Shield'); };
    window.RTCPeerConnection = noop;
    window.webkitRTCPeerConnection = noop;
    window.mozRTCPeerConnection = noop;
  } catch (_) {}
}
"#;

pub(super) const WEBRTC_IF_JS: &str = r#"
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

pub(super) const DISABLE_NEWTAB_LINKS_JS: &str = r#"
function aetherDisableNewtabLinks() {
  try {
    document.addEventListener('click', function(e) {
      var a = e.target && e.target.closest ? e.target.closest('a[target="_blank"]') : null;
      if (a) a.removeAttribute('target');
    }, true);
  } catch (_) {}
}
"#;

pub(super) const HREF_SANITIZER_JS: &str = r#"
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
