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
    assert!(!js.contains("document.referrer"));
    assert!(js.contains("publicSuffixes"));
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

const injectAntiFp = () => {{
{js}
}};
injectAntiFp();

assert.strictEqual(
  Object.getOwnPropertyNames(window).some((k) => k.includes('__aether')),
  false
);
assert.strictEqual(
  Object.getOwnPropertyNames(Function.prototype.toString).some((k) => k.includes('__aether')),
  false
);
assert.strictEqual(Object.getOwnPropertySymbols(window).length, 0);
// Re-injecting the exact same session script must be a no-op (double-inject guard).
const prevToString = Function.prototype.toString;
injectAntiFp();
assert.strictEqual(Function.prototype.toString, prevToString);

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
