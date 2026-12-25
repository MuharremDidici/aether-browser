//! Deterministic per-session + per-eTLD+1 anti-fingerprinting (farbling) script builder.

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

fn public_suffixes_json() -> &'static str {
    static JSON: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    JSON.get_or_init(|| {
        serde_json::to_string(aether_core::net::PUBLIC_SUFFIXES).unwrap_or_else(|_| "[]".into())
    })
}

pub fn build_anti_fingerprint_script_with_exclusions(
    session_seed: u64,
    excluded_hosts: &[String],
) -> String {
    let seed_lo = (session_seed & 0xffff_ffff) as u32;
    let seed_hi = ((session_seed >> 32) & 0xffff_ffff) as u32;
    let mut guard_mix = session_seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    guard_mix = (guard_mix ^ (guard_mix >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    guard_mix = (guard_mix ^ (guard_mix >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    guard_mix ^= guard_mix >> 31;
    let fp_guard_key = format!("_p{guard_mix:016x}");
    let mut ts_mix = guard_mix.wrapping_add(0x517c_c1b7_2722_0a95);
    ts_mix = (ts_mix ^ (ts_mix >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    ts_mix ^= ts_mix >> 31;
    let ts_guard_key = format!("_t{ts_mix:016x}");
    let excluded_json = serde_json::to_string(excluded_hosts).unwrap_or_else(|_| "[]".to_string());
    let suffixes_json = public_suffixes_json();
    format!(
        r#"(function(){{
  try {{
    if (document.contentType && !document.contentType.includes('html') && !document.contentType.includes('xml')) return;
    var fpGuardKey = '{fp_guard_key}';
    if (Object.prototype.hasOwnProperty.call(window, fpGuardKey)) return;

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

    try {{ Object.defineProperty(window, fpGuardKey, {{ value: true, enumerable: false, configurable: false }}); }} catch (_) {{}}

    // Preserve native [native code] signature on patched prototype methods
    var nativeNames = typeof WeakMap !== 'undefined' ? new WeakMap() : null;
    var maskedToStrings = typeof WeakSet !== 'undefined' ? new WeakSet() : null;
    var maskedToStringKey = '{ts_guard_key}';
    try {{
      if (nativeNames
          && !(maskedToStrings && maskedToStrings.has(Function.prototype.toString))
          && !Object.prototype.hasOwnProperty.call(Function.prototype.toString, maskedToStringKey)) {{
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
        try {{ Object.defineProperty(wrappedToString, maskedToStringKey, {{ value: true, enumerable: false, configurable: false }}); }} catch (_) {{}}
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
    // Uses the shared multi-tenant public suffix list so unrelated tenants (e.g. github.io,
    // vercel.app, s3.amazonaws.com) never share the same farbling seed.
    var publicSuffixes = {suffixes_json};
    var getSiteKey = function() {{
      try {{
        if (window !== window.top && !topHost) {{
          return 'opaque-' + Math.random().toString(36).slice(2) + '-' + Date.now().toString(36);
        }}
        var host = (topHost || curHost || 'opaque').toLowerCase().replace(/\.$/, '');
        var parts = host.split('.').filter(Boolean);
        if (parts.length <= 2) return host;
        for (var i = 0; i < publicSuffixes.length; i++) {{
          var ps = publicSuffixes[i];
          if (host === ps) return host;
          if (host.length > ps.length + 1 && host.endsWith('.' + ps)) {{
            var prefix = host.slice(0, host.length - ps.length - 1);
            var dot = prefix.lastIndexOf('.');
            var label = dot >= 0 ? prefix.slice(dot + 1) : prefix;
            if (label) return label + '.' + ps;
          }}
        }}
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anti_fp_script_omits_referrer_fallback_and_embeds_public_suffixes() {
        let js = build_anti_fingerprint_script(42);
        assert!(!js.contains("document.referrer"));
        assert!(js.contains("location.ancestorOrigins"));
        assert!(js.contains("\"github.io\""));
        assert!(js.contains("\"vercel.app\""));
    }
}
